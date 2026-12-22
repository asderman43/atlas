//! The culling frozen, to fly round and look at (`docs/culling.md`, "Looking at
//! it"). F4 stops the culling, the streaming and the window where the camera is;
//! the camera flies on. What the frozen eye sees stays drawn, what it doesn't
//! stays gone, and lines show why (F3 changes which):
//!
//! - **chunks**: each chunk's box, by what became of it ([`Class`]);
//! - **spaces**: the open spaces of the chunks (stars, a colour each; grey: not
//!   reached) and what joins them, through the opening they meet at: green
//!   passed, blue in no direction a line can take, red shut (no line of sight
//!   gets to it), grey not come to;
//! - **openings**: the openings themselves, the same colours; cave mouths are
//!   boxes, openings between chunks flat.
//!
//! The chunk in the middle of the screen is outlined and named, with why it is
//! drawn or not, and, if it is, a yellow line along one way the eye sees into it.
//!
//! The lines are worked out off the frame, by the same walks the culling runs
//! ([`work`]), again whenever the chunks have changed.

use std::time::{Duration, Instant};

use bevy::{
    platform::collections::{HashMap, HashSet},
    prelude::*,
    render::view::RenderLayers,
    tasks::{block_on, AsyncComputeTaskPool, Task},
};

use atlas_mesh::Masks;
use atlas_visibility::{
    graph::{Passage, SpaceGraph},
    lines::{Openings, Solids},
    occlusion::{CullData, Tree, EYE_SLACK, NO_SPACE},
    regions::SampleSpaces,
    sight::{meet, EyeBox},
};
use atlas_voxel::VoxelBuffer;
use atlas_world::{lod::NodeKey, terrain::Terrain};

use super::Culling;
use crate::{
    dev::console::Console,
    render::{draw::LINES_LAYER, MainCamera},
    terrain::stream::TerrainLod,
};

/// What became of a chunk, and its colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Class {
    Drawn,
    /// The walk gets there, but not on a line from the eye.
    NoLine,
    /// It would be in sight through openings the ground hides.
    Shut,
    /// Not joined to the eye's space by any way that leads away from it.
    NoWay,
    /// A buried cave never looked into: not built.
    Unbuilt,
    /// Behind the horizon: not in memory.
    Beyond,
}

impl Class {
    const ALL: [Class; 6] = [Class::Drawn, Class::NoLine, Class::Shut, Class::NoWay, Class::Unbuilt, Class::Beyond];

    fn colour(self) -> Color {
        match self {
            Class::Drawn => Color::srgb(0.2, 1.0, 0.3),
            Class::NoLine => Color::srgb(0.3, 0.5, 1.0),
            Class::Shut => Color::srgb(1.0, 0.55, 0.1),
            Class::NoWay => Color::srgb(1.0, 0.2, 1.0),
            Class::Unbuilt => Color::srgb(0.55, 0.55, 0.55),
            Class::Beyond => Color::NONE,
        }
    }

    /// Colour and meaning, for the page.
    fn says(self) -> &'static str {
        match self {
            Class::Drawn => "green   drawn",
            Class::NoLine => "blue    hidden: no direction from the eye leads into it",
            Class::Shut => "orange  hidden: the ground hides every opening into it",
            Class::NoWay => "magenta hidden: no way there through open space",
            Class::Unbuilt => "grey    buried cave, not built",
            Class::Beyond => "(none)  behind the horizon, not in memory",
        }
    }
}

const GREEN: Color = Color::srgb(0.2, 1.0, 0.3);
const BLUE: Color = Color::srgb(0.3, 0.5, 1.0);
const RED: Color = Color::srgb(1.0, 0.15, 0.1);
const GREY: Color = Color::srgba(0.5, 0.5, 0.5, 0.25);
const YELLOW: Color = Color::srgb(1.0, 0.95, 0.2);

/// Which lines are drawn (F3).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum View {
    #[default]
    Chunks,
    Spaces,
    Openings,
    All,
    Nothing,
}

impl View {
    const ALL: [(View, &str); 5] = [(View::Chunks, "chunks"), (View::Spaces, "spaces"), (View::Openings, "openings"), (View::All, "all"), (View::Nothing, "none")];

    fn name(self) -> &'static str {
        Self::ALL.iter().find(|(v, _)| *v == self).map_or("", |(_, n)| n)
    }

    fn next(self) -> View {
        let i = Self::ALL.iter().position(|(v, _)| *v == self).unwrap_or(0);
        Self::ALL[(i + 1) % Self::ALL.len()].0
    }

    /// Whether it shows layer `i` of [`Drawing::layers`].
    fn shows(self, i: usize) -> bool {
        self == View::All || self as usize == i
    }
}

#[derive(Resource)]
pub(crate) struct Probe {
    view: View,
    /// How far from the eye spaces and openings are drawn.
    range: f32,
    /// Lines in front of the terrain.
    xray: bool,
    task: Option<Task<Drawing>>,
    /// The terrain's state the drawing is of ([`Culling::version`]), and when it
    /// was asked for.
    of: Option<(u32, Instant)>,
    found: Option<Found>,
    entities: Vec<Entity>,
    handles: Option<([Handle<GizmoAsset>; 3], Handle<GizmoAsset>)>,
    /// The entities must be spawned again.
    respawn: bool,
    /// What the page says of the chunk in the middle of the screen.
    aimed: String,
}

impl Default for Probe {
    fn default() -> Self {
        Probe { view: View::default(), range: 200.0, xray: true, task: None, of: None, found: None, entities: Vec::new(), handles: None, respawn: false, aimed: String::new() }
    }
}

/// A space of a chunk.
type SpaceId = (NodeKey, u16);

/// What is known of a chunk.
struct ChunkInfo {
    class: Class,
    bounds: (Vec3, Vec3),
    triangles: usize,
    /// Its mesh's spaces, and those a line from the eye gets into.
    spaces: Vec<u16>,
    seen: Vec<u16>,
}

struct Found {
    chunks: HashMap<NodeKey, ChunkInfo>,
    /// Per space reached, the one it was reached from and the opening's middle.
    from: HashMap<SpaceId, (SpaceId, Vec3)>,
    summary: String,
}

/// The lines, by layer: chunks, spaces, openings.
struct Drawing {
    layers: [GizmoAsset; 3],
    eye: GizmoAsset,
    found: Found,
}

struct Snapshot {
    eye: Vec3,
    range: f32,
    split: HashSet<NodeKey>,
    leaves: HashSet<NodeKey>,
    data: HashMap<NodeKey, CullData>,
    eye_node: Option<(NodeKey, VoxelBuffer)>,
    /// Per chunk with ground: its spaces, triangles, and whether it is hidden.
    ground: Vec<(NodeKey, std::sync::Arc<[u16]>, usize, bool)>,
    unbuilt: Vec<NodeKey>,
    beyond: Vec<NodeKey>,
}

/// F4: freezes the culling here, or lets it go. F3: the next view.
pub(crate) fn probe_keys(keys: Res<ButtonInput<KeyCode>>, mut culling: ResMut<Culling>, mut probe: ResMut<Probe>, camera: Query<&GlobalTransform, MainCamera>) {
    let Ok(camera) = camera.single() else { return };
    if keys.just_pressed(KeyCode::F4) {
        let to = if culling.frozen().is_some() { None } else { Some(camera.translation()) };
        freeze(&mut culling, &mut probe, to);
    }
    if keys.just_pressed(KeyCode::F3) {
        if culling.frozen().is_none() {
            freeze(&mut culling, &mut probe, Some(camera.translation()));
        } else {
            probe.view = probe.view.next();
            probe.respawn = true;
        }
    }
}

fn freeze(culling: &mut Culling, probe: &mut Probe, eye: Option<Vec3>) {
    culling.freeze(eye);
    probe.of = None;
    if eye.is_none() {
        *probe = Probe { view: probe.view, range: probe.range, xray: probe.xray, entities: std::mem::take(&mut probe.entities), respawn: true, ..default() };
    }
}

/// The console command: `freeze [on | off | at x y z | chunks | spaces |
/// openings | all | none | range n | xray [on|off]]`.
pub(crate) fn command(world: &mut World, args: &[&str]) -> Result<String, String> {
    let word = args.first().map(|a| a.to_lowercase());
    let rest = args.get(1..).unwrap_or_default();
    let frozen = world.resource::<Culling>().frozen();
    let to = match word.as_deref() {
        None if frozen.is_some() => None,
        None | Some("on" | "here") => {
            let mut q = world.query_filtered::<&GlobalTransform, MainCamera>();
            Some(q.single(world).map_err(|_| "no camera")?.translation())
        }
        Some("off") => None,
        Some("at") => {
            let v: Vec<f32> = rest.iter().map(|a| a.parse::<f32>().map_err(|_| format!("`{a}` is not a number"))).collect::<Result<_, _>>()?;
            let [x, y, z] = v.try_into().map_err(|_| "freeze at x y z")?;
            Some(Vec3::new(x, y, z))
        }
        Some("range") => {
            let r: f32 = rest.first().and_then(|a| a.parse().ok()).filter(|&r: &f32| r > 0.0).ok_or("freeze range n (units)")?;
            let mut probe = world.resource_mut::<Probe>();
            probe.range = r;
            probe.of = None;
            return Ok(format!("spaces and openings within {r}"));
        }
        Some("xray") => {
            let mut probe = world.resource_mut::<Probe>();
            probe.xray = match rest.first() {
                None => !probe.xray,
                Some(&"on") => true,
                Some(&"off") => false,
                Some(other) => return Err(format!("`{other}`: on or off")),
            };
            probe.respawn = true;
            return Ok(format!("lines {} the terrain", if probe.xray { "in front of" } else { "hidden by" }));
        }
        Some(name) => {
            let view = View::ALL.iter().find(|(_, n)| *n == name).ok_or_else(|| format!("`{name}`: on, off, at x y z, chunks, spaces, openings, all, none, range n or xray"))?.0;
            let mut probe = world.resource_mut::<Probe>();
            probe.view = view;
            probe.respawn = true;
            return Ok(format!("showing {name}{}", if frozen.is_none() { " once frozen (F4)" } else { "" }));
        }
    };
    world.resource_scope(|world, mut culling: Mut<Culling>| freeze(&mut culling, &mut world.resource_mut::<Probe>(), to));
    Ok(match to {
        Some(e) => format!("culling frozen at {:.1} {:.1} {:.1}: fly on (F4 lets go, F3 changes the lines)", e.x, e.y, e.z),
        None => "culling follows the camera again".into(),
    })
}

/// The page while frozen.
pub(crate) fn page(culling: &Culling, probe: &Probe) -> Option<String> {
    let eye = culling.frozen()?;
    let mut out = format!("CULLING FROZEN at {:.1} {:.1} {:.1}    F4 lets go    F3 lines: {}    F7 meshes off\n", eye.x, eye.y, eye.z, probe.view.name());
    match &probe.found {
        None => out.push_str("working it out...\n"),
        Some(f) => out.push_str(&f.summary),
    }
    match probe.view {
        View::Spaces | View::All => out.push_str("spaces: stars, a colour each (grey not reached); joined: green passed, blue wrong direction, red not in sight\n"),
        View::Openings => out.push_str("openings: green passed, blue wrong direction, red not in sight, grey not come to\n"),
        _ => {}
    }
    out.push_str(&probe.aimed);
    Some(out)
}

fn cuboid(g: &mut GizmoAsset, lo: Vec3, hi: Vec3, colour: Color) {
    for (a, b) in edges(lo, hi) {
        g.line(a, b, colour);
    }
}

/// A box's edges; a flat one's four.
fn edges(lo: Vec3, hi: Vec3) -> Vec<(Vec3, Vec3)> {
    let c = |i: usize| Vec3::new(if i & 1 == 0 { lo.x } else { hi.x }, if i & 2 == 0 { lo.y } else { hi.y }, if i & 4 == 0 { lo.z } else { hi.z });
    let mut out: Vec<(Vec3, Vec3)> = [(0, 1), (2, 3), (4, 5), (6, 7), (0, 2), (1, 3), (4, 6), (5, 7), (0, 4), (1, 5), (2, 6), (3, 7)].into_iter().map(|(a, b)| (c(a), c(b))).filter(|(a, b)| a != b).collect();
    out.sort_by(|a, b| (a.0.to_array(), a.1.to_array()).partial_cmp(&(b.0.to_array(), b.1.to_array())).unwrap());
    out.dedup();
    out
}

/// What was made of an opening.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Passed {
    NotCome,
    WrongWay,
    Shut,
    Through,
}

impl Passed {
    fn colour(self) -> Color {
        [GREY, BLUE, RED, GREEN][self as usize]
    }
}

/// Everything shown, off the frame.
fn work(s: Snapshot) -> Drawing {
    let started = Instant::now();
    let tree = Tree { split: &s.split, leaves: &s.leaves };
    let eye = s.eye;
    let eyes = EyeBox::new(eye, EYE_SLACK);
    let space = s.eye_node.as_ref().and_then(|(k, buffer)| SampleSpaces::of_masks(&Masks::of_buffer(buffer)).space_at((eye.floor().as_ivec3() - k.min()).as_uvec3()));
    let graph = SpaceGraph::new(&tree, &s.data);
    let walk = graph.cave_walk(eye, space);
    let proven = graph.sight_walk(eye, eyes, space);
    // A few passes, as the culling's: what is in sight is found.
    let solids = Solids::new(&tree, &s.data, eye);
    let mut openings = Openings::default();
    let mut sight = None;
    for _ in 0..16 {
        openings.begin();
        sight = graph.sight_walk_through(eye, eyes, space, |lo, hi| openings.in_sight(&solids, &[eye], lo, hi));
    }
    let mut layers: [GizmoAsset; 3] = Default::default();

    // The openings: passed one way or the other, or why not.
    let passages = graph.passages();
    let passed: Vec<Passed> = passages
        .iter()
        .map(|p| {
            let Some(cone) = sight.as_ref().and_then(|r| r.cone(&graph, p.from.0, p.from.1)) else { return Passed::NotCome };
            if meet(&cone, &eyes.toward(p.lo, p.hi)).is_none() {
                Passed::WrongWay
            } else if openings.known(p.lo, p.hi) == Some(false) {
                Passed::Shut
            } else {
                Passed::Through
            }
        })
        .collect();
    let mut best: HashMap<(IVec3, IVec3, SpaceId, SpaceId), Passed> = HashMap::default();
    let both = |p: &Passage| {
        let (a, b) = if (p.from.0.level, p.from.0.index.to_array(), p.from.1) <= (p.to.0.level, p.to.0.index.to_array(), p.to.1) { (p.from, p.to) } else { (p.to, p.from) };
        (p.lo.as_ivec3(), p.hi.as_ivec3(), a, b)
    };
    for (p, &w) in passages.iter().zip(&passed) {
        let e = best.entry(both(p)).or_insert(w);
        *e = (*e).max(w);
    }

    // Each space where the middles of its openings lie.
    let mut middle: HashMap<SpaceId, (Vec3, f32)> = HashMap::default();
    for p in &passages {
        let e = middle.entry(p.from).or_insert((Vec3::ZERO, 0.0));
        *e = (e.0 + (p.lo + p.hi) * 0.5, e.1 + 1.0);
    }
    let middle = |s: SpaceId| middle.get(&s).map_or_else(|| (s.0.min() + s.0.max()).as_vec3() * 0.5, |(sum, n)| *sum / *n);
    let near = |p: Vec3| p.distance(eye) <= s.range;
    let mut stars: HashSet<SpaceId> = HashSet::default();
    let mut openings_drawn = 0;
    for (&(lo, hi, a, b), &w) in &best {
        let (lo, hi) = (lo.as_vec3(), hi.as_vec3());
        let at = (lo + hi) * 0.5;
        if !near(at) {
            continue;
        }
        openings_drawn += 1;
        stars.extend([a, b]);
        layers[1].line(middle(a), at, w.colour());
        layers[1].line(at, middle(b), w.colour());
        cuboid(&mut layers[2], lo, hi, w.colour());
    }
    for &id in &stars {
        let reached = sight.as_ref().is_some_and(|r| r.cone(&graph, id.0, id.1).is_some());
        let h = (id.0.index.x as u32).wrapping_mul(0x9e37_79b1) ^ (id.0.index.y as u32).wrapping_mul(0x85eb_ca77) ^ (id.0.index.z as u32).wrapping_mul(0xc2b2_ae3d) ^ (id.1 as u32).wrapping_mul(0x27d4_eb2f);
        let colour = if reached { Color::hsl((h >> 8) as f32 % 360.0, 0.9, 0.65) } else { GREY };
        let (p, r) = (middle(id), if reached { 1.6 } else { 0.8 });
        for d in [Vec3::X, Vec3::Y, Vec3::Z, Vec3::ONE * 0.7, Vec3::new(0.7, 0.7, -0.7), Vec3::new(0.7, -0.7, 0.7), Vec3::new(-0.7, 0.7, 0.7)] {
            layers[1].line(p - d * r, p + d * r, colour);
        }
    }

    // One way to each space: breadth first from the eye's chunk.
    let mut ways: HashMap<SpaceId, Vec<(SpaceId, Vec3)>> = HashMap::default();
    for (p, &w) in passages.iter().zip(&passed) {
        if w == Passed::Through {
            ways.entry(p.from).or_default().push((p.to, (p.lo + p.hi) * 0.5));
        }
    }
    let mut from: HashMap<SpaceId, (SpaceId, Vec3)> = HashMap::default();
    if let Some(home) = tree.leaf_at(eye.floor().as_ivec3()) {
        let mut queue: std::collections::VecDeque<SpaceId> = (0..s.data.get(&home).map_or(1, |d| d.occlusion.spaces.len().max(1)) as u16).map(|i| (home, i)).collect();
        while let Some(at) = queue.pop_front() {
            for &(to, by) in ways.get(&at).into_iter().flatten() {
                if to.0 != home && !from.contains_key(&to) {
                    from.insert(to, (at, by));
                    queue.push_back(to);
                }
            }
        }
    }

    // The chunks.
    let mut chunks: HashMap<NodeKey, ChunkInfo> = HashMap::default();
    for (key, spaces, triangles, hidden) in &s.ground {
        let Some(bounds) = s.data.get(key).and_then(|d| d.bounds) else { continue };
        let sees = |r: &Option<atlas_visibility::sight::SightReach>| r.as_ref().is_none_or(|r| r.sees(&graph, *key, spaces, Some(bounds)));
        let class = if !hidden {
            Class::Drawn
        } else if walk.as_ref().is_some_and(|r| !graph.sees_any(r, *key, spaces)) {
            Class::NoWay
        } else if !sees(&proven) {
            Class::NoLine
        } else {
            Class::Shut
        };
        let seen = spaces.iter().copied().filter(|&i| i != NO_SPACE && sight.as_ref().is_some_and(|r| r.cone(&graph, *key, i).is_some())).collect();
        chunks.insert(*key, ChunkInfo { class, bounds, triangles: *triangles, spaces: spaces.to_vec(), seen });
    }
    for (keys, class) in [(&s.unbuilt, Class::Unbuilt), (&s.beyond, Class::Beyond)] {
        for key in keys {
            chunks.insert(*key, ChunkInfo { class, bounds: (key.min().as_vec3(), key.max().as_vec3()), triangles: 0, spaces: Vec::new(), seen: Vec::new() });
        }
    }
    // Those not in memory are far and huge: counted, not drawn.
    for c in chunks.values().filter(|c| c.class != Class::Beyond) {
        // A little inside, so neighbours' boxes stay apart.
        let pad = 0.01 * (c.bounds.1 - c.bounds.0);
        cuboid(&mut layers[0], c.bounds.0 + pad, c.bounds.1 - pad, c.class.colour());
    }
    let mut summary = String::new();
    for class in Class::ALL {
        let of: Vec<&ChunkInfo> = chunks.values().filter(|c| c.class == class).collect();
        if !of.is_empty() {
            let k = of.iter().map(|c| c.triangles).sum::<usize>() / 1000;
            summary.push_str(&format!("{:>4} chunks {:>6} k  {}\n", of.len(), k, class.says()));
        }
    }
    summary.push_str(&format!("{openings_drawn} openings within {:.0} ({:.0} ms to work out)\n", s.range, started.elapsed().as_secs_f32() * 1e3));
    let mut mark = GizmoAsset::default();
    for a in [Vec3::X, Vec3::Y, Vec3::Z] {
        mark.line(eye - a * 3.0, eye + a * 3.0, Color::WHITE);
    }
    cuboid(&mut mark, eye - 1.0, eye + 1.0, Color::WHITE);
    Drawing { layers, eye: mark, found: Found { chunks, from, summary } }
}

fn snapshot(eye: Vec3, range: f32, culling: &Culling, lod: &TerrainLod, terrain: &Terrain) -> Snapshot {
    let tree = Tree { split: lod.split(), leaves: lod.wanted() };
    let eye_node = tree.leaf_at(eye.floor().as_ivec3()).filter(|k| lod.window.owns(*k)).map(|k| (k, terrain.chunk_buffer(lod.window.local(k))));
    let ground = lod.shown_parts().filter(|(k, _)| lod.wanted().contains(k)).flat_map(|(k, parts)| parts.iter().filter(|p| p.is_ground()).map(move |p| (k, p.spaces.clone(), p.triangles, culling.hides(p.entity)))).collect();
    Snapshot {
        eye,
        range,
        split: lod.split().clone(),
        leaves: lod.wanted().clone(),
        data: culling.data.clone(),
        eye_node,
        ground,
        unbuilt: lod.stand_ins().collect(),
        beyond: lod.beyond().collect(),
    }
}

/// While frozen: works the lines out when the chunks have changed, and keeps the
/// ones chosen drawn.
#[allow(clippy::too_many_arguments)]
pub(crate) fn show_probe(mut commands: Commands, mut probe: ResMut<Probe>, mut assets: ResMut<Assets<GizmoAsset>>, mut console: ResMut<Console>, culling: Res<Culling>, lod: Res<TerrainLod>, terrain: Res<Terrain>) {
    if let Some(eye) = culling.frozen() {
        // Again when a pass has answered for what changed; not every frame while
        // chunks land.
        let stale = probe.of.is_none_or(|(v, at)| v != culling.version() && at.elapsed() > Duration::from_millis(700));
        if probe.task.is_none() && stale && culling.settled() {
            let snapshot = snapshot(eye, probe.range, &culling, &lod, &terrain);
            probe.of = Some((culling.version(), Instant::now()));
            probe.task = Some(AsyncComputeTaskPool::get().spawn(async move { work(snapshot) }));
        }
    }
    if let Some(task) = probe.task.take_if(|t| t.is_finished()) {
        let Drawing { layers, eye, found } = block_on(task);
        if probe.found.is_none() {
            info!("culling frozen:\n{}", found.summary);
            console.print(found.summary.clone());
        }
        probe.found = Some(found);
        probe.handles = Some((layers.map(|l| assets.add(l)), assets.add(eye)));
        probe.respawn = true;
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
    let mut spawn = |handle: Handle<GizmoAsset>, width: f32| commands.spawn((Gizmo { handle, line_config: GizmoLineConfig { width, ..default() }, depth_bias }, RenderLayers::from_layers(&[0, LINES_LAYER]))).id();
    let mut spawned = vec![spawn(mark, 3.0)];
    for (i, handle) in layers.into_iter().enumerate() {
        if probe.view.shows(i) {
            spawned.push(spawn(handle, 1.5));
        }
    }
    probe.entities = spawned;
}

/// Names the chunk in the middle of the screen, and draws it and the way the
/// eye sees into it.
pub(crate) fn aim_probe(mut probe: ResMut<Probe>, culling: Res<Culling>, camera: Query<&GlobalTransform, MainCamera>, mut gizmos: Gizmos) {
    let (Some(eye), Ok(camera)) = (culling.frozen(), camera.single()) else { return };
    let probe = &mut *probe;
    let Some(found) = &probe.found else { return };
    let (o, inv) = (camera.translation(), camera.forward().recip());
    let hit = |(lo, hi): (Vec3, Vec3)| {
        let (a, b) = ((lo - o) * inv, (hi - o) * inv);
        let (near, far) = (a.min(b).max_element(), a.max(b).min_element());
        // Not one the camera is in.
        (near <= far && near > 0.0).then_some(near)
    };
    let aimed = found.chunks.iter().filter(|(_, c)| c.class != Class::Beyond).filter_map(|(k, c)| hit(c.bounds).map(|t| (t, k, c))).min_by(|a, b| a.0.total_cmp(&b.0));
    let Some((_, key, chunk)) = aimed else {
        probe.aimed = "aim at a chunk to see why it is drawn or not".into();
        return;
    };
    for (a, b) in edges(chunk.bounds.0, chunk.bounds.1) {
        gizmos.line(a, b, Color::WHITE);
    }
    let mut says = format!("AIMED AT level {} {}: {} k triangles, {} spaces\n  {}", key.level, key.index, chunk.triangles / 1000, chunk.spaces.iter().filter(|s| **s != NO_SPACE).count(), chunk.class.says());
    if chunk.class == Class::Drawn {
        // Back from the first of its spaces that was come to.
        let mut at = chunk.seen.iter().map(|&s| (*key, s)).find(|s| found.from.contains_key(s));
        let mut way = vec![(chunk.bounds.0 + chunk.bounds.1) * 0.5];
        while let Some((before, by)) = at.and_then(|s| found.from.get(&s)) {
            way.push(*by);
            at = Some(*before);
        }
        way.push(eye);
        match way.len() - 2 {
            0 => says.push_str("; the eye is in it"),
            n => says.push_str(&format!("; {} of its spaces seen into, through {n} openings (yellow)", chunk.seen.len())),
        }
        gizmos.linestrip(way, YELLOW);
    }
    probe.aimed = says;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn views_cycle_and_show_their_layers() {
        let mut v = View::default();
        let mut shown = Vec::new();
        for _ in 0..View::ALL.len() {
            shown.push((0..3).map(|i| v.shows(i)).collect::<Vec<_>>());
            v = v.next();
        }
        assert_eq!(v, View::default());
        assert_eq!(shown, [vec![true, false, false], vec![false, true, false], vec![false, false, true], vec![true; 3], vec![false; 3]]);
    }

    #[test]
    fn flat_boxes_have_four_edges() {
        assert_eq!(edges(Vec3::ZERO, Vec3::ONE).len(), 12);
        assert_eq!(edges(Vec3::ZERO, Vec3::new(1.0, 0.0, 2.0)).len(), 4);
    }
}
