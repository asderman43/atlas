//! What the camera can see of the terrain (`docs/culling.md`,
//! `docs/visibility.md`): the culling pass and everything it keeps.
//!
//! The tests themselves are pure (`atlas-visibility`). Here they run on the
//! async pool from copies of the stream's nodes, and their answer moves the
//! hidden parts to [`CULLED_LAYER`]. The stream hands each node it builds
//! over ([`Culling::node_built`], [`Culling::node_gone`]) and asks which
//! stand-ins to build ([`Culling::is_warm`]); it knows nothing else about
//! culling. A node is built whole and hidden whole.

pub(crate) mod probe;

use std::sync::Arc;

use bevy::{
    platform::collections::{HashMap, HashSet},
    prelude::*,
    render::view::RenderLayers,
    tasks::{block_on, AsyncComputeTaskPool, Task},
};

use atlas_mesh::Masks;
use atlas_visibility::{
    graph::SpaceGraph,
    occlusion::{surely_open, CullData, Tree, EYE_SLACK, NO_SPACE},
    pieces::stand_in_faces,
    regions::SampleSpaces,
    sight::EyeBox,
};
use atlas_voxel::ISO;
use atlas_world::{lod::NodeKey, terrain::Terrain};

use crate::{dev::span, render::MainCamera, terrain::stream::TerrainLod};

/// The render layer culled nodes go to: the sun's shadows see it, the
/// camera doesn't (`docs/culling.md`), so a ridge out of sight still
/// shadows the valley in sight.
pub const CULLED_LAYER: usize = 1;

/// What the last culling pass did.
#[derive(Clone, Copy, Debug, Default)]
pub struct CullStats {
    /// Parts hidden: by the cave walk, and of the rest, by the sight walk
    /// (no line from the eye fits through the openings on the way).
    pub hidden: usize,
    pub by_caves: usize,
    pub by_sight: usize,
    pub triangles: usize,
    pub hidden_triangles: usize,
    /// The pass.
    pub micros: u128,
}

/// The culling: per built node what it reads, the parts it hides, and the
/// pass in flight.
#[derive(Resource)]
pub struct Culling {
    /// Culling on (C toggles it). The walk and the tests for unbuilt caves
    /// run either way: they say which caves to build.
    pub on: bool,
    /// Per built node, what the tests read.
    data: HashMap<NodeKey, CullData>,
    /// The parts hidden now, and of those the ones in spaces closed in
    /// rock: hidden from the sun too.
    culled: HashSet<Entity>,
    dark: HashSet<Entity>,
    /// The eye the last pass started from.
    eye: Option<Vec3>,
    /// How the eye moves, for the slack a pass needs (the eye box of
    /// [`EyeBox`]).
    eye_motion: Option<EyeMotion>,
    /// The last pass applied (the census reads it).
    last: Option<CullResult>,
    /// The eye's node's spaces by samples ([`SampleSpaces`]), while it
    /// stays as built: node, its culling data's spaces (as a pointer), the
    /// spaces.
    eye_cells: Option<(NodeKey, usize, Arc<SampleSpaces>)>,
    /// Which spaces meet (`atlas_visibility::graph`): updated and walked in
    /// each pass, away while one is in flight.
    graph: Option<SpaceGraph>,
    /// Nodes changed (or culling toggled) since the last pass started.
    dirty: bool,
    task: Option<Task<CullResult>>,
    pub stats: CullStats,
    /// Parts whose layer or visibility changed since the recorder last
    /// took it.
    pub changes: u32,
    /// Buried nodes seen into: built from then on, not stand-ins.
    warm: HashSet<NodeKey>,
}

impl Default for Culling {
    fn default() -> Self {
        Culling {
            on: true,
            data: HashMap::default(),
            culled: HashSet::default(),
            dark: HashSet::default(),
            eye: None,
            eye_motion: None,
            last: None,
            eye_cells: None,
            graph: Some(SpaceGraph::default()),
            dirty: true,
            task: None,
            stats: CullStats::default(),
            changes: 0,
            warm: HashSet::default(),
        }
    }
}

impl Culling {
    /// Turns culling on or off; the next pass shows the difference.
    pub fn set_on(&mut self, on: bool) {
        self.on = on;
        self.dirty = true;
    }

    /// A node was built (or rebuilt): what the tests read of it. Its old
    /// parts (`old`) are gone.
    pub(crate) fn node_built(&mut self, key: NodeKey, data: CullData, old: impl IntoIterator<Item = Entity>) {
        self.data.insert(key, data);
        self.dirty = true;
        self.forget(old);
    }

    /// A node was retired, with its parts.
    pub(crate) fn node_gone(&mut self, key: NodeKey, parts: impl IntoIterator<Item = Entity>) {
        self.data.remove(&key);
        self.dirty = true;
        self.forget(parts);
    }

    fn forget(&mut self, parts: impl IntoIterator<Item = Entity>) {
        for e in parts {
            self.culled.remove(&e);
            self.dark.remove(&e);
        }
    }

    /// Whether a buried level-0 node was seen into: built, not a stand-in.
    pub(crate) fn is_warm(&self, key: NodeKey) -> bool {
        self.warm.contains(&key)
    }

    /// Buried nodes seen into this session.
    pub fn warm_count(&self) -> usize {
        self.warm.len()
    }

    /// Per level of the shown nodes: nodes, ground and seam parts, their
    /// triangles, those in parts with a space joined to the sky, in parts
    /// with no space (seams), hidden with no shadow (`dark`), hidden; tree
    /// triangles.
    pub fn census(&self, lod: &TerrainLod) -> Vec<[usize; 8]> {
        let mut out = vec![[0usize; 8]; atlas_world::lod::LEVELS as usize];
        let sky = self.last.as_ref().map(|r| &r.sky);
        for (key, parts) in lod.shown_parts() {
            let row = &mut out[key.level as usize];
            row[0] += 1;
            for p in parts {
                if p.tree {
                    row[7] += p.triangles;
                    continue;
                }
                row[1] += 1;
                row[2] += p.triangles;
                if p.spaces[..] == [NO_SPACE] {
                    row[4] += p.triangles;
                } else if sky.is_some_and(|s| s.contains(&p.entity)) {
                    row[3] += p.triangles;
                }
                if self.dark.contains(&p.entity) {
                    row[5] += p.triangles;
                }
                if self.culled.contains(&p.entity) {
                    row[6] += p.triangles;
                }
            }
        }
        out
    }
}

/// The eye as of a frame, and its speed.
#[derive(Clone, Copy, Debug)]
struct EyeMotion {
    eye: Vec3,
    /// Units per second: a rise counts at once, a fall eases off.
    speed: f32,
    /// That frame's time step.
    dt: f32,
}

impl EyeMotion {
    fn at_rest(eye: Vec3, dt: f32) -> Self {
        EyeMotion { eye, speed: 0.0, dt }
    }

    /// A frame on. The culling reads the camera's `GlobalTransform`, which
    /// Bevy works out at the end of a frame: the eye it sees is the last
    /// frame's, moved by *that* frame's time step. Over this frame's, a long
    /// frame before a short one read as a burst of speed, and since falls
    /// ease off the speed stayed at about five times the true one.
    fn next(self, eye: Vec3, dt: f32) -> Self {
        let now = (eye.distance(self.eye) / self.dt).min(2000.0);
        let speed = if now > self.speed { now } else { self.speed + (now - self.speed) * (dt * 2.0).min(1.0) };
        EyeMotion { eye, speed, dt }
    }
}

struct CullResult {
    /// The eye it worked from, and how far from it its sight answer holds.
    eye: Vec3,
    slack: f32,
    /// The ground parts hidden by the sight walk (no line from any eye
    /// within `slack` reaches a space they lie in), and by the cave walk
    /// alone (none of their spaces reached from the eye's space): the
    /// latter alone when the eye has gone further than `slack` by the time
    /// the pass lands.
    by_sight: HashSet<Entity>,
    by_walk: HashSet<Entity>,
    /// Stand-ins seen into.
    warm: Vec<NodeKey>,
    /// Ground parts with a space joined to the sky, and those with none
    /// (closed in rock: hidden, they cast no shadow worth drawing either).
    sky: HashSet<Entity>,
    closed: HashSet<Entity>,
    /// The eye node's spaces, if worked out anew.
    eye_cells: Option<(NodeKey, usize, Arc<SampleSpaces>)>,
    /// The graph, back for the next pass.
    graph: Option<SpaceGraph>,
    micros: u128,
}

/// After streaming: hides the drawn nodes the camera can't see
/// (`docs/culling.md`), by moving them to [`CULLED_LAYER`]. The pass runs on
/// the async pool from copies whenever the camera has moved or the nodes
/// changed, and is applied when it lands, to the nodes then drawn (one it
/// never saw stays drawn).
pub fn cull_terrain(mut commands: Commands, mut culling: ResMut<Culling>, lod: Res<TerrainLod>, terrain: Res<Terrain>, camera: Query<&GlobalTransform, MainCamera>, time: Res<Time>) {
    let Ok(camera) = camera.single() else { return };
    let eye = camera.translation();
    let culling = &mut *culling;
    // The eye's speed: a pass takes a few frames to land, so its answer
    // must hold that far along.
    let dt = time.delta_secs().max(1e-4);
    let motion = culling.eye_motion.map_or(EyeMotion::at_rest(eye, dt), |m| m.next(eye, dt));
    let speed = motion.speed;
    culling.eye_motion = Some(motion);
    if let Some(task) = culling.task.take() {
        if !task.is_finished() {
            culling.task = Some(task);
            // The eye has left the box the answer in use holds for, and the
            // next one isn't in: the cave walk's alone until it is.
            if culling.last.as_ref().is_some_and(|r| !r.by_sight.is_empty() && eye.distance(r.eye) > r.slack) {
                let mut last = culling.last.take().unwrap();
                last.by_sight.clear();
                apply_culling(&mut commands, culling, &lod, last);
            }
            return;
        }
        let mut result = block_on(task);
        culling.graph = result.graph.take();
        if let Some(cells) = result.eye_cells.take() {
            culling.eye_cells = Some(cells);
        }
        // The eye went further than the pass allowed for (sped up): the
        // sight walk's answer may hide what is in view now; the cave walk's
        // holds anywhere in the eye's space.
        if eye.distance(result.eye) > result.slack {
            result.by_sight.clear();
        }
        culling.warm.extend(std::mem::take(&mut result.warm));
        apply_culling(&mut commands, culling, &lod, result);
    }
    let moved = culling.eye.is_none_or(|e| e.distance(eye) > EYE_SLACK);
    if !moved && !culling.dirty {
        return;
    }
    culling.eye = Some(eye);
    culling.dirty = false;
    // The walk runs with culling off too: it also says which caves to build.
    let (split, leaves, data) = (lod.split().clone(), lod.wanted().clone(), culling.data.clone());
    // The eye's node's buffer, when the window holds it (it nearly always
    // does): the walk starts from the open space the eye is in.
    let cell = eye.floor().as_ivec3();
    // Its regions are kept while that node stays as built (its
    // culling data the same): the buffer copy and its regions only when
    // the eye enters a node or it is rebuilt.
    let start = Tree { split: &split, leaves: &leaves }.leaf_at(cell).filter(|k| lod.window.owns(*k)).map(|k| {
        let built = culling.data.get(&k).map(|c| Arc::as_ptr(&c.occlusion.spaces) as usize);
        let cells = match &culling.eye_cells {
            Some((key, ptr, cells)) if *key == k && built == Some(*ptr) => Ok(cells.clone()),
            _ => Err((terrain.chunk_buffer(lod.window.local(k)), built.map(|p| (k, p)))),
        };
        (cells, (cell - k.min()).as_uvec3())
    });
    // Enough for the pass and a few frames after it at this speed.
    let ahead = culling.stats.micros as f32 * 1e-6 + 4.0 * dt;
    let slack = EYE_SLACK + speed * ahead;
    let stand_ins: Vec<NodeKey> = lod.stand_ins().filter(|k| lod.wanted().contains(k) && !culling.is_warm(*k)).collect();
    // Every test here holds only for an eye in open space: a line of sight
    // from inside rock (even just under a surface) leaves it through a back
    // face, which isn't drawn, and goes on to whatever lies beyond. So an
    // answer is used only if every eye it allows for is in cells with no
    // solid corner: from the window's samples, or outside it from the
    // leaves' roofs (`surely_open`) in the pass.
    let cells = |lo: Vec3, hi: Vec3| (lo.floor().as_ivec3(), hi.floor().as_ivec3());
    let in_window = |(lo, hi): (IVec3, IVec3)| {
        let (lo, hi) = (lo - terrain.origin(), hi + IVec3::ONE - terrain.origin());
        let samples = (hi - lo).cmplt(IVec3::splat(64)).all().then(|| (lo.z..=hi.z).flat_map(move |z| (lo.y..=hi.y).flat_map(move |y| (lo.x..=hi.x).map(move |x| IVec3::new(x, y, z)))))?;
        let mut open = true;
        for p in samples {
            open &= terrain.get_i(p)?.density() <= ISO;
        }
        Some(open)
    };
    let eye_box = cells(eye - slack, eye + slack);
    let eye_known = in_window(eye_box);
    // Every ground part, with the spaces it lies in: the pass answers for
    // these (a part made after it stays drawn).
    let parts: Vec<(Entity, NodeKey, Arc<[u16]>)> = lod.parts().iter().flat_map(|(k, parts)| parts.iter().filter(|p| !p.tree).map(move |p| (p.entity, *k, p.spaces.clone()))).collect();
    let graph = culling.graph.take();
    culling.task = Some(AsyncComputeTaskPool::get().spawn(async move {
        span!("cull pass");
        let started = std::time::Instant::now();
        let tree = Tree { split: &split, leaves: &leaves };
        let (start, eye_cells) = match start {
            Some((Ok(cells), cell)) => (Some(cells.space_at(cell)), None),
            Some((Err((buffer, key)), cell)) => {
                let cells = Arc::new(SampleSpaces::of_masks(&Masks::of_buffer(&buffer)));
                (Some(cells.space_at(cell)), key.map(|(k, p)| (k, p, cells)))
            }
            None => (None, None),
        };
        let space = start.flatten();
        // An eye that may be in rock sees the far walls of any cave, joined
        // or not: the walks hide nothing then, and nothing new is built
        // from it.
        let eye_open = eye_known.unwrap_or_else(|| surely_open(&tree, &data, eye_box.0, eye_box.1));
        // The graph brought to this pass's nodes (the nodes new, rebuilt or
        // gone, and those round them), then the walks on it.
        let mut graph = graph.unwrap_or_default();
        {
            span!("cull: graph");
            graph.update(&tree, &data);
        }
        let reached = if eye_open { graph.cave_walk(eye, space) } else { None };
        let sight = if eye_open { graph.sight_walk(eye, EyeBox::new(eye, slack), space) } else { None };
        let sky = graph.sky_walk();
        // Per ground part: hidden by each walk; a space joined to the sky;
        // none (closed in rock).
        let (mut by_sight, mut by_walk, mut sky_parts, mut closed) = (HashSet::default(), HashSet::default(), HashSet::default(), HashSet::default());
        for (e, k, spaces) in &parts {
            if reached.as_ref().is_some_and(|r| !graph.sees_any(r, *k, spaces)) {
                by_walk.insert(*e);
            }
            if sight.as_ref().is_some_and(|r| !r.sees(&graph, *k, spaces, data.get(k).and_then(|d| d.bounds))) {
                by_sight.insert(*e);
            }
            let joined = |s: u16| s != NO_SPACE && graph.space_entered(&sky, *k, s);
            if spaces.iter().any(|&s| joined(s)) {
                sky_parts.insert(*e);
            }
            if spaces.iter().all(|&s| s != NO_SPACE && !joined(s)) {
                closed.insert(*e);
            }
        }
        // From an eye in open space, what isn't built that is in sight: the
        // stand-ins that the spaces entered touch where a line from the eye
        // reaches them.
        let warm = sight.as_ref().map_or_else(Vec::new, |sight| {
            stand_in_faces(&tree, &data, &graph, Some(&sight.reach), stand_ins, |n, s, lo, hi| sight.sees_box(&graph, n, s, lo, hi)).into_iter().map(|(key, _)| key).collect()
        });
        CullResult { eye, slack, by_sight, by_walk, warm, sky: sky_parts, closed, eye_cells, graph: Some(graph), micros: started.elapsed().as_micros() }
    }));
}

fn apply_culling(commands: &mut Commands, culling: &mut Culling, lod: &TerrainLod, result: CullResult) {
    let (mut hidden, mut dark, mut by_caves, mut by_sight) = (HashSet::default(), HashSet::default(), 0, 0);
    let (mut triangles, mut hidden_triangles) = (0, 0);
    for (key, parts) in lod.shown_parts() {
        let wanted = lod.wanted().contains(&key);
        for part in parts {
            triangles += part.triangles;
            if !culling.on || !wanted {
                continue;
            }
            let cave = result.by_walk.contains(&part.entity);
            let sight = result.by_sight.contains(&part.entity);
            by_caves += cave as usize;
            by_sight += (sight && !cave) as usize;
            if sight || cave {
                hidden.insert(part.entity);
                hidden_triangles += part.triangles;
                // Closed in rock: no shadow either.
                if result.closed.contains(&part.entity) {
                    dark.insert(part.entity);
                }
            }
        }
    }
    culling.changes += (hidden.symmetric_difference(&culling.culled).count() + dark.symmetric_difference(&culling.dark).count()) as u32;
    for &e in hidden.difference(&culling.culled) {
        commands.entity(e).try_insert(RenderLayers::layer(CULLED_LAYER));
    }
    for &e in culling.culled.difference(&hidden) {
        commands.entity(e).try_remove::<RenderLayers>();
    }
    for &e in dark.difference(&culling.dark) {
        commands.entity(e).try_insert(Visibility::Hidden);
    }
    for &e in culling.dark.difference(&dark) {
        commands.entity(e).try_insert(Visibility::Inherited);
    }
    culling.dark = dark;
    culling.stats = CullStats {
        hidden: hidden.len(),
        by_caves,
        by_sight,
        triangles,
        hidden_triangles,
        micros: result.micros,
    };
    culling.culled = hidden;
    culling.last = Some(result);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The culling sees the eye a frame late: at frame `i` it has moved by
    /// frame `i - 1`'s step. Uneven frames at a steady speed are that speed.
    #[test]
    fn uneven_frames_read_as_the_true_speed() {
        let steps = [0.006, 0.035, 0.006, 0.012, 0.050, 0.004, 0.016, 0.008];
        let mut eye = Vec3::ZERO;
        let mut motion = EyeMotion::at_rest(eye, steps[0]);
        for pair in steps.windows(2) {
            eye.x += 20.0 * pair[0];
            motion = motion.next(eye, pair[1]);
            assert!((motion.speed - 20.0).abs() < 0.1, "{} at a step of {} after {}", motion.speed, pair[1], pair[0]);
        }
    }

    #[test]
    fn speed_rises_at_once_and_eases_off() {
        let dt = 0.01;
        let moving = EyeMotion::at_rest(Vec3::ZERO, dt).next(Vec3::X, dt);
        assert!((moving.speed - 100.0).abs() < 0.1);
        let mut stopped = moving.next(Vec3::X, dt);
        assert!(stopped.speed < moving.speed && stopped.speed > 90.0);
        for _ in 0..400 {
            stopped = stopped.next(Vec3::X, dt);
        }
        assert!(stopped.speed < 0.1, "{}", stopped.speed);
    }
}
