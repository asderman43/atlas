//! The culling frozen, to fly round and look at (`docs/culling.md`, "Looking at
//! it"). F4 stops the culling, the streaming and the window where the camera is;
//! the camera flies on. What the frozen eye sees stays drawn, what it doesn't
//! stays gone, and lines show why (F3 changes which):
//!
//! - **chunks**: each chunk's box: green drawn, orange hidden, grey a buried
//!   cave not built;
//! - **sight**: from the eye to the point of each chunk that is in sight.
//!
//! The chunk in the middle of the screen is outlined and named. Drawn, a yellow
//! line goes to the point of it in sight; hidden, red ones go where lines to its
//! surface are stopped.

use std::time::{Duration, Instant};

use bevy::{prelude::*, render::view::RenderLayers};

use atlas_visibility::{seen::Seen, solids::Solids};
use atlas_world::lod::NodeKey;

use super::Culling;
use crate::{
    dev::console::Console,
    render::{draw::LINES_LAYER, MainCamera},
    terrain::stream::TerrainLod,
};

const DRAWN: Color = Color::srgb(0.2, 1.0, 0.3);
const HIDDEN: Color = Color::srgb(1.0, 0.55, 0.1);
const UNBUILT: Color = Color::srgb(0.55, 0.55, 0.55);
const SIGHT: Color = Color::srgba(0.4, 1.0, 0.5, 0.6);
const SEEN: Color = Color::srgb(1.0, 0.95, 0.2);
const STOPPED: Color = Color::srgb(1.0, 0.15, 0.1);

/// What F3 goes through: names, and whether chunks and lines of sight show.
const VIEWS: [(&str, bool, bool); 4] = [("chunks", true, false), ("sight", false, true), ("all", true, true), ("none", false, false)];

#[derive(Resource, Default)]
pub(crate) struct Probe {
    /// Which of [`VIEWS`].
    view: usize,
    /// Lines hidden by the terrain, not in front of it.
    behind: bool,
    /// When the lines were last made; `None`: they must be again.
    made: Option<Instant>,
    lines: Vec<Entity>,
    /// What the page says: the counts, and the chunk aimed at.
    counts: String,
    aimed: String,
}

/// F4: freezes the culling here, or lets it go. F3: the next view.
pub(crate) fn probe_keys(keys: Res<ButtonInput<KeyCode>>, mut culling: ResMut<Culling>, mut probe: ResMut<Probe>, camera: Query<&GlobalTransform, MainCamera>) {
    let Ok(camera) = camera.single() else { return };
    let frozen = culling.frozen().is_some();
    if keys.just_pressed(KeyCode::F4) || (keys.just_pressed(KeyCode::F3) && !frozen) {
        culling.freeze((!frozen).then(|| camera.translation()));
    } else if keys.just_pressed(KeyCode::F3) {
        probe.view = (probe.view + 1) % VIEWS.len();
    } else {
        return;
    }
    probe.made = None;
}

/// The console command: `freeze [on | off | at x y z | chunks | sight | all |
/// none | xray]`.
pub(crate) fn command(world: &mut World, args: &[&str]) -> Result<String, String> {
    let word = args.first().map(|a| a.to_lowercase());
    let frozen = world.resource::<Culling>().frozen().is_some();
    world.resource_mut::<Probe>().made = None;
    let to = match word.as_deref() {
        None if frozen => None,
        None | Some("on") => {
            let mut q = world.query_filtered::<&GlobalTransform, MainCamera>();
            Some(q.single(world).map_err(|_| "no camera")?.translation())
        }
        Some("off") => None,
        Some("at") => {
            let v: Vec<f32> = args[1..].iter().map(|a| a.parse::<f32>().map_err(|_| format!("`{a}` is not a number"))).collect::<Result<_, _>>()?;
            let [x, y, z] = v.try_into().map_err(|_| "freeze at x y z")?;
            Some(Vec3::new(x, y, z))
        }
        Some("xray") => {
            let mut probe = world.resource_mut::<Probe>();
            probe.behind = !probe.behind;
            return Ok(format!("lines {} the terrain", if probe.behind { "hidden by" } else { "in front of" }));
        }
        Some(name) => {
            let view = VIEWS.iter().position(|v| v.0 == name).ok_or_else(|| format!("`{name}`: on, off, at x y z, chunks, sight, all, none or xray"))?;
            world.resource_mut::<Probe>().view = view;
            return Ok(format!("showing {name}{}", if frozen { "" } else { " once frozen (F4)" }));
        }
    };
    world.resource_mut::<Culling>().freeze(to);
    Ok(match to {
        Some(e) => format!("culling frozen at {:.1} {:.1} {:.1}: fly on (F4 lets go, F3 changes the lines)", e.x, e.y, e.z),
        None => "culling follows the camera again".into(),
    })
}

/// The page while frozen.
pub(crate) fn page(culling: &Culling, probe: &Probe) -> Option<String> {
    let eye = culling.frozen()?;
    Some(format!("CULLING FROZEN at {:.1} {:.1} {:.1}    F4 lets go    F3 lines: {}    F7 meshes off\n{}{}", eye.x, eye.y, eye.z, VIEWS[probe.view].0, probe.counts, probe.aimed))
}

fn cuboid(lo: Vec3, hi: Vec3) -> impl Iterator<Item = (Vec3, Vec3)> {
    let c = move |i: usize| Vec3::new(if i & 1 == 0 { lo.x } else { hi.x }, if i & 2 == 0 { lo.y } else { hi.y }, if i & 4 == 0 { lo.z } else { hi.z });
    [(0, 1), (2, 3), (4, 5), (6, 7), (0, 2), (1, 3), (4, 6), (5, 7), (0, 4), (1, 5), (2, 6), (3, 7)].into_iter().map(move |(a, b)| (c(a), c(b)))
}

/// The box a chunk is shown and aimed at by, if it is one shown.
fn shown_box(culling: &Culling, key: NodeKey) -> Option<(Vec3, Vec3)> {
    culling.chunks.get(&key)?.bounds
}

/// While frozen, keeps the lines as things are: made again twice a second.
pub(crate) fn show_probe(mut commands: Commands, mut probe: ResMut<Probe>, mut assets: ResMut<Assets<GizmoAsset>>, mut console: ResMut<Console>, culling: Res<Culling>, lod: Res<TerrainLod>) {
    let Some(eye) = culling.frozen() else {
        for e in probe.lines.drain(..) {
            commands.entity(e).despawn();
        }
        return;
    };
    if probe.made.is_some_and(|t| t.elapsed() < Duration::from_millis(500)) {
        return;
    }
    let first = probe.made.replace(Instant::now()).is_none();
    let (_, chunks, sight) = VIEWS[probe.view];
    let mut lines = GizmoAsset::default();
    let (mut drawn, mut hidden) = ([0usize; 2], [0usize; 2]);
    for (key, parts) in lod.shown_parts() {
        let Some((lo, hi)) = shown_box(&culling, key) else { continue };
        let hides = culling.hides(key);
        let count = if hides { &mut hidden } else { &mut drawn };
        count[0] += 1;
        count[1] += parts.iter().map(|p| p.triangles).sum::<usize>();
        if chunks {
            // A little inside, so neighbours' boxes stay apart.
            let pad = 0.01 * (hi - lo);
            cuboid(lo + pad, hi - pad).for_each(|(a, b)| lines.line(a, b, if hides { HIDDEN } else { DRAWN }));
        }
        if let Some(p) = culling.seen.point(key).filter(|_| sight) {
            lines.line(eye, p, SIGHT);
        }
    }
    if chunks {
        for key in lod.stand_ins() {
            cuboid(key.min().as_vec3() + 1.0, key.max().as_vec3() - 1.0).for_each(|(a, b)| lines.line(a, b, UNBUILT));
        }
    }
    let counts = format!(
        "{:>4} chunks {:>6} k  green   drawn\n{:>4} chunks {:>6} k  orange  hidden: no line from the eye gets to them\n{:>4} chunks           grey    buried caves, not built\n{:>4} chunks                   over the horizon, not in memory\n",
        drawn[0], drawn[1] / 1000, hidden[0], hidden[1] / 1000, lod.stand_in_count(), lod.beyond_count()
    );
    if first {
        console.print(counts.clone());
    }
    probe.counts = counts;
    let mut mark = GizmoAsset::default();
    for a in [Vec3::X, Vec3::Y, Vec3::Z] {
        mark.line(eye - a * 3.0, eye + a * 3.0, Color::WHITE);
    }
    cuboid(eye - 1.0, eye + 1.0).for_each(|(a, b)| mark.line(a, b, Color::WHITE));
    let depth_bias = if probe.behind { 0.0 } else { -1.0 };
    for e in probe.lines.drain(..) {
        commands.entity(e).despawn();
    }
    for (asset, width) in [(lines, 1.5), (mark, 3.0)] {
        let gizmo = Gizmo { handle: assets.add(asset), line_config: GizmoLineConfig { width, ..default() }, depth_bias };
        probe.lines.push(commands.spawn((gizmo, RenderLayers::from_layers(&[0, LINES_LAYER]))).id());
    }
}

/// Names the chunk in the middle of the screen, and draws what the eye sees of
/// it, or what stops it.
pub(crate) fn aim_probe(mut probe: ResMut<Probe>, culling: Res<Culling>, lod: Res<TerrainLod>, camera: Query<&GlobalTransform, MainCamera>, mut gizmos: Gizmos) {
    let (Some(eye), Ok(camera)) = (culling.frozen(), camera.single()) else { return };
    let (o, inv) = (camera.translation(), camera.forward().recip());
    let hit = |(lo, hi): (Vec3, Vec3)| {
        let (a, b) = ((lo - o) * inv, (hi - o) * inv);
        let (near, far) = (a.min(b).max_element(), a.max(b).min_element());
        // Not one the camera is in.
        (near <= far && near > 0.0).then_some(near)
    };
    let aimed = lod.shown_parts().filter_map(|(k, parts)| shown_box(&culling, k).and_then(|b| Some((hit(b)?, k, b, parts)))).min_by(|a, b| a.0.total_cmp(&b.0));
    let Some((_, key, (lo, hi), parts)) = aimed else {
        probe.aimed = "aim at a chunk to see why it is drawn or not".into();
        return;
    };
    cuboid(lo, hi).for_each(|(a, b)| gizmos.line(a, b, Color::WHITE));
    let triangles = parts.iter().map(|p| p.triangles).sum::<usize>() / 1000;
    let says = if culling.sight().is_some() {
        // The fan keeps its points to itself, in its task.
        if culling.hides(key) { "hidden: no line of the fan meets it" } else { "drawn: a line of the fan met it, or it is new" }
    } else if culling.hides(key) {
        // The same lines every frame.
        let points = Seen::default().points(key, &culling.chunks[&key], 40);
        let solids = Solids::new(&culling.chunks, eye);
        for p in points {
            if let Some(stop) = solids.stop(eye, p, 0.0) {
                gizmos.line(eye, stop, STOPPED);
            }
        }
        "hidden: every line to it is stopped (red, to where)"
    } else if let Some(p) = culling.seen.point(key) {
        gizmos.line(eye, p, SEEN);
        "drawn: this point of it is in sight (yellow)"
    } else if key.contains(NodeKey::holding(eye.floor().as_ivec3(), 0)) {
        "drawn: the eye is in it"
    } else {
        "drawn: not looked at enough to hide it yet"
    };
    probe.aimed = format!("AIMED AT level {} {}: {triangles} k triangles\n  {says}", key.level, key.index);
}
