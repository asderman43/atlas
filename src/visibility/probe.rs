//! The visibility probe (dev console `probe`): what the culling's tests see
//! from an eye frozen where it was set, drawn as gizmo lines you can fly
//! round. Worked out once on the async pool when set; `probe again` redoes
//! it at the same eye (nodes change as the camera moves).
//!
//! Layers (`probe cube`, `probe parts`, ... toggle them):
//! - **cube**: the rock cube's rays ([`DepthCube`], the occlusion by
//!   rock): every pixel of one pyramid level (`probe level n`, 0 coarsest:
//!   8² a face, 4 finest: 128²), outlined where its march stopped, the
//!   first plane on which its whole footprint is rock, coloured by depth
//!   (red near, through yellow and green, to blue past 1000). Pixels that
//!   meet no such plane draw nothing.
//! - **parts**: each drawn node's ground, its mesh's box coloured by what
//!   hides it from the eye: the cave walk (magenta), the horizon (blue),
//!   rock (red), nothing (green). The cube tests every part round the eye,
//!   where the game tests only those in a cone round the view.
//! - **zones**: the zone walk ([`zone_walk`], [`ZONES`] a side) and its face
//!   shadows ([`face_shadows`]), for the nodes within `probe range`: zones
//!   with triangles reached and in sight (faint green), reached but shadowed
//!   (orange), never reached (red).
//! - **rays**: a line from the eye to where each of those pixels stopped,
//!   in its colour.
//! - **walls**: the full zone faces (wholly in rock) of the nodes the zone
//!   walk reached within range (cyan): what the shadows are cast by.
//!
//! The eye is a white cross. Lines are drawn through the terrain (`probe
//! xray off`: hidden by it).

use std::time::Instant;

use bevy::{
    platform::collections::{HashMap, HashSet},
    prelude::*,
    tasks::{block_on, AsyncComputeTaskPool, Task},
};

use atlas_mesh::Masks;
use atlas_visibility::{
    occluder::{res, Blocks, DepthCube, Rock, RockMap, LEVELS},
    graph::SpaceGraph,
    occlusion::{horizon_hidden, surely_open, CullData, Tree, EYE_SLACK},
    regions::SampleSpaces,
    shadows::face_shadows,
    zones::{zone_box, zone_side, zone_walk, ZoneFaces, ZONES},
};
use atlas_voxel::{VoxelBuffer, ISO};
use atlas_world::{lod::NodeKey, terrain::Terrain};

use super::Culling;
use crate::{dev::console::Console, render::MainCamera, terrain::stream::TerrainLod};

/// The layers, in the order of [`Probe::shown`].
const LAYERS: [&str; 5] = ["cube", "parts", "zones", "walls", "rays"];
const CUBE: usize = 0;
const PARTS: usize = 1;
const ZONE_LAYER: usize = 2;
const WALLS: usize = 3;
const RAYS: usize = 4;

/// The probe: where its eye is, what it shows, and what it drew.
#[derive(Resource)]
pub(crate) struct Probe {
    eye: Option<Vec3>,
    shown: [bool; 5],
    /// The cube's pyramid level drawn.
    level: usize,
    /// How far from the eye zones and walls are drawn.
    range: f32,
    /// Lines in front of the terrain.
    xray: bool,
    task: Option<Task<Drawing>>,
    /// The drawn layers and the eye's mark.
    handles: Option<([Handle<GizmoAsset>; 5], Handle<GizmoAsset>)>,
    entities: Vec<Entity>,
    /// The entities must be spawned again (a layer toggled, a new drawing).
    respawn: bool,
}

impl Default for Probe {
    fn default() -> Self {
        Probe { eye: None, shown: [true, false, true, false, false], level: 2, range: 300.0, xray: true, task: None, handles: None, entities: Vec::new(), respawn: false }
    }
}

/// What a probe worked out: its layers' lines and what it found.
struct Drawing {
    layers: [GizmoAsset; 5],
    eye: GizmoAsset,
    summary: String,
}

/// A drawn node's ground: node, its spaces, blocks and triangles.
type Ground = (NodeKey, std::sync::Arc<[u16]>, Option<std::sync::Arc<Blocks>>, usize);

/// What the probe reads, copied from the culling and the stream.
struct Snapshot {
    eye: Vec3,
    level: usize,
    range: f32,
    split: HashSet<NodeKey>,
    leaves: HashSet<NodeKey>,
    data: HashMap<NodeKey, CullData>,
    /// The eye's node and its buffer, when the window holds it.
    eye_node: Option<(NodeKey, VoxelBuffer)>,
    /// Whether every eye within the slack is in open cells (`None`: not in
    /// the window, so the leaves' roofs say).
    eye_open: Option<bool>,
    rocks: Vec<(NodeKey, Option<std::sync::Arc<Rock>>)>,
    parts: Vec<Ground>,
}

/// The console command: `probe [here | at x y z | again | off | cube |
/// parts | zones | walls [on|off] | level n | range n | xray [on|off]]`.
pub(crate) fn command(world: &mut World, args: &[&str]) -> Result<String, String> {
    let word = args.first().map(|a| a.to_lowercase());
    let rest = args.get(1..).unwrap_or_default();
    match word.as_deref() {
        None | Some("here") => {
            let mut q = world.query_filtered::<&GlobalTransform, MainCamera>();
            let eye = q.single(world).map_err(|_| "no camera")?.translation();
            start(world, eye)
        }
        Some("at") => {
            let v: Vec<f32> = rest.iter().map(|a| a.parse::<f32>().map_err(|_| format!("`{a}` is not a number"))).collect::<Result<_, _>>()?;
            let [x, y, z] = v.try_into().map_err(|_| "probe at x y z")?;
            start(world, Vec3::new(x, y, z))
        }
        Some("again") => {
            let eye = world.resource::<Probe>().eye.ok_or("no probe yet (probe here)")?;
            start(world, eye)
        }
        Some("off") => {
            let mut probe = world.resource_mut::<Probe>();
            probe.eye = None;
            probe.task = None;
            probe.handles = None;
            probe.respawn = true;
            Ok("probe off".into())
        }
        Some("level") => {
            let n: usize = rest.first().and_then(|a| a.parse().ok()).filter(|&n| n < LEVELS).ok_or(format!("probe level 0..{}", LEVELS - 1))?;
            world.resource_mut::<Probe>().level = n;
            redo(world, format!("cube level {n}: {0}² pixels a face", res(n)))
        }
        Some("range") => {
            let r: f32 = rest.first().and_then(|a| a.parse().ok()).filter(|&r: &f32| r > 0.0).ok_or("probe range n (units)")?;
            world.resource_mut::<Probe>().range = r;
            redo(world, format!("zones and walls within {r}"))
        }
        Some("xray") => {
            let mut probe = world.resource_mut::<Probe>();
            probe.xray = switch(rest, probe.xray)?;
            probe.respawn = true;
            Ok(format!("xray {}", if probe.xray { "on" } else { "off" }))
        }
        Some(name) => {
            let i = LAYERS.iter().position(|l| *l == name).ok_or_else(|| format!("`{name}`: here, at, again, off, {}, level, range or xray", LAYERS.join(", ")))?;
            let mut probe = world.resource_mut::<Probe>();
            probe.shown[i] = switch(rest, probe.shown[i])?;
            probe.respawn = true;
            Ok(format!("{name} {}", if probe.shown[i] { "shown" } else { "hidden" }))
        }
    }
}

fn switch(args: &[&str], current: bool) -> Result<bool, String> {
    match args.first().map(|a| a.to_lowercase()).as_deref() {
        None => Ok(!current),
        Some("on" | "1") => Ok(true),
        Some("off" | "0") => Ok(false),
        Some(other) => Err(format!("`{other}`: on or off")),
    }
}

/// Works the probe out again at its eye, if it has one.
fn redo(world: &mut World, said: String) -> Result<String, String> {
    match world.resource::<Probe>().eye {
        Some(eye) => start(world, eye).map(|s| format!("{said}; {s}")),
        None => Ok(said),
    }
}

/// Copies what the probe reads and starts it on the async pool.
fn start(world: &mut World, eye: Vec3) -> Result<String, String> {
    let lod = world.get_resource::<TerrainLod>().ok_or("no terrain yet")?;
    let culling = world.resource::<Culling>();
    let terrain = world.resource::<Terrain>();
    let probe = world.resource::<Probe>();
    let cell = eye.floor().as_ivec3();
    let tree = Tree { split: lod.split(), leaves: lod.wanted() };
    let eye_node = tree.leaf_at(cell).filter(|k| lod.window.owns(*k)).map(|k| (k, terrain.chunk_buffer(lod.window.local(k))));
    // The cells the eye's slack reaches, from the window's samples.
    let (lo, hi) = ((eye - EYE_SLACK).floor().as_ivec3(), (eye + EYE_SLACK).floor().as_ivec3() + IVec3::ONE);
    let mut eye_open = Some(true);
    for z in lo.z..=hi.z {
        for y in lo.y..=hi.y {
            for x in lo.x..=hi.x {
                match terrain.get_i(IVec3::new(x, y, z) - terrain.origin()) {
                    Some(s) => eye_open = eye_open.map(|o| o && s.density() <= ISO),
                    None => eye_open = None,
                }
            }
        }
    }
    let shown = |k: &NodeKey| lod.is_shown(*k);
    let snapshot = Snapshot {
        eye,
        level: probe.level,
        range: probe.range,
        split: lod.split().clone(),
        leaves: lod.wanted().clone(),
        data: culling.data.clone(),
        eye_node,
        eye_open,
        rocks: lod.wanted().iter().filter(|k| shown(k)).filter_map(|k| culling.data.get(k).map(|c| (*k, c.rock.clone()))).collect(),
        parts: lod.parts().iter().filter(|(k, _)| lod.wanted().contains(*k) && shown(k)).flat_map(|(k, parts)| parts.iter().filter(|p| p.is_ground()).map(move |p| (*k, p.spaces.clone(), p.blocks.clone(), p.triangles))).collect(),
    };
    let mut probe = world.resource_mut::<Probe>();
    probe.eye = Some(eye);
    probe.task = Some(AsyncComputeTaskPool::get().spawn(async move { work(snapshot) }));
    Ok(format!("probing from {:.1} {:.1} {:.1}…", eye.x, eye.y, eye.z))
}

/// Colour of a depth: red near, yellow, green, cyan, blue at 1000 and past.
fn depth_colour(t: f32) -> Color {
    let x = (t.max(1.0).log2() / 1000f32.log2()).clamp(0.0, 1.0);
    Color::hsl(240.0 * x, 1.0, 0.5)
}

fn cuboid(g: &mut GizmoAsset, lo: Vec3, hi: Vec3, colour: Color) {
    let c = |i: usize| Vec3::new(if i & 1 == 0 { lo.x } else { hi.x }, if i & 2 == 0 { lo.y } else { hi.y }, if i & 4 == 0 { lo.z } else { hi.z });
    for (a, b) in [(0, 1), (2, 3), (4, 5), (6, 7), (0, 2), (1, 3), (4, 6), (5, 7), (0, 4), (1, 5), (2, 6), (3, 7)] {
        g.line(c(a), c(b), colour);
    }
}

fn quad(g: &mut GizmoAsset, p: [Vec3; 4], colour: Color) {
    for i in 0..4 {
        g.line(p[i], p[(i + 1) % 4], colour);
    }
}

/// The probe itself, off the frame.
fn work(s: Snapshot) -> Drawing {
    let started = Instant::now();
    let tree = Tree { split: &s.split, leaves: &s.leaves };
    let eye = s.eye;
    let moves = (Vec3::splat(-EYE_SLACK), Vec3::splat(EYE_SLACK));
    let (cell_lo, cell_hi) = ((eye - EYE_SLACK).floor().as_ivec3(), (eye + EYE_SLACK).floor().as_ivec3());
    let eye_open = s.eye_open.unwrap_or_else(|| surely_open(&tree, &s.data, cell_lo, cell_hi));
    let mut out = Vec::new();
    out.push(format!("probe at {:.1} {:.1} {:.1}: {}", eye.x, eye.y, eye.z, if eye_open { "in open space" } else { "maybe in rock: the game hides nothing from here (drawn anyway)" }));
    let mut layers: [GizmoAsset; 5] = Default::default();

    // The cave walk and the horizon, as the culling pass runs them.
    let space = s.eye_node.as_ref().and_then(|(k, buffer)| SampleSpaces::of_masks(&Masks::of_buffer(buffer)).space_at((eye.floor().as_ivec3() - k.min()).as_uvec3()));
    let graph = SpaceGraph::new(&tree, &s.data);
    let reached = graph.cave_walk(eye, space);
    let behind = horizon_hidden(eye, &tree, &s.data, EYE_SLACK);

    // The rock cube: its rays, then the parts it hides.
    let map = RockMap::new(s.rocks);
    let mut cube = DepthCube::new(eye, moves, &map);
    let cube_started = Instant::now();
    let r = res(s.level);
    let (mut blocked, mut far) = (0, 0.0f32);
    for f in 0..6 {
        for j in 0..r {
            for i in 0..r {
                if let Some(t) = cube.blocked_at(s.level, f, i, j) {
                    blocked += 1;
                    far = far.max(t);
                    let corners = cube.pixel_corners(s.level, f, i, j, t);
                    quad(&mut layers[CUBE], corners, depth_colour(t));
                    layers[RAYS].line(eye, corners.iter().sum::<Vec3>() * 0.25, depth_colour(t).with_alpha(0.5));
                }
            }
        }
    }
    out.push(format!("  cube ({r}² a face): {blocked} of {} pixels stop in rock, farthest at {far:.0}; {:.1} ms", 6 * r * r, cube_started.elapsed().as_secs_f32() * 1e3));
    let mut counts = [(0usize, 0usize); 4];
    for (key, spaces, blocks, triangles) in &s.parts {
        let class = if reached.as_ref().is_some_and(|r| !graph.sees_any(r, *key, spaces)) {
            1
        } else if behind.contains(key) {
            2
        } else if eye_open && blocks.as_ref().is_some_and(|b| cube.hides_part(*key, b)) {
            3
        } else {
            0
        };
        counts[class].0 += 1;
        counts[class].1 += triangles;
        if let Some((lo, hi)) = s.data.get(key).and_then(|c| c.bounds) {
            let colour = [Color::srgb(0.2, 1.0, 0.3), Color::srgb(1.0, 0.2, 1.0), Color::srgb(0.3, 0.5, 1.0), Color::srgb(1.0, 0.15, 0.1)][class];
            cuboid(&mut layers[PARTS], lo, hi, colour);
        }
    }
    let k = |(n, t): (usize, usize)| format!("{n} ({}k tris)", t / 1000);
    out.push(format!("  ground parts: drawn {}, cave walk {}, horizon {}, rock {}", k(counts[0]), k(counts[1]), k(counts[2]), k(counts[3])));

    // The zone walk and its shadows.
    let faces = |k: NodeKey| s.data.get(&k).map(|c| c.zones);
    let near = |k: NodeKey| {
        let (lo, hi) = (k.min().as_vec3(), k.max().as_vec3());
        eye.clamp(lo, hi).distance(eye) <= s.range
    };
    match zone_walk((eye + moves.0, eye + moves.1), &tree, ZONES, faces) {
        None => out.push("  zone walk: the eye is in no leaf".into()),
        Some(reach) => {
            let shadows = face_shadows(eye, moves, &reach, faces);
            let mut zc = [0usize; 3];
            for key in s.leaves.iter().copied().filter(|k| near(*k)) {
                let Some(data) = s.data.get(&key) else { continue };
                for z in data.meshed_zones.iter() {
                    let class = if !reach.has(key, z) {
                        2
                    } else if shadows.hides_zone(key, z) {
                        1
                    } else {
                        0
                    };
                    zc[class] += 1;
                    let (lo, hi) = zone_box(key, ZONES, z);
                    // Shrunk a little so neighbours' outlines stay apart.
                    let pad = 0.02 * (hi - lo).as_vec3();
                    // In sight is most of them: faint, so the rest show.
                    let colour = [Color::srgba(0.2, 1.0, 0.3, 0.08), Color::srgb(1.0, 0.6, 0.0), Color::srgb(1.0, 0.1, 0.1)][class];
                    cuboid(&mut layers[ZONE_LAYER], lo.as_vec3() + pad, hi.as_vec3() - pad, colour);
                }
            }
            let mut walls = 0;
            for (&key, _) in reach.reached.iter().filter(|(k, _)| near(**k)) {
                let Some(zf) = faces(key) else { continue };
                walls += full_faces(&mut layers[WALLS], key, &zf);
            }
            out.push(format!(
                "  zone walk ({ZONES}³ a node): reached {} nodes; zones with triangles within {:.0}: in sight {}, shadowed {}, unreached {}; {walls} full faces ({} walls cast)",
                reach.reached.len(),
                s.range,
                zc[0],
                zc[1],
                zc[2],
                shadows.walls
            ));
        }
    }
    out.push(format!("  {:.0} ms in all. cube: red near → blue far; parts: green drawn, magenta walk, blue horizon, red rock; zones: faint green seen, orange shadowed, red unreached; walls cyan", started.elapsed().as_secs_f32() * 1e3));

    let mut mark = GizmoAsset::default();
    for a in [Vec3::X, Vec3::Y, Vec3::Z] {
        mark.line(eye - a, eye + a, Color::WHITE);
    }
    cuboid(&mut mark, eye - EYE_SLACK, eye + EYE_SLACK, Color::WHITE);
    Drawing { layers, eye: mark, summary: out.join("\n") }
}

/// Outlines a node's full zone faces; how many.
fn full_faces(g: &mut GizmoAsset, key: NodeKey, faces: &ZoneFaces) -> usize {
    let b = faces.b as usize;
    let side = (zone_side(b) as i32 * key.step()) as f32;
    let o = key.min().as_vec3();
    let mut n = 0;
    for axis in 0..3 {
        let (ua, va) = match axis {
            0 => (1, 2),
            1 => (0, 2),
            _ => (0, 1),
        };
        for plane in 0..=b {
            for v in 0..b {
                for u in 0..b {
                    if !faces.full(axis, plane, u, v) {
                        continue;
                    }
                    n += 1;
                    let corner = |du: usize, dv: usize| {
                        let mut p = o;
                        p[axis] += plane as f32 * side;
                        p[ua] += (u + du) as f32 * side;
                        p[va] += (v + dv) as f32 * side;
                        p
                    };
                    quad(g, [corner(0, 0), corner(1, 0), corner(1, 1), corner(0, 1)], Color::srgb(0.1, 0.9, 1.0));
                }
            }
        }
    }
    n
}

/// Takes a finished probe in and keeps its layers' entities as shown.
pub(crate) fn show_probe(mut commands: Commands, mut probe: ResMut<Probe>, mut assets: ResMut<Assets<GizmoAsset>>, mut console: ResMut<Console>) {
    if let Some(task) = probe.task.take() {
        if task.is_finished() {
            let drawing = block_on(task);
            info!("{}", drawing.summary);
            console.print(drawing.summary);
            probe.handles = Some((drawing.layers.map(|l| assets.add(l)), assets.add(drawing.eye)));
            probe.respawn = true;
        } else {
            probe.task = Some(task);
        }
    }
    if !probe.respawn {
        return;
    }
    probe.respawn = false;
    for e in probe.entities.drain(..) {
        commands.entity(e).despawn();
    }
    let Some((layers, mark)) = probe.handles.clone() else { return };
    let depth_bias = if probe.xray { -1.0 } else { 0.0 };
    let gizmo = |handle: Handle<GizmoAsset>, width: f32| Gizmo { handle, line_config: GizmoLineConfig { width, ..default() }, depth_bias };
    let mut spawned = vec![commands.spawn(gizmo(mark, 2.5)).id()];
    for (i, handle) in layers.into_iter().enumerate() {
        if probe.shown[i] {
            spawned.push(commands.spawn(gizmo(handle, if i == CUBE || i == RAYS { 1.0 } else { 1.5 })).id());
        }
    }
    probe.entities = spawned;
}
