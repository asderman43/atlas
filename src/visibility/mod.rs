//! What the camera can see of the terrain (`docs/culling.md`,
//! `docs/visibility.md`): the culling pass and everything it keeps.
//!
//! The tests themselves are pure (`atlas-visibility`). Here they run on the
//! async pool from copies of the stream's nodes, and their answer moves the
//! hidden parts to [`CULLED_LAYER`]. The stream hands each node it builds
//! over ([`Culling::node_built`], [`Culling::node_gone`]) and asks which
//! pieces of a node were seen ([`Culling::seen_of`]), which nodes to
//! rebuild with more of them ([`Culling::take_rebuilds`]) and which stand-ins
//! to build ([`Culling::is_warm`]); it knows nothing else about culling.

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
    occluder::{Blocks, CubeMemory, DepthCube, Rock, RockMap},
    occlusion::{horizon_hidden, surely_open, CullData, Tree, EYE_SLACK, NO_SPACE},
    pieces::{piece_bit, piece_box, pieces_in, pieces_meeting, stand_in_faces, unseen, PieceSet, SeenPieces},
    regions::SampleSpaces,
};
use atlas_voxel::ISO;
use atlas_world::{lod::NodeKey, terrain::Terrain};

use crate::{dev::span, render::MainCamera, terrain::stream::TerrainLod};

/// The render layer culled nodes go to: the sun's shadows see it, the
/// camera doesn't (`docs/culling.md`), so a ridge out of sight still
/// shadows the valley in sight.
pub const CULLED_LAYER: usize = 1;

/// Threads the occlusion by rock runs its tests on, within a culling pass.
const ROCK_THREADS: usize = 4;

/// Half-angle (radians) of the cone round the view whose parts the
/// occlusion by rock tests: the view's corners (38°) and 30° for turning.
const TEST_CONE: f32 = 68.0 * std::f32::consts::PI / 180.0;

/// What the last culling pass did.
#[derive(Clone, Copy, Debug, Default)]
pub struct CullStats {
    pub hidden: usize,
    pub by_caves: usize,
    pub by_horizon: usize,
    pub by_rock: usize,
    pub triangles: usize,
    pub hidden_triangles: usize,
    /// Unbuilt cave pieces and stand-in faces tested, and of those the
    /// ones in sight: built now.
    pub pieces_tested: usize,
    pub pieces_seen: usize,
    /// The pass, and of it the tests on the depth cube.
    pub micros: u128,
    pub rock_micros: u128,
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
    /// The eye last frame, its speed and velocity (smoothed), for the
    /// slack a pass needs ([`horizon_hidden`]) and where the eye may go
    /// while the occlusion by rock holds.
    eye_motion: Option<(Vec3, f32, Vec3)>,
    /// The last pass applied, while its occlusion by rock hides anything:
    /// dropped (applied again without it) once the eye leaves the box it
    /// allowed for or rock it used changes.
    last: Option<CullResult>,
    /// The rock test's cube memory between passes.
    cubes: Vec<CubeMemory>,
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
    /// The pieces of caves seen this session: meshed from then on
    /// (`docs/visibility.md`).
    seen: SeenPieces,
    /// Buried nodes seen into: built from then on, not stand-ins.
    warm: HashSet<NodeKey>,
    /// Nodes with pieces newly seen, for the stream to rebuild.
    rebuild: Vec<NodeKey>,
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
            cubes: Vec::new(),
            eye_cells: None,
            graph: Some(SpaceGraph::default()),
            dirty: true,
            task: None,
            stats: CullStats::default(),
            changes: 0,
            seen: SeenPieces::default(),
            warm: HashSet::default(),
            rebuild: Vec::new(),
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

    /// The pieces of `key` seen: a build meshes them.
    pub(crate) fn seen_of(&self, key: NodeKey) -> PieceSet {
        self.seen.of(key)
    }

    /// Pieces of a built node with surface left out of its mesh.
    pub(crate) fn unmeshed(&self, key: NodeKey) -> PieceSet {
        self.data.get(&key).map_or(0, |d| d.unmeshed)
    }

    /// Nodes with pieces seen since the last call: to rebuild.
    pub(crate) fn take_rebuilds(&mut self) -> Vec<NodeKey> {
        std::mem::take(&mut self.rebuild)
    }

    /// Whether a buried level-0 node was seen into: built, not a stand-in.
    pub(crate) fn is_warm(&self, key: NodeKey) -> bool {
        self.warm.contains(&key)
    }

    /// Buried nodes seen into, and cave pieces seen, this session.
    pub fn warm_count(&self) -> usize {
        self.warm.len()
    }

    pub fn seen_count(&self) -> usize {
        self.seen.len()
    }

    /// Records what a pass found in sight that isn't built: the nodes with
    /// new pieces rebuild, the stand-ins seen into get built.
    fn found(&mut self, seen: Vec<(NodeKey, PieceSet)>, warm: Vec<NodeKey>) {
        for (key, set) in seen {
            if self.seen.insert(key, set) {
                self.rebuild.push(key);
            }
        }
        self.warm.extend(warm);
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

struct CullResult {
    /// The eye it worked from, and how far from it its horizon answer holds.
    eye: Vec3,
    slack: f32,
    /// The ground parts the cave walk hides: none of the spaces they lie in
    /// reached.
    caves: HashSet<Entity>,
    /// Pieces of caves left unbuilt that are in sight, and stand-ins seen
    /// into (with the pieces on the faces seen).
    seen: Vec<(NodeKey, PieceSet)>,
    warm: Vec<NodeKey>,
    pieces_tested: usize,
    pieces_seen: usize,
    rock_micros: u128,
    /// Ground parts with a space joined to the sky, and those with none
    /// (closed in rock: hidden, they cast no shadow worth drawing either).
    sky: HashSet<Entity>,
    closed: HashSet<Entity>,
    behind: HashSet<NodeKey>,
    /// The parts the occlusion by rock hides (`atlas_visibility::occluder`):
    /// right for an eye anywhere in `eye + moves`, while the rock it used
    /// (node, which `Rock`) stays.
    occluded: HashSet<Entity>,
    moves: (Vec3, Vec3),
    rocks: Vec<(NodeKey, usize)>,
    /// The rock test's cube memory, back for the next pass.
    cubes: Vec<CubeMemory>,
    /// The eye node's spaces, if worked out anew.
    eye_cells: Option<(NodeKey, usize, Arc<SampleSpaces>)>,
    /// The graph, back for the next pass.
    graph: Option<SpaceGraph>,
    micros: u128,
}

impl CullResult {
    /// Whether its occlusion by rock still holds: the eye in its box, and
    /// the rock it used still that of the nodes drawn.
    fn occlusion_holds(&self, eye: Vec3, lod: &TerrainLod, data: &HashMap<NodeKey, CullData>) -> bool {
        let d = eye - self.eye;
        d.cmpge(self.moves.0).all()
            && d.cmple(self.moves.1).all()
            && self.rocks.iter().all(|(k, rock)| lod.is_shown(*k) && data.get(k).and_then(|c| c.rock.as_ref()).is_some_and(|r| Arc::as_ptr(r) as usize == *rock))
    }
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
    // must hold that far along (faster rises at once, slower eases off).
    let dt = time.delta_secs().max(1e-4);
    let (speed, velocity) = match culling.eye_motion {
        Some((last, v, vel)) => {
            let now = (eye.distance(last) / dt).min(2000.0);
            let now_vel = ((eye - last) / dt).clamp_length_max(2000.0);
            (if now > v { now } else { v + (now - v) * (dt * 2.0).min(1.0) }, vel + (now_vel - vel) * (dt * 8.0).min(1.0))
        }
        None => (0.0, Vec3::ZERO),
    };
    culling.eye_motion = Some((eye, speed, velocity));
    // The occlusion by rock applied holds only near where its pass allowed
    // for, and over the rock it used: otherwise, apply that pass again
    // without it.
    if culling.last.as_ref().is_some_and(|r| !r.occluded.is_empty() && !r.occlusion_holds(eye, &lod, &culling.data)) {
        let mut last = culling.last.take().expect("checked");
        last.occluded.clear();
        apply_culling(&mut commands, culling, &lod, last);
    }
    if let Some(task) = culling.task.take() {
        if !task.is_finished() {
            culling.task = Some(task);
            return;
        }
        let mut result = block_on(task);
        culling.cubes = std::mem::take(&mut result.cubes);
        culling.graph = result.graph.take();
        culling.found(std::mem::take(&mut result.seen), std::mem::take(&mut result.warm));
        if let Some(cells) = result.eye_cells.take() {
            culling.eye_cells = Some(cells);
        }
        // The eye went further than the pass allowed for (sped up): its
        // horizon answer may hide what is in view now.
        if eye.distance(result.eye) > result.slack {
            result.behind.clear();
        }
        if !result.occlusion_holds(eye, &lod, &culling.data) {
            result.occluded.clear();
        }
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
    // The occlusion by rock allows for the eye going on as it goes, a
    // quarter further, and a little either side; turning drops it.
    let along = velocity * ahead * 1.25;
    let margin = EYE_SLACK + 0.15 * along.length();
    let moves = (along.min(Vec3::ZERO) - margin, along.max(Vec3::ZERO) + margin);
    // The rock of every node drawn, at every level; stand-ins are buried
    // nodes, taken as all rock: one seen into is built. Then the parts to
    // test.
    let shown = |k: &NodeKey| lod.wanted().contains(k) && lod.is_shown(*k);
    let rocks: Vec<(NodeKey, Option<Arc<Rock>>)> = lod.wanted().iter().filter(|k| lod.is_shown(**k)).filter_map(|k| culling.data.get(k).map(|c| (*k, c.rock.clone()))).collect();
    let stand_ins: Vec<NodeKey> = lod.stand_ins().filter(|k| lod.wanted().contains(k) && !culling.is_warm(*k)).collect();
    // Only parts within a cone round the view (Bevy's 45° field, 16:10,
    // reaches 38° off centre; the rest allows for turning): those outside
    // are out of view, and an untested part is never hidden, so turning
    // further only draws more for a pass. (What isn't built is tested all
    // round: turning must find it built.)
    let forward = camera.forward().as_vec3();
    let in_cone = |k: &NodeKey| {
        let r = k.size() as f32 * 0.87;
        let to = (k.min() + k.max()).as_vec3() * 0.5 - eye;
        let d = to.length();
        d <= r || to.dot(forward) / d >= (TEST_CONE - (r / d).min(1.0).asin()).max(0.0).cos().min(1.0) || TEST_CONE - (r / d).min(1.0).asin() >= std::f32::consts::PI
    };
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
    let rock_box = cells(eye + moves.0, eye + moves.1);
    let rock_known = in_window(rock_box);
    let tests: Vec<(Entity, NodeKey, Arc<[u16]>, Arc<Blocks>)> = lod
        .parts()
        .iter()
        .filter(|(k, _)| rock_known != Some(false) && culling.on && shown(k) && in_cone(k) && !crate::dev::exp("norock"))
        .flat_map(|(k, parts)| parts.iter().filter(|p| !p.tree).filter_map(move |p| p.blocks.clone().map(|b| (p.entity, *k, p.spaces.clone(), b))))
        .collect();
    // Every ground part, with the spaces it lies in: the pass answers for
    // these (a part made after it stays drawn).
    let parts: Vec<(Entity, NodeKey, Arc<[u16]>)> = lod.parts().iter().flat_map(|(k, parts)| parts.iter().filter(|p| !p.tree).map(move |p| (p.entity, *k, p.spaces.clone()))).collect();
    let mut cubes = std::mem::take(&mut culling.cubes);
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
        // or not: the walk and the horizon hide nothing then. (What to
        // build still follows the walk.)
        let eye_open = eye_known.unwrap_or_else(|| surely_open(&tree, &data, eye_box.0, eye_box.1));
        // The graph brought to this pass's nodes (the nodes new, rebuilt or
        // gone, and those round them), then the walks on it.
        let mut graph = graph.unwrap_or_default();
        {
            span!("cull: graph");
            graph.update(&tree, &data);
        }
        let reached = if eye_open { graph.cave_walk(eye, space) } else { None };
        let sky = graph.sky_walk();
        let behind = if eye_open { horizon_hidden(eye, &tree, &data, slack) } else { HashSet::default() };
        // Per ground part: hidden by the walk; a space joined to the sky;
        // none (closed in rock).
        let (mut caves, mut sky_parts, mut closed) = (HashSet::default(), HashSet::default(), HashSet::default());
        for (e, k, spaces) in &parts {
            if reached.as_ref().is_some_and(|r| !graph.sees_any(r, *k, spaces)) {
                caves.insert(*e);
            }
            let joined = |s: u16| s != NO_SPACE && graph.space_entered(&sky, *k, s);
            if spaces.iter().any(|&s| joined(s)) {
                sky_parts.insert(*e);
            }
            if spaces.iter().all(|&s| s != NO_SPACE && !joined(s)) {
                closed.insert(*e);
            }
        }
        // Every rock test runs on a cube for one box of eyes, each of them
        // in open space: the parts' tests need the box the eye may go to
        // while the answer is kept; what isn't built is looked for each
        // pass, so the slack ball will do when that box isn't known open.
        let rock_open = rock_known.unwrap_or_else(|| surely_open(&tree, &data, rock_box.0, rock_box.1));
        let moves = if rock_open { moves } else { (Vec3::splat(-slack), Vec3::splat(slack)) };
        let mut jobs: Vec<Job> = Vec::new();
        if rock_open {
            // Parts the walk or the horizon already hide need no test.
            jobs.extend(tests.into_iter().filter(|(_, k, spaces, _)| !behind.contains(k) && reached.as_ref().is_none_or(|r| graph.sees_any(r, *k, spaces))).map(|(e, k, _, b)| Job::Part(e, k, b)));
        }
        // From an eye in open space, the unbuilt pieces of the spaces the
        // walk reached, and the faces of stand-ins those spaces meet.
        if eye_open {
            for (key, set) in unseen(leaves.iter().copied().filter(|k| !behind.contains(k)), &data, &graph, reached.as_ref()) {
                jobs.extend(pieces_in(set).map(|p| Job::Piece(key, p)));
            }
            for (key, faces) in stand_in_faces(&tree, &data, &graph, reached.as_ref(), stand_ins) {
                jobs.extend(faces.into_iter().map(|(lo, hi)| Job::Face(key, lo, hi)));
            }
        }
        let pieces_tested = jobs.iter().filter(|j| !matches!(j, Job::Part(..))).count();
        let rock_started = std::time::Instant::now();
        let (occluded, used, seen_pieces, warm) = {
            span!("cull: rock");
            let map = RockMap::new(rocks);
            // On a few threads, each with its own cube, the tests split by
            // node (nearby tests share the cube's pixels).
            jobs.sort_by_key(|j| {
                let k = j.key();
                (k.level, k.index.x, k.index.z, k.index.y)
            });
            let per = jobs.len().div_ceil(ROCK_THREADS).max(1);
            let map = &map;
            // On the pool (a thread per pass cost a thread and an allocator
            // heap a frame), each in the memory of an earlier pass's cube.
            let work: Vec<_> = jobs.chunks(per).zip(cubes.drain(..).chain(std::iter::repeat_with(CubeMemory::default))).collect();
            let done: Vec<(Vec<Found>, Vec<(NodeKey, usize)>, CubeMemory)> = AsyncComputeTaskPool::get().scope(|scope| {
                for (chunk, memory) in work {
                    scope.spawn(async move {
                        let mut cube = DepthCube::reusing(eye, moves, map, memory);
                        let found = chunk
                            .iter()
                            .filter_map(|j| match j {
                                Job::Part(e, k, b) => cube.hides_part(*k, b).then_some(Found::Hidden(*e)),
                                Job::Piece(k, p) => {
                                    let (lo, hi) = piece_box(*k, *p);
                                    (!cube.hides(lo, hi)).then(|| Found::Seen(*k, piece_bit(*p)))
                                }
                                // A stand-in seen into: built, with the
                                // pieces on that face.
                                Job::Face(k, lo, hi) => (!cube.hides(*lo, *hi)).then(|| Found::Warm(*k, pieces_meeting(*k, *lo, *hi))),
                            })
                            .collect::<Vec<_>>();
                        // The rock its answers read: they hold while that
                        // rock does.
                        let used = cube.rock_used().collect();
                        (found, used, cube.memory())
                    });
                }
            });
            let (mut hidden, mut seen_pieces, mut warm, mut used) = (HashSet::default(), HashMap::<NodeKey, PieceSet>::default(), Vec::new(), Vec::new());
            for (found, rock, memory) in done {
                used.extend(rock);
                for f in found {
                    match f {
                        Found::Hidden(e) => {
                            hidden.insert(e);
                        }
                        Found::Seen(k, set) => *seen_pieces.entry(k).or_default() |= set,
                        Found::Warm(k, set) => {
                            warm.push(k);
                            *seen_pieces.entry(k).or_default() |= set;
                        }
                    }
                }
                cubes.push(memory);
            }
            used.sort_unstable_by_key(|(k, _)| (k.level, k.index.to_array()));
            used.dedup();
            (hidden, used, seen_pieces.into_iter().collect::<Vec<_>>(), warm)
        };
        let pieces_seen = seen_pieces.iter().map(|(_, s)| s.count_ones() as usize).sum();
        CullResult {
            eye,
            slack,
            caves,
            seen: seen_pieces,
            warm,
            pieces_tested,
            pieces_seen,
            rock_micros: rock_started.elapsed().as_micros(),
            sky: sky_parts,
            closed,
            behind,
            occluded,
            moves,
            rocks: used,
            cubes,
            eye_cells,
            graph: Some(graph),
            micros: started.elapsed().as_micros(),
        }
    }));
}

/// A test on the depth cube: whether a part is hidden, a piece of a cave
/// left unbuilt is in sight, or a stand-in's face is.
enum Job {
    Part(Entity, NodeKey, Arc<Blocks>),
    Piece(NodeKey, bevy::math::UVec3),
    Face(NodeKey, Vec3, Vec3),
}

/// What a test found: a part hidden, pieces in sight, a stand-in seen
/// into.
enum Found {
    Hidden(Entity),
    Seen(NodeKey, PieceSet),
    Warm(NodeKey, PieceSet),
}

impl Job {
    fn key(&self) -> NodeKey {
        match self {
            Job::Part(_, k, _) | Job::Piece(k, _) | Job::Face(k, ..) => *k,
        }
    }
}

fn apply_culling(commands: &mut Commands, culling: &mut Culling, lod: &TerrainLod, result: CullResult) {
    let (mut hidden, mut dark, mut by_caves, mut by_horizon, mut by_rock) = (HashSet::default(), HashSet::default(), 0, 0, 0);
    let (mut triangles, mut hidden_triangles) = (0, 0);
    for (key, parts) in lod.shown_parts() {
        let wanted = lod.wanted().contains(&key);
        let behind = culling.on && wanted && result.behind.contains(&key);
        for part in parts {
            triangles += part.triangles;
            if !culling.on || !wanted {
                continue;
            }
            let cave = result.caves.contains(&part.entity);
            let rock = result.occluded.contains(&part.entity);
            by_caves += cave as usize;
            by_horizon += behind as usize;
            by_rock += rock as usize;
            if cave || behind || rock {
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
        by_horizon,
        by_rock,
        triangles,
        hidden_triangles,
        pieces_tested: result.pieces_tested,
        pieces_seen: result.pieces_seen,
        micros: result.micros,
        rock_micros: result.rock_micros,
    };
    culling.culled = hidden;
    culling.last = Some(result);
}
