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
    occlusion::{surely_open, CullData, Tree, EYE_SLACK, NO_SPACE},
    pieces::{pieces_meeting, stand_in_faces, PieceSet, SeenPieces},
    regions::SampleSpaces,
    sight::{unseen_in_sight, EyeBox},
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
    /// Unbuilt cave pieces the walk reached (with those on stand-in faces
    /// seen into): built now.
    pub pieces_seen: usize,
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
    /// The eye last frame and its speed (smoothed), for the slack a pass
    /// needs (the eye box of [`EyeBox`]).
    eye_motion: Option<(Vec3, f32)>,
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
    /// Pieces of caves left unbuilt that are in sight, and stand-ins seen
    /// into (with the pieces on the faces seen).
    seen: Vec<(NodeKey, PieceSet)>,
    warm: Vec<NodeKey>,
    pieces_seen: usize,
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
    // must hold that far along (faster rises at once, slower eases off).
    let dt = time.delta_secs().max(1e-4);
    let speed = match culling.eye_motion {
        Some((last, v)) => {
            let now = (eye.distance(last) / dt).min(2000.0);
            if now > v { now } else { v + (now - v) * (dt * 2.0).min(1.0) }
        }
        None => 0.0,
    };
    culling.eye_motion = Some((eye, speed));
    if let Some(task) = culling.task.take() {
        if !task.is_finished() {
            culling.task = Some(task);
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
        culling.found(std::mem::take(&mut result.seen), std::mem::take(&mut result.warm));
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
        // unbuilt pieces a line from the eye reaches in the spaces entered,
        // and the stand-ins those spaces touch where a line reaches them
        // (built, with the pieces on those faces).
        let (mut seen, mut warm) = (Vec::new(), Vec::new());
        if let Some(sight) = sight.as_ref() {
            seen = unseen_in_sight(leaves.iter().copied(), &data, &graph, Some(sight));
            for (key, faces) in stand_in_faces(&tree, &data, &graph, Some(&sight.reach), stand_ins, |n, s, lo, hi| sight.sees_box(&graph, n, s, lo, hi)) {
                if faces.is_empty() {
                    continue;
                }
                warm.push(key);
                seen.push((key, faces.iter().fold(0, |set, &(lo, hi)| set | pieces_meeting(key, lo, hi))));
            }
        }
        let pieces_seen = seen.iter().map(|(_, s)| s.count_ones() as usize).sum();
        CullResult { eye, slack, by_sight, by_walk, seen, warm, pieces_seen, sky: sky_parts, closed, eye_cells, graph: Some(graph), micros: started.elapsed().as_micros() }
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
        pieces_seen: result.pieces_seen,
        micros: result.micros,
    };
    culling.culled = hidden;
    culling.last = Some(result);
}
