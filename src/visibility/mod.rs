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
    far::{FarSight, Heights, OVER},
    graph::{SpaceGraph, Spaces},
    lines::{Openings, Solids},
    occlusion::{surely_open, CullData, Tree, EYE_SLACK, NO_SPACE},
    pieces::stand_in_faces,
    regions::SampleSpaces,
    sight::EyeBox,
};
use atlas_voxel::ISO;
use atlas_world::{generator::WorldGen, lod::NodeKey, terrain::Terrain};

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
    /// How the eye moves, for the eyes a pass must answer for
    /// ([`EyeMotion::ahead`]).
    eye_motion: Option<EyeMotion>,
    /// The last pass applied (the census reads it).
    last: Option<CullResult>,
    /// The eye's node's spaces by samples, while it stays as built.
    eye_cells: Option<EyeCells>,
    /// Which spaces meet (`atlas_visibility::graph`): updated and walked in
    /// each pass, away while one is in flight.
    graph: Option<SpaceGraph>,
    /// Which openings between spaces are in sight, away with the graph.
    openings: Openings,
    /// The eye it stays at, whatever the camera does (F4, `probe.rs`).
    frozen: Option<Vec3>,
    /// Counts nodes built and gone.
    version: u32,
    /// Nodes changed (or culling toggled) since the last pass started.
    dirty: bool,
    /// Nodes changed since the last pass started: what is joined to the sky
    /// may have.
    changed: bool,
    task: Option<Task<CullResult>>,
    pub stats: CullStats,
    /// Parts whose layer or visibility changed since the recorder last
    /// took it.
    pub changes: u32,
    /// Buried nodes seen into: built from then on, not stand-ins.
    warm: HashSet<NodeKey>,
    /// Which far nodes to have.
    far: Far,
}

/// The far nodes a line over the ground touches ([`FarSight`]): worked out
/// again off the frame when the eye has moved [`Far::STEP`], or goes
/// elsewhere than it was going.
struct Far {
    sight: FarSight,
    heights: Heights,
    /// The eye it was last asked for, and where that was going.
    eye: Option<[Vec3; 2]>,
    task: Option<Task<FarSight>>,
    /// Keep them all (`ATLAS_ALL_FAR`).
    all: bool,
}

impl Far {
    /// How far the eye moves between two walks, along the ground and up.
    const STEP: Vec3 = Vec3::new(16.0, 4.0, 16.0);

    /// The walk is for the eye now and where it will be this many seconds on,
    /// at most [`Far::AHEAD`] units: what comes into view is built by then.
    const SECS: f32 = 2.0;
    const AHEAD: f32 = 300.0;

    fn follow(&mut self, gen: &WorldGen, motion: EyeMotion) {
        if let Some(task) = self.task.take_if(|t| t.is_finished()) {
            self.sight = block_on(task);
        }
        let ahead = (motion.velocity * Self::SECS).clamp_length_max(Self::AHEAD);
        let to = motion.eye + ahead;
        let moved = self.eye.is_none_or(|[e, t]| (e - motion.eye).abs().cmpgt(Self::STEP).any() || (t - to).abs().cmpgt(2.0 * Self::STEP).any());
        if self.all || self.task.is_some() || !moved {
            return;
        }
        self.eye = Some([motion.eye, to]);
        let (gen, heights) = (gen.clone(), self.heights.clone());
        self.task = Some(AsyncComputeTaskPool::get().spawn(async move {
            span!("horizon walk");
            let eyes = [motion.eye, motion.eye + ahead * 0.5, to];
            FarSight::new(&gen, &heights, if ahead.length() > 1.0 { &eyes } else { &eyes[..1] }, OVER)
        }));
    }
}

/// The eye's node, its culling data's spaces when these were worked out, and
/// its spaces by samples.
type EyeCells = (NodeKey, Arc<Spaces>, Arc<SampleSpaces>);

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
            openings: Openings::default(),
            frozen: None,
            version: 0,
            dirty: true,
            changed: true,
            task: None,
            stats: CullStats::default(),
            changes: 0,
            warm: HashSet::default(),
            far: Far { sight: FarSight::default(), heights: Heights::default(), eye: None, task: None, all: crate::dev::config::config().all_far },
        }
    }
}

impl Culling {
    /// Turns culling on or off; the next pass shows the difference.
    pub fn set_on(&mut self, on: bool) {
        self.on = on;
        self.dirty = true;
    }

    /// Holds the culling at an eye, and with it what is streamed and the
    /// window; or lets it follow the camera again.
    pub(crate) fn freeze(&mut self, eye: Option<Vec3>) {
        self.frozen = eye;
        self.dirty = true;
    }

    pub(crate) fn frozen(&self) -> Option<Vec3> {
        self.frozen
    }

    /// Where the world is seen from: the camera, unless frozen elsewhere.
    pub(crate) fn eye_for(&self, camera: Vec3) -> Vec3 {
        self.frozen.unwrap_or(camera)
    }

    /// Changes when a node is built or goes.
    pub(crate) fn version(&self) -> u32 {
        self.version
    }

    /// Whether the last pass answers for the nodes as they are.
    pub(crate) fn settled(&self) -> bool {
        self.task.is_none() && !self.dirty
    }

    /// A node was built (or rebuilt): what the tests read of it. Its old
    /// parts (`old`) are gone.
    pub(crate) fn node_built(&mut self, key: NodeKey, data: CullData, old: impl IntoIterator<Item = Entity>) {
        self.data.insert(key, data);
        self.version = self.version.wrapping_add(1);
        (self.dirty, self.changed) = (true, true);
        self.forget(old);
    }

    /// A node was retired, with its parts.
    pub(crate) fn node_gone(&mut self, key: NodeKey, parts: impl IntoIterator<Item = Entity>) {
        self.data.remove(&key);
        self.version = self.version.wrapping_add(1);
        (self.dirty, self.changed) = (true, true);
        self.forget(parts);
    }

    fn forget(&mut self, parts: impl IntoIterator<Item = Entity>) {
        for e in parts {
            self.culled.remove(&e);
            self.dark.remove(&e);
        }
    }

    /// Works out at once which far nodes to have round `eye` (at start-up,
    /// before anything is built).
    pub(crate) fn look_far(&mut self, gen: &WorldGen, eye: Vec3) {
        if !self.far.all {
            self.far.sight = FarSight::new(gen, &self.far.heights, &[eye], OVER);
            self.far.eye = Some([eye; 2]);
        }
    }

    /// Whether to have a node, by the horizon walk: near ones always.
    pub(crate) fn wants(&self, key: NodeKey) -> bool {
        self.far.all || self.far.sight.touches(key)
    }

    /// Hides a part (for tests of what reads it).
    #[cfg(test)]
    pub(crate) fn hide(&mut self, part: Entity) {
        self.culled.insert(part);
    }

    /// Whether a part is hidden now.
    pub(crate) fn hides(&self, part: Entity) -> bool {
        self.culled.contains(&part)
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

/// The eye as of a frame, and how it moves.
#[derive(Clone, Copy, Debug)]
struct EyeMotion {
    eye: Vec3,
    /// Units per second, over the last frame.
    velocity: Vec3,
    /// This frame's time step.
    dt: f32,
}

/// How much of the way ahead a pass answers for: all of it, or the most of
/// these that lies in open space.
const REACHES: [f32; 4] = [1.0, 0.5, 0.25, 0.0];

/// Room to each side of the way ahead, per unit of it: for turning.
const TURN: f32 = 0.05;

impl EyeMotion {
    fn at_rest(eye: Vec3, dt: f32) -> Self {
        EyeMotion { eye, velocity: Vec3::ZERO, dt }
    }

    /// A frame on. The culling reads the camera's `GlobalTransform`, which
    /// Bevy works out at the end of a frame: the eye it sees is the last
    /// frame's, moved by *that* frame's time step. Over this frame's, a long
    /// frame before a short one read as a burst of speed.
    fn next(self, eye: Vec3, dt: f32) -> Self {
        EyeMotion { eye, velocity: ((eye - self.eye) / self.dt).clamp_length_max(2000.0), dt }
    }

    /// The eyes from now to `secs` on, for `reach` of the way: along where
    /// it is going, with a little room round it. Flying level, that is no
    /// taller than standing still, so the ground below doesn't matter.
    fn ahead(self, secs: f32, reach: f32) -> EyeBox {
        let travel = self.velocity * (secs * reach);
        EyeBox::swept(self.eye, travel, EYE_SLACK + TURN * travel.length())
    }

    /// The eye, and the one drawn this frame, a step further on.
    fn now(self) -> [Vec3; 2] {
        [self.eye, self.eye + self.velocity * self.dt]
    }

    /// Whether an answer for `eyes` still holds.
    fn within(self, eyes: &EyeBox) -> bool {
        self.now().iter().all(|&e| eyes.holds(e))
    }
}

struct CullResult {
    /// The eyes it answers for, and whether that is less of the way ahead
    /// than wanted, for the rock there.
    eyes: EyeBox,
    cut: bool,
    /// The leaf the eye was in, as a world box.
    home: Option<(Vec3, Vec3)>,
    /// The ground parts hidden by the sight walk (no line from any of
    /// `eyes` reaches a space they lie in), and by the cave walk (none of
    /// their spaces reached from the eye's space): see [`Self::settle`].
    by_sight: HashSet<Entity>,
    by_walk: HashSet<Entity>,
    /// Stand-ins seen into.
    warm: Vec<NodeKey>,
    /// Ground parts with a space joined to the sky, and those with none
    /// (closed in rock: hidden, they cast no shadow worth drawing either).
    /// Kept from pass to pass until a node changes.
    sky: Arc<HashSet<Entity>>,
    closed: Arc<HashSet<Entity>>,
    /// The eye node's spaces, if worked out anew.
    eye_cells: Option<EyeCells>,
    /// The graph, back for the next pass.
    graph: Option<SpaceGraph>,
    openings: Openings,
    micros: u128,
}

impl CullResult {
    /// Drops what doesn't hold for the eye as it moves now; whether that was
    /// anything.
    ///
    /// The sight walk's answer holds for `eyes`. The cave walk's holds
    /// wherever the eye goes in its leaf's space, past `eyes` too, unless
    /// rock was ahead there: the eye may be in it, and see through it. From
    /// the next leaf it doesn't: the walk never goes back against a face it
    /// crossed, and an eye across it may look back.
    fn settle(&mut self, motion: EyeMotion) -> bool {
        let within = motion.within(&self.eyes);
        let at_home = self.home.is_some_and(|(lo, hi)| motion.now().iter().all(|e| e.cmpge(lo).all() && e.cmplt(hi).all()));
        let mut dropped = false;
        if !within {
            dropped |= !self.by_sight.is_empty();
            self.by_sight.clear();
        }
        if !at_home || (self.cut && !within) {
            dropped |= !self.by_walk.is_empty();
            self.by_walk.clear();
        }
        dropped
    }
}

/// After streaming: hides the drawn nodes the camera can't see
/// (`docs/culling.md`), by moving them to [`CULLED_LAYER`]. The pass runs on
/// the async pool from copies whenever the camera has moved or the nodes
/// changed, and is applied when it lands, to the nodes then drawn (one it
/// never saw stays drawn).
pub fn cull_terrain(mut commands: Commands, mut culling: ResMut<Culling>, lod: Res<TerrainLod>, terrain: Res<Terrain>, camera: Query<&GlobalTransform, MainCamera>, time: Res<Time>) {
    let Ok(camera) = camera.single() else { return };
    let culling = &mut *culling;
    let eye = culling.eye_for(camera.translation());
    // How the eye moves: a pass takes a few frames to land, so its answer
    // must hold that far along.
    let dt = time.delta_secs().max(1e-4);
    let motion = culling.eye_motion.map_or(EyeMotion::at_rest(eye, dt), |m| m.next(eye, dt));
    culling.eye_motion = Some(motion);
    culling.far.follow(&lod.gen, motion);
    let mut fresh = false;
    if let Some(task) = culling.task.take() {
        if task.is_finished() {
            let mut result = block_on(task);
            culling.graph = result.graph.take();
            culling.openings = std::mem::take(&mut result.openings);
            if let Some(cells) = result.eye_cells.take() {
                culling.eye_cells = Some(cells);
            }
            culling.warm.extend(std::mem::take(&mut result.warm));
            culling.last = Some(result);
            fresh = true;
        } else {
            culling.task = Some(task);
        }
    }
    // The answer in use, new or not, is asked every frame whether it still
    // holds: the eye may have gone where its pass didn't allow for.
    if let Some(mut last) = culling.last.take() {
        let dropped = last.settle(motion);
        culling.dirty |= dropped;
        if fresh || dropped {
            apply_culling(&mut commands, culling, &lod, &last);
        }
        culling.last = Some(last);
    }
    if culling.task.is_some() {
        return;
    }
    let moved = culling.eye.is_none_or(|e| e.distance(eye) > EYE_SLACK);
    if !moved && !culling.dirty {
        return;
    }
    culling.eye = Some(eye);
    // What is joined to the sky doesn't depend on the eye.
    let skies = culling.last.as_ref().filter(|_| !culling.changed).map(|r| (r.sky.clone(), r.closed.clone()));
    (culling.dirty, culling.changed) = (false, false);
    // The walk runs with culling off too: it also says which caves to build.
    let (split, leaves, data) = (lod.split().clone(), lod.wanted().clone(), culling.data.clone());
    // The eye's node's buffer, when the window holds it (it nearly always
    // does): the walk starts from the open space the eye is in.
    let cell = eye.floor().as_ivec3();
    // Its regions are kept while that node stays as built (its
    // culling data the same): the buffer copy and its regions only when
    // the eye enters a node or it is rebuilt.
    let home = Tree { split: &split, leaves: &leaves }.leaf_at(cell);
    let start = home.filter(|k| lod.window.owns(*k)).map(|k| {
        let built = culling.data.get(&k).map(|c| &c.occlusion.spaces);
        let cells = match &culling.eye_cells {
            Some((key, of, cells)) if *key == k && built.is_some_and(|b| Arc::ptr_eq(b, of)) => Ok(cells.clone()),
            _ => Err((terrain.chunk_buffer(lod.window.local(k)), built.map(|b| (k, b.clone())))),
        };
        (cells, k.min())
    });
    // Enough for the pass and a few frames after it.
    let ahead = culling.stats.micros as f32 * 1e-6 + 4.0 * dt;
    let stand_ins: Vec<NodeKey> = lod.stand_ins().filter(|k| lod.wanted().contains(k) && !culling.is_warm(*k)).collect();
    // Every test here holds only for an eye in open space: a line of sight
    // from inside rock (even just under a surface) leaves it through a back
    // face, which isn't drawn, and goes on to whatever lies beyond. So an
    // answer is used only if every eye it allows for is in cells with no
    // solid corner: from the window's samples, or outside it from the
    // leaves' roofs (`surely_open`) in the pass.
    let in_window = |(lo, hi): (IVec3, IVec3)| {
        let (lo, hi) = (lo - terrain.origin(), hi + IVec3::ONE - terrain.origin());
        let samples = (hi - lo).cmplt(IVec3::splat(64)).all().then(|| (lo.z..=hi.z).flat_map(move |z| (lo.y..=hi.y).flat_map(move |y| (lo.x..=hi.x).map(move |x| IVec3::new(x, y, z)))))?;
        let mut open = true;
        for p in samples {
            open &= terrain.get_i(p)?.density() <= ISO;
        }
        Some(open)
    };
    // The way ahead, or as much of it as is open: shorter stretches are
    // tried up to the first surely open here.
    let mut stretches: Vec<(EyeBox, Option<bool>)> = Vec::with_capacity(REACHES.len());
    for reach in REACHES {
        let eyes = motion.ahead(ahead, reach);
        let known = in_window(eyes.cells());
        stretches.push((eyes, known));
        if known == Some(true) {
            break;
        }
    }
    // Every wanted node's ground parts, with the spaces they lie in: the pass
    // answers for these (a part made after it stays drawn). Not a retiring
    // node's: it is no leaf, so no walk reaches it, and it may be wanted
    // again when the pass lands.
    let parts: Vec<(Entity, NodeKey, Arc<[u16]>)> = lod.parts().iter().filter(|(k, _)| lod.wanted().contains(*k)).flat_map(|(k, parts)| parts.iter().filter(|p| !p.tree).map(move |p| (p.entity, *k, p.spaces.clone()))).collect();
    let graph = culling.graph.take();
    let mut openings = std::mem::take(&mut culling.openings);
    let velocity = motion.velocity;
    culling.task = Some(AsyncComputeTaskPool::get().spawn(async move {
        span!("cull pass");
        let started = std::time::Instant::now();
        let tree = Tree { split: &split, leaves: &leaves };
        let (cells, eye_cells) = match start {
            Some((Ok(cells), min)) => (Some((cells, min)), None),
            Some((Err((buffer, key)), min)) => {
                let cells = Arc::new(SampleSpaces::of_masks(&Masks::of_buffer(&buffer)));
                (Some((cells.clone(), min)), key.map(|(k, of)| (k, of, cells)))
            }
            None => (None, None),
        };
        let space = cells.as_ref().and_then(|(cells, min)| cells.space_at((cell - min).as_uvec3()));
        // An eye that may be in rock sees the far walls of any cave, joined
        // or not: the walks hide nothing then, and nothing new is built
        // from it.
        let open = stretches.iter().position(|(eyes, known)| {
            known.unwrap_or_else(|| {
                let (lo, hi) = eyes.cells();
                surely_open(&tree, &data, lo, hi)
            })
        });
        let (eye_open, eyes, cut) = (open.is_some(), stretches[open.unwrap_or(0)].0, open != Some(0));
        // The graph brought to this pass's nodes (the nodes new, rebuilt or
        // gone, and those round them), then the walks on it.
        let mut graph = graph.unwrap_or_default();
        {
            span!("cull: graph");
            graph.update(&tree, &data);
        }
        let reached = if eye_open { graph.cave_walk(eye, space) } else { None };
        let sight = if eye_open {
            // Only through openings a line gets to, from the eye or from the
            // far end of the way ahead.
            let solids = Solids::new(&tree, &data, eye);
            openings.begin();
            let end = eye + (velocity * ahead * REACHES[open.unwrap_or(0)]);
            let ends = [eye, end];
            let from = if end.distance_squared(eye) > 1.0 { &ends[..] } else { &ends[..1] };
            graph.sight_walk_through(eye, eyes, space, |lo, hi| openings.in_sight(&solids, from, lo, hi))
        } else {
            None
        };
        // Per ground part: hidden by each walk. A node's seams come one after
        // another and are in no space: one answer for them all.
        let (mut by_sight, mut by_walk) = (HashSet::default(), HashSet::default());
        let mut seams: Option<(NodeKey, (bool, bool))> = None;
        for (e, k, spaces) in &parts {
            let seam = spaces[..] == [NO_SPACE];
            let (walk_hides, sight_hides) = match seams {
                Some((of, answer)) if seam && of == *k => answer,
                _ => (
                    reached.as_ref().is_some_and(|r| !graph.sees_any(r, *k, spaces)),
                    sight.as_ref().is_some_and(|r| !r.sees(&graph, *k, spaces, data.get(k).and_then(|d| d.bounds))),
                ),
            };
            if seam {
                seams = Some((*k, (walk_hides, sight_hides)));
            }
            if walk_hides {
                by_walk.insert(*e);
            }
            if sight_hides {
                by_sight.insert(*e);
            }
        }
        // A space joined to the sky; none (closed in rock).
        let (sky, closed) = skies.unwrap_or_else(|| {
            let sky = graph.sky_walk();
            let (mut open, mut closed) = (HashSet::default(), HashSet::default());
            for (e, k, spaces) in parts.iter().filter(|p| p.2[..] != [NO_SPACE]) {
                let joined = |s: u16| s != NO_SPACE && graph.space_entered(&sky, *k, s);
                if spaces.iter().any(|&s| joined(s)) {
                    open.insert(*e);
                }
                if spaces.iter().all(|&s| s != NO_SPACE && !joined(s)) {
                    closed.insert(*e);
                }
            }
            (Arc::new(open), Arc::new(closed))
        });
        // From an eye in open space, what isn't built that is in sight: the
        // stand-ins that the spaces entered touch where a line from the eye
        // reaches them.
        let warm = sight.as_ref().map_or_else(Vec::new, |sight| {
            stand_in_faces(&tree, &data, &graph, Some(&sight.reach), stand_ins, |n, s, lo, hi| sight.sees_box(&graph, n, s, lo, hi)).into_iter().map(|(key, _)| key).collect()
        });
        let home = home.map(|k| (k.min().as_vec3(), k.max().as_vec3()));
        CullResult { eyes, cut, home, by_sight, by_walk, warm, sky, closed, eye_cells, graph: Some(graph), openings, micros: started.elapsed().as_micros() }
    }));
}

fn apply_culling(commands: &mut Commands, culling: &mut Culling, lod: &TerrainLod, result: &CullResult) {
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
}

#[cfg(test)]
mod world_tests;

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
            assert!((motion.velocity - Vec3::X * 20.0).length() < 0.1, "{} at a step of {} after {}", motion.velocity, pair[1], pair[0]);
        }
    }

    /// Flying level and fast, the eyes answered for reach along the way and
    /// no lower than standing still, but for the room to turn; the frames
    /// until the next answer stay within.
    #[test]
    fn the_way_ahead_is_long_and_thin() {
        let dt = 0.0125;
        let v = Vec3::new(-70.0, 0.0, -70.0);
        let start = Vec3::new(300.0, 63.0, 400.0);
        let motion = EyeMotion::at_rest(start - v * dt, dt).next(start, dt);
        let eyes = motion.ahead(4.0 * dt, 1.0);
        let size = (eyes.hi - eyes.lo).as_vec3();
        assert!(size.y < 1.1, "{size}");
        assert!(size.x > 3.5 && size.z > 3.5, "{size}");
        let mut m = motion;
        for _ in 0..3 {
            assert!(m.within(&eyes), "{:?} left {eyes:?}", m.eye);
            m = m.next(m.eye + v * dt, dt);
        }
        // Turning off it, or going on past its end, leaves it.
        assert!(!EyeMotion { eye: start + Vec3::Y, ..motion }.within(&eyes));
        assert!(!EyeMotion { eye: start + v * 5.0 * dt, ..motion }.within(&eyes));
        // Shorter stretches lie in longer ones, down to the eye's own place.
        for w in REACHES.windows(2) {
            let (long, short) = (motion.ahead(0.05, w[0]), motion.ahead(0.05, w[1]));
            assert!(long.lo.cmple(short.lo).all() && long.hi.cmpge(short.hi).all());
        }
        assert_eq!(motion.ahead(0.05, 0.0).cells(), EyeBox::new(start, EYE_SLACK).cells());
    }

    /// Which walk's answer still holds as the eye moves on: the sight
    /// walk's in its box, the cave walk's in the eye's chunk.
    #[test]
    fn an_answer_is_dropped_where_it_stops_holding() {
        let part = || HashSet::from_iter([Entity::from_raw(1)]);
        let answer = |cut| CullResult {
            eyes: EyeBox::new(Vec3::splat(30.0), 1.0),
            cut,
            home: Some((Vec3::ZERO, Vec3::splat(60.0))),
            by_sight: part(),
            by_walk: part(),
            warm: Vec::new(),
            sky: Arc::default(),
            closed: Arc::default(),
            eye_cells: None,
            graph: None,
            openings: Openings::default(),
            micros: 0,
        };
        let still = |x: f32| EyeMotion::at_rest(Vec3::new(x, 30.0, 30.0), 0.01);
        // (cut, eye) â†’ (dropped, by sight kept, by walk kept).
        for (cut, x, want) in [(false, 30.5, (false, true, true)), (false, 35.0, (true, false, true)), (true, 35.0, (true, false, false)), (false, 61.0, (true, false, false))] {
            let mut a = answer(cut);
            let dropped = a.settle(still(x));
            assert_eq!((dropped, !a.by_sight.is_empty(), !a.by_walk.is_empty()), want, "cut {cut}, eye at {x}");
            assert!(!a.settle(still(x)), "dropped twice");
        }
        // Still in the box, but the frame drawn is a step further on.
        let mut a = answer(false);
        assert!(a.settle(EyeMotion { velocity: Vec3::X * 100.0, ..still(30.5) }) && a.by_sight.is_empty());
    }
}
