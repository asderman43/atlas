//! Streams terrain LOD nodes around the camera (`world/lod.rs` picks them):
//! builds wanted nodes on the async pool, nearest first, and swaps them in
//! without holes. The window's own chunks are built at startup and remeshed
//! on edits ([`TerrainLod::remesh`]: on the compute pool, from copies, put
//! in place a frame or two later, so the frame never waits for a mesh);
//! everything else comes and goes as the camera moves.

mod caps;
pub(crate) mod far;
pub(crate) mod relight;
pub(crate) mod log;
mod make;
pub mod measure;
mod order;

use caps::{Caps, Faces};

use crate::dev::span;
use crate::render::MainCamera;
use std::{collections::VecDeque, sync::Arc};

use bevy::{
    camera::{primitives::Aabb, visibility::NoAutoAabb},
    light::NotShadowCaster,
    mesh::MeshTag,
    platform::collections::{HashMap, HashSet},
    prelude::*,
    tasks::{block_on, AsyncComputeTaskPool, ComputeTaskPool, Task},
};

use atlas_voxel::VoxelBuffer;
use atlas_mesh::{flying_edges, transition::{packed_patch, plane_axes, Sheet, ALL_FACES}, Masks, Packed, Surface};
use atlas_world::{around::loss, generator::WorldGen, light::{light_at, torch_light}, edits::{EditStore, Overlay}, far::FarCache, foliage::{grass, mushrooms, Felled, Tree as Plant, Tuft}, land::{edited, relight::LEVEL as RELIT}, lod::{ancestor, coarse_face_cached, node_buffer, select, BoundsCache, NodeKey, Window, LEVELS}, terrain::{Terrain, CHUNK}};
use crate::visibility::{far::is_far, sight::{self, Learned}, Culling};
use super::standing::Standing;
use order::{build_order, is_buried, swap_risen};
use crate::render::{
        terrain::material::{terrain_mesh, TerrainMaterial},
        foliage::groups::{tree_groups, TreeGroup},
        foliage::trees::{foliage_mesh, tree_fade, TreeMaterial},
        foliage::impostors::{CardMaterial, ATTRIBUTE_CARD, CARD_LEVEL, KINDS},
    };

/// Nodes being built at once: few, so that what comes into sight doesn't wait behind what
/// may; enough that no thread runs out of them within a frame (4 threads, 5 to 15 ms each).
const IN_FLIGHT: usize = 12;

/// The same with everything built (`ATLAS_ALL`).
const ALL_IN_FLIGHT: usize = 16;

/// Nodes at this level and coarser cast no shadow: they're past the
/// shadow cascades anyway.
const SHADOW_LEVELS: u8 = 3;

/// Trees at this level and coarser cast no shadow (many small shapes are
/// what the cascades pay for).
const TREE_SHADOW_LEVELS: u8 = 2;

/// A tree mesh's `MeshTag` for a crossfade starting now: the start in ms of
/// the shaders' (wrapped) time plus 1, bit 31 set when fading out.
fn fade_tag(time: &Time, out: bool) -> MeshTag {
    let start = (time.elapsed_secs_wrapped() * 1000.0) as u32 + 1;
    MeshTag::new(start | if out { 1 << 31 } else { 0 })
}

/// What is drawn for a node: built nodes have a mesh entity unless empty.
#[derive(Clone, Copy, Debug)]
pub struct Resident {
    pub entity: Option<Entity>,
    /// Whether the entity is visible (see [`swap`]).
    pub shown: bool,
    /// The faces the old patches were made for. Read by nobody: a test makes one.
    #[allow(dead_code)]
    faces: u8,
}

/// Where a node's mesh, built in buffer-local cells, goes.
pub fn node_transform(key: NodeKey) -> Transform {
    Transform::from_translation(key.sample_origin().as_vec3()).with_scale(Vec3::splat(key.step() as f32))
}

/// The node a terrain entity draws: a parent (shown or hidden by the swap)
/// whose children are its mesh's parts: the ground, one mesh for the whole
/// node; its caps ([`caps`]), a part per face that has one; its grass; its trees, in
/// groups shown and hidden on their own (`src/visibility/objects.rs`).
#[derive(Component, Clone, Copy, Debug)]
pub struct Chunk(pub NodeKey);

/// A drawn part of a node's mesh (a child of its entity).
pub(crate) struct Part {
    pub(crate) entity: Entity,
    pub(crate) triangles: usize,
    /// What its mesh takes: 24 a vertex, and its indices.
    pub(crate) bytes: usize,
    /// Some of its trees (`render/foliage/groups.rs`), not ground.
    pub(crate) tree: bool,
    /// Its grass and mushrooms: hidden with the ground they stand on.
    pub(crate) grass: bool,
    /// The number the culling knows the trees by.
    pub(super) object: Option<u32>,
    /// The face it closes off, if it is a cap ([`caps`]).
    seam: Option<usize>,
}

/// A built part of a node's mesh: the ground.
struct BuiltPart {
    /// The face whose seam it closed, when builds made patches; `None`: the ground. (Tests ask.)
    #[allow(dead_code)]
    seam: Option<usize>,
    /// GPU only.
    mesh: Mesh,
    aabb: Aabb,
    triangles: usize,
    bytes: usize,
}

/// What a mesh takes on the GPU.
fn bytes_of(mesh: &Mesh) -> usize {
    let each = mesh.attributes().map(|(a, _)| a.format.size() as usize).sum::<usize>();
    mesh.count_vertices() * each + mesh.indices().map_or(0, |i| i.len() * if matches!(i, bevy::mesh::Indices::U16(_)) { 2 } else { 4 })
}

/// A built node: its mesh parts, culling data and trees.
pub struct Built {
    /// The ground.
    parts: Vec<BuiltPart>,
    /// Its box in the world, its trees' too, if it has a mesh.
    bounds: Option<(Vec3, Vec3)>,
    /// What lines find there ([`crate::visibility::sight`]); `None` for a stand-in, which
    /// says nothing of its chunk.
    learned: Option<Learned>,
    /// All of it under the ground: it casts no shadow (the ground above it
    /// already keeps the sun off anything it could shade).
    buried: bool,
    /// Its grass and mushrooms as one mesh (`render/foliage/trees.rs`): mesh, box, triangles.
    grass: Option<(Mesh, Aabb, usize)>,
    /// Its trees, a mesh a group (cards from [`CARD_LEVEL`] on).
    groups: Vec<TreeGroup>,
    /// What to close it off with, where detail changes.
    faces: Faces,
    /// The trees themselves, of the levels they are kept for ([`TerrainLod::trees`]).
    trees: Vec<Plant>,
    /// What writing its light anew takes ([`relight`]), of the levels that get it.
    relight: Option<relight::Kept>,
}

impl Built {
    /// No surface: all rock, or all air.
    fn uniform(solid: bool) -> Built {
        Built { learned: Some(Learned::of(Err(solid))), faces: if solid { Faces::Rock } else { Faces::Open }, ..Built::stand_in() }
    }

    /// Nothing built: out of sight.
    fn stand_in() -> Built {
        Built { learned: None, parts: Vec::new(), bounds: None, buried: false, grass: None, groups: Vec::new(), faces: Faces::Unknown, trees: Vec::new(), relight: None }
    }
}

/// What a node's build needs from the main thread.
struct Source {
    /// The window's own chunk: its buffer, copied out (`None`: anywhere
    /// else, from the generator).
    window: Option<VoxelBuffer>,
    /// The edits in reach: laid over the generated buffer.
    edits: Overlay,
    /// The edits its light can see, from toward the sun too (`land::edited`).
    sunward: Overlay,
    /// The cells of its buffer that torches' flames are in, if the build is to give their light: on
    /// a graphics card that can't.
    torches: Vec<IVec3>,
    /// Where it is read from and saved to: of a far node with no edits in reach.
    disk: Option<Arc<FarCache>>,
}

/// Edit remeshes started together: put in place together, once all are
/// built, so a seam between two of them never shows one side new and the
/// other old.
struct EditBatch {
    tasks: Vec<(NodeKey, Task<Built>)>,
    /// When it started (for recordings).
    started: std::time::Instant,
}

/// The terrain's LOD state.
#[derive(Resource)]
pub struct TerrainLod {
    pub gen: WorldGen,
    pub window: Window,
    pub material: Handle<TerrainMaterial>,
    pub tree_material: Handle<TreeMaterial>,
    /// Far trees' cards (`render/foliage/impostors.rs`): their material, and the
    /// baked kinds' extents (`None` until the atlas is baked: one shape per
    /// tree, as before).
    pub card_material: Handle<CardMaterial>,
    pub card_extents: Option<[Vec2; KINDS.len()]>,
    /// Far chunks on disk ([`far`]); `None`: all is made, and nothing written.
    pub far_cache: Option<Arc<FarCache>>,
    /// Trees felled: gone for good (saved). Change it through
    /// [`Self::fell`].
    pub felled: Felled,
    /// The trees of nodes of the levels that are relit, whether their ground is there or not:
    /// for felling, and for new light after an edit.
    pub(super) trees: HashMap<NodeKey, Arc<[Plant]>>,
    split: HashSet<NodeKey>,
    pub(super) wanted: HashSet<NodeKey>,
    resident: HashMap<NodeKey, Resident>,
    pending: HashMap<NodeKey, Task<Built>>,
    pub(super) bounds: BoundsCache,
    /// Built from data that changed since (edits far out, a window move, a
    /// load): rebuilt, then replaced in place.
    stale: HashSet<NodeKey>,
    /// Builds in flight whose samples were edited after they were copied:
    /// put in place when done, then built again.
    outdated: HashSet<NodeKey>,
    /// Rebuilt before anything else: nodes come into sight (a gap until built).
    urgent: HashSet<NodeKey>,
    /// Edit remeshes in flight, oldest first.
    remeshes: VecDeque<EditBatch>,
    /// Per built node, its mesh's parts.
    parts: HashMap<NodeKey, Vec<Part>>,
    /// Resident nodes out of sight ([`Self::out_of_sight`]): nothing built, nothing kept
    /// but what lines find there, and trees that may be in sight all the same.
    pub(super) beyond: HashSet<NodeKey>,
    pub(super) standing: Standing,
    /// Nodes whose samples changed while a stand-in was there: what the fan knew of them
    /// is wrong.
    unlearned: Vec<NodeKey>,
    /// Per node wanted, when a line last asked for it, or it was built.
    touched: HashMap<NodeKey, f32>,
    /// What closes chunks off where detail changes.
    caps: Caps,
    /// Light written anew after an edit, in chunks that aren't built again.
    pub(crate) relight: relight::Relight,
    /// Per node wanted in the place of an old one, whether it is under the ground.
    buried: HashMap<NodeKey, bool>,
    /// Tree meshes crossfading: until when (elapsed seconds), and whether
    /// they go then (an old node's, detached from it) or stay (a new one's).
    fading: Vec<(Entity, f32, bool)>,
    /// Trees, cards and grass are shown (the console's `trees off`).
    pub foliage: bool,
    /// Seconds a crossfade takes ([`tree_fade`]).
    tree_fade: f32,
    /// Replaced meshes, still drawn for [`OVERLAP_FRAMES`] more frames: an
    /// entity shown or spawned this frame is drawn by Bevy only from the
    /// next one, so despawning what it replaces at once left a hole for a
    /// frame (chunks blinking out when moving fast). The entity, its mesh
    /// parts' meshes, and the frames left.
    doomed: Vec<(Entity, Vec<AssetId<Mesh>>, u32)>,
    /// This frame's work so far ([`StreamStats`]).
    pub stats: StreamStats,
}

/// Frames a replaced node or part stays drawn beside its replacement.
const OVERLAP_FRAMES: u32 = 3;

/// One frame's streaming work, for `ATLAS_FRAME_LOG` and recordings (`dev::record::record_frames`
/// takes it each frame).
#[derive(Clone, Copy, Debug, Default)]
pub struct StreamStats {
    /// Nodes put in place, and their parts' triangles.
    pub installed: u32,
    pub installed_triangles: u32,
    /// Nodes swapped out, and entities despawned (replaced parts whose
    /// overlap ran out, faded trees).
    pub retired: u32,
    pub despawned: u32,
    /// The window moved ([`TerrainLod::set_window`]).
    pub window_moved: bool,
    /// Wanted nodes neither built nor building, when last counted.
    pub queue: u32,
    /// Parts the culling result changed (layer or visibility).
    pub cull_changes: u32,
    /// Main-thread time in `stream_terrain`: selecting, installing, queueing
    /// (collect + sort + spawn), swapping; and the window swap.
    pub select_ms: f32,
    pub install_ms: f32,
    pub queue_ms: f32,
    pub swap_ms: f32,
    pub window_ms: f32,
}

impl TerrainLod {
    pub fn new(gen: WorldGen, window: Window, material: Handle<TerrainMaterial>) -> Self {
        TerrainLod {
            gen,
            window,
            material,
            tree_material: Handle::default(),
            card_material: Handle::default(),
            card_extents: None,
            far_cache: None,
            felled: Felled::default(),
            trees: HashMap::default(),
            split: HashSet::default(),
            wanted: HashSet::default(),
            resident: HashMap::default(),
            pending: HashMap::default(),
            bounds: BoundsCache::default(),
            stale: HashSet::default(),
            outdated: HashSet::default(),
            urgent: HashSet::default(),
            remeshes: VecDeque::new(),
            parts: HashMap::default(),
            unlearned: Vec::new(),
            beyond: HashSet::default(),
            standing: Standing::default(),
            touched: HashMap::default(),
            caps: Caps::default(),
            relight: relight::Relight::default(),
            buried: HashMap::default(),
            fading: Vec::new(),
            foliage: true,
            tree_fade: tree_fade(),
            doomed: Vec::new(),
            stats: StreamStats::default(),
        }
    }

    /// The selection's leaves: the nodes wanted.
    pub(crate) fn wanted(&self) -> &HashSet<NodeKey> {
        &self.wanted
    }

    /// Whether a node is resident and shown (see [`swap`]).
    pub(crate) fn is_shown(&self, key: NodeKey) -> bool {
        self.resident.get(&key).is_some_and(|r| r.shown)
    }

    /// Every built node's parts.
    #[cfg(test)]
    pub(crate) fn parts(&self) -> &HashMap<NodeKey, Vec<Part>> {
        &self.parts
    }

    /// Every node shown, whether it has a mesh.
    pub(crate) fn shown_nodes(&self) -> impl Iterator<Item = (NodeKey, bool)> + '_ {
        self.resident.iter().filter(|r| r.1.shown).map(|(k, r)| (*k, r.entity.is_some()))
    }

    /// The parts of every shown node with a mesh.
    pub(crate) fn shown_parts(&self) -> impl Iterator<Item = (NodeKey, &[Part])> + '_ {
        self.drawn_keys().map(|k| (k, self.parts.get(&k).map_or(&[][..], |p| &p[..])))
    }

    /// Nodes drawn (with a mesh), and being built.
    pub fn counts(&self) -> (usize, usize) {
        (self.drawn_keys().count(), self.pending.len())
    }

    /// Every drawn part of a shown node, and the trees of those that aren't there: its level,
    /// entity, triangles and whether it is trees or grass (for the debug page's counts).
    pub fn drawn_parts(&self) -> impl Iterator<Item = (u8, Entity, usize, bool)> + '_ {
        let shown = self.shown_parts().flat_map(|(key, parts)| parts.iter().map(move |p| (key, p)));
        shown.chain(self.standing.parts()).map(|(key, p)| (key.level, p.entity, p.triangles, p.tree || p.grass))
    }

    /// The shown nodes with a mesh.
    pub fn drawn_keys(&self) -> impl Iterator<Item = NodeKey> + '_ {
        self.resident.iter().filter(|(_, r)| r.entity.is_some() && r.shown).map(|(&k, _)| k)
    }

    /// The meshes of trees that are there, of chunks that aren't too; and of these, those the
    /// culling hides: how many, their triangles and bytes.
    pub fn tree_counts(&self, culling: &Culling) -> [(usize, usize, usize); 2] {
        let trees = || self.parts.values().flatten().filter(|p| p.tree).chain(self.standing.parts().map(|p| p.1));
        let sum = |parts: &mut dyn Iterator<Item = &Part>| parts.fold((0, 0, 0), |(n, t, b), p| (n + 1, t + p.triangles, b + p.bytes));
        [sum(&mut trees()), sum(&mut trees().filter(|p| p.object.is_some_and(|id| !culling.objects.draws(id))))]
    }

    /// The entities of a node's trees that the culling draws.
    #[cfg(test)]
    pub(crate) fn trees_drawn<'a>(&'a self, key: NodeKey, culling: &'a Culling) -> impl Iterator<Item = Entity> + 'a {
        let parts = self.parts.get(&key).into_iter().flatten().chain(self.standing.of(key));
        parts.filter(|p| p.object.is_some_and(|id| culling.objects.draws(id))).map(|p| p.entity)
    }

    /// Trees of chunks that aren't there, in the place of ones still drawn: hidden till those go.
    pub(crate) fn waiting_trees(&self) -> impl Iterator<Item = Entity> + '_ {
        self.standing.waiting(|k| self.is_shown(k))
    }

    /// Node builds in flight.
    pub fn building(&self) -> usize {
        self.pending.len()
    }

    pub fn is_resident(&self, key: NodeKey) -> bool {
        self.resident.contains_key(&key)
    }

    fn source(&self, key: NodeKey, terrain: &Terrain, edits: &EditStore) -> Source {
        let window = self.window.owns(key).then(|| terrain.chunk_buffer(self.window.local(key)));
        let (lo, hi) = edited::light_box(key);
        let sunward = edits.overlay(lo, hi);
        // Edits toward the sun change its light: it is then neither read nor saved.
        let disk = self.far_cache.clone().filter(|_| is_far(key) && sunward.is_empty());
        Source { window, edits: edits_for(key, edits), sunward, torches: self.relight.torches_to_build(key), disk }
    }

    /// Moves the window. The chunks it owned and now owns have the same
    /// samples either way (the window is the generator plus the edits), so
    /// they stay drawn as built, and builds in flight stay good.
    pub fn set_window(&mut self, window: Window) {
        self.window = window;
        self.stats.window_moved = true;
    }

    /// Marks the coarse nodes whose buffers read the world samples
    /// `min..=max` for a rebuild in the background (level 0 remeshes at
    /// once: [`Self::remesh`]), those being built too: they may have copied
    /// the samples before the edit.
    pub fn edited(&mut self, min: IVec3, max: IVec3) {
        let reads = |k: &&NodeKey| {
            let lo = k.sample_origin();
            let hi = lo + (CHUNK as i32 - 1) * k.step();
            k.level > 0 && lo.cmple(max).all() && hi.cmpge(min).all()
        };
        let read: Vec<NodeKey> = self.resident.keys().filter(reads).copied().collect();
        self.make_stale(read);
        self.outdated.extend(self.pending.keys().filter(reads).copied());
        self.unlearned.extend(self.beyond.iter().filter(reads).copied());
        self.standing.changed(|k| reads(&k));
        self.standing.light_changed(min, max);
        self.relight.edited(min, max);
    }

    /// The samples of these nodes changed: to be rebuilt. Two of one level don't fit while only
    /// one of them is, so they are closed off until then.
    fn make_stale(&mut self, keys: Vec<NodeKey>) {
        for key in keys {
            self.stale.insert(key);
            self.touch_caps(key);
        }
    }

    /// Marks every resident node for a rebuild, and drops the builds in
    /// flight: the edits changed everywhere (a save was loaded).
    pub fn rebuild_all(&mut self) {
        self.pending.clear();
        self.remeshes.clear();
        self.relight.load_over();
        let all: Vec<NodeKey> = self.resident.keys().copied().collect();
        self.load_over(all);
        self.unlearned.extend(self.beyond.iter().copied());
        self.standing.changed(|_| true);
    }

    /// The nearest standing tree the ray from `origin` along `dir` (unit)
    /// meets within `reach`: its node, the tree, and the distance. Trunks
    /// and canopies are upright cylinders.
    pub fn tree_hit(&self, origin: Vec3, dir: Vec3, reach: f32) -> Option<(NodeKey, Plant, f32)> {
        let mut best: Option<(NodeKey, Plant, f32)> = None;
        for (&key, trees) in self.trees.iter().filter(|t| t.0.level == 0) {
            let (lo, hi) = (key.min().as_vec3() - 20.0, key.max().as_vec3() + 20.0);
            if !ray_meets_box(origin, dir, reach, lo, hi) {
                continue;
            }
            for tree in trees.iter() {
                if self.felled.contains(tree.cell) {
                    continue;
                }
                let h = tree.height();
                let crown = if tree.kind == atlas_world::foliage::Kind::Bush { 0.0 } else { 0.45 * h };
                let pieces = [(tree.trunk() + 0.3, tree.root.y - 1.0, tree.root.y + crown), (0.3 * h, tree.root.y + crown, tree.root.y + h)];
                for (r, y0, y1) in pieces {
                    if let Some(t) = ray_cylinder(origin, dir, tree.root.xz(), r, y0, y1) {
                        if t <= reach && best.as_ref().is_none_or(|b| t < b.2) {
                            best = Some((key, *tree, t));
                        }
                    }
                }
            }
        }
        best
    }

    /// Fells `tree` for good, and marks the coarse nodes over it for a
    /// rebuild; the caller remeshes its level-0 node. False if it was
    /// already felled.
    pub fn fell(&mut self, tree: &Plant) -> bool {
        if !self.felled.insert(tree.cell) {
            return false;
        }
        let r = IVec3::splat(4);
        let p = tree.root.as_ivec3();
        self.edited(p - r, p + r);
        true
    }

    /// Whether edit remeshes are in flight.
    pub fn remeshing(&self) -> bool {
        !self.remeshes.is_empty()
    }

    /// What waits for a remesh now: these, and those being remeshed.
    pub fn note_remeshes(&mut self, dirty: impl IntoIterator<Item = NodeKey>) {
        let under_way = self.remeshes.iter().flat_map(|b| b.tasks.iter().map(|t| t.0));
        let waiting = dirty.into_iter().chain(under_way).collect();
        self.wait_for_remeshes(waiting);
    }

    /// Starts remeshing level-0 nodes after an edit: their sources are
    /// copied here (the window's chunk buffers, the edits in reach), the
    /// meshes built on the compute pool, all at once, and put in place by
    /// [`Self::finish_remeshes`] when every one is done. The old meshes
    /// stay drawn until then.
    pub fn remesh(&mut self, terrain: &Terrain, edits: &EditStore, keys: impl IntoIterator<Item = NodeKey>) {
        let pool = ComputeTaskPool::get();
        let mut tasks = Vec::new();
        for key in keys {
            if !self.is_resident(key) {
                // Its first build may have read the old samples.
                if self.pending.contains_key(&key) {
                    self.outdated.insert(key);
                }
                continue;
            }
            // A background build of it read the old samples.
            self.cancel(key);
            let source = self.source(key, terrain, edits);
            let (gen, cache, felled) = (self.gen.clone(), self.bounds.clone(), self.felled.clone());
            let cards = self.card_extents;
            tasks.push((key, pool.spawn(async move {
                span!("edit remesh");
                build_mesh(key, &gen, source, &cache, ALL_FACES, &felled, cards, 1)
            })));
        }
        if !tasks.is_empty() {
            crate::dev::record::event("remesh", || format!("{} chunks started", tasks.len()));
            self.remeshes.push_back(EditBatch { tasks, started: std::time::Instant::now() });
        }
    }

    /// Puts finished edit remeshes in place, oldest batch first, each only
    /// once all of its meshes are built.
    pub fn finish_remeshes(&mut self, commands: &mut Commands, meshes: &mut Assets<Mesh>, handles: &Query<&Mesh3d>, culling: &mut Culling) {
        while self.remeshes.front().is_some_and(|b| b.tasks.iter().all(|(_, t)| t.is_finished())) {
            let batch = self.remeshes.pop_front().unwrap();
            crate::dev::record::event("remesh", || format!("{} chunks in place after {:.1} ms", batch.tasks.len(), batch.started.elapsed().as_secs_f64() * 1000.0));
            for (key, task) in batch.tasks {
                let built = block_on(task);
                // Retired meanwhile (the camera moved on): nothing to replace.
                if !self.is_resident(key) {
                    continue;
                }
                self.install(commands, meshes, handles, culling, key, built);
            }
        }
    }

    /// Drops a build in flight: its inputs changed.
    pub fn cancel(&mut self, key: NodeKey) {
        self.pending.remove(&key);
    }

    /// Puts a built node in place: a new node is spawned hidden (the swap
    /// shows it); a rebuilt one keeps its visibility.
    pub fn install(&mut self, commands: &mut Commands, meshes: &mut Assets<Mesh>, handles: &Query<&Mesh3d>, culling: &mut Culling, key: NodeKey, built: Built) {
        span!("install node");
        let Built { parts, bounds, learned, buried, grass, groups, faces, trees, relight } = built;
        self.relight.gone(key);
        if let Some(relight::Kept::Plain { solid, news }) = relight {
            self.relight.plain(key, solid, news);
        }
        // A stand-in: the ground goes, the trees may stay.
        let leaves = learned.is_none();
        let was_built = self.resident.contains_key(&key) && !self.beyond.contains(&key);
        self.stats.installed += 1;
        self.stats.installed_triangles += parts.iter().map(|p| p.triangles as u32).sum::<u32>();
        self.beyond.remove(&key);
        if !leaves {
            self.trees.remove(&key);
        }
        if !trees.is_empty() {
            self.trees.insert(key, trees.into());
        }
        let was_stale = self.stale.remove(&key);
        self.urgent.remove(&key);
        self.keep_faces(key, faces);
        let shown = self.resident.get(&key).is_some_and(|r| r.shown);
        let old = self.resident.get(&key).and_then(|r| r.entity);
        // The old parts go (a few frames later, so the new ones are drawn
        // by then); the new ones are spawned fresh (so each gets its mesh's
        // bounds) and drawn until the next culling pass says otherwise.
        let (mut old_trees, old_parts): (Vec<Part>, Vec<Part>) = self.parts.remove(&key).unwrap_or_default().into_iter().partition(|p| p.tree);
        if !leaves {
            old_trees.extend(self.standing.take(key));
            self.replace_trees(handles, culling, old_trees);
        } else if was_built {
            self.standing.keep(commands, key, old_trees, was_stale, culling.now());
        }
        culling.node_built(key, bounds, learned);
        for part in old_parts {
            if shown {
                let mesh = handles.get(part.entity).map(|h| h.id()).into_iter().collect();
                self.doomed.push((part.entity, mesh, OVERLAP_FRAMES));
            } else {
                despawn(commands, meshes, handles, part.entity);
            }
        }
        let entity = match (old, parts.is_empty()) {
            (Some(e), true) => {
                if shown {
                    self.doomed.push((e, Vec::new(), OVERLAP_FRAMES));
                } else {
                    commands.entity(e).despawn();
                }
                None
            }
            (None, true) => None,
            (old, false) => {
                let e = old.unwrap_or_else(|| {
                    commands
                        .spawn((
                            Name::new(format!("Terrain L{} {}", key.level, key.index)),
                            Chunk(key),
                            node_transform(key),
                            if shown { Visibility::Inherited } else { Visibility::Hidden },
                        ))
                        .id()
                });
                let no_shadow = key.level >= SHADOW_LEVELS || buried;
                let mut ground = None;
                let mut parts: Vec<Part> = parts
                    .into_iter()
                    .map(|BuiltPart { mesh, aabb, triangles, bytes, .. }| {
                        let mesh = meshes.add(mesh);
                        ground = Some((mesh.id(), aabb));
                        let mut child = commands.spawn((Mesh3d(mesh), aabb, NoAutoAabb, MeshMaterial3d(self.material.clone()), Transform::IDENTITY, Visibility::Inherited, ChildOf(e)));
                        if no_shadow {
                            child.insert(NotShadowCaster);
                        }
                        Part { entity: child.id(), triangles, bytes, tree: false, grass: false, object: None, seam: None }
                    })
                    .collect();
                if let Some(((mesh, aabb), kept)) = ground.zip(relight) {
                    self.relight.built(key, mesh, aabb, kept);
                }
                let foliage = !crate::dev::exp("notrees");
                if let Some((mesh, aabb, triangles)) = grass.filter(|_| foliage) {
                    let bytes = bytes_of(&mesh);
                    let child = commands.spawn((Mesh3d(meshes.add(mesh)), aabb, NoAutoAabb, Transform::IDENTITY, self.foliage_visibility(true), MeshMaterial3d(self.tree_material.clone()), ChildOf(e)));
                    parts.push(Part { entity: child.id(), triangles, bytes, tree: false, grass: true, object: None, seam: None });
                }
                if foliage {
                    parts.extend(self.spawn_trees(commands, meshes, culling, key, groups, Some(e), true));
                }
                self.parts.insert(key, parts);
                Some(e)
            }
        };
        self.resident.insert(key, Resident { entity, shown, faces: ALL_FACES });
    }

    fn foliage_visibility(&self, shown: bool) -> Visibility {
        if self.foliage && shown { Visibility::Inherited } else { Visibility::Hidden }
    }

    /// Spawns a node's trees, a part a group, each hidden or not as the culling knows: children of
    /// the node's entity, or on their own (the node isn't there).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn spawn_trees(&self, commands: &mut Commands, meshes: &mut Assets<Mesh>, culling: &mut Culling, key: NodeKey, groups: Vec<TreeGroup>, node: Option<Entity>, shown: bool) -> Vec<Part> {
        let mut spawn = |TreeGroup { group, mesh, aabb, triangles }: TreeGroup| {
            let bytes = bytes_of(&mesh);
            let cards = mesh.attribute(ATTRIBUTE_CARD).is_some();
            let mut child = commands.spawn((Mesh3d(meshes.add(mesh)), aabb, NoAutoAabb, self.foliage_visibility(shown)));
            match node {
                Some(e) => child.insert((Transform::IDENTITY, ChildOf(e))),
                None => child.insert(node_transform(key)),
            };
            if cards {
                child.insert(MeshMaterial3d(self.card_material.clone()));
            } else {
                child.insert(MeshMaterial3d(self.tree_material.clone()));
            }
            if key.level >= TREE_SHADOW_LEVELS {
                child.insert(NotShadowCaster);
            }
            let entity = child.id();
            let object = Some(culling.objects.add(commands, group, entity));
            Part { entity, triangles, bytes, tree: true, grass: false, object, seam: None }
        };
        groups.into_iter().map(&mut spawn).collect()
    }

    /// A node's trees are made anew: the old ones stay as they are until the new are drawn.
    pub(super) fn replace_trees(&mut self, handles: &Query<&Mesh3d>, culling: &mut Culling, old: Vec<Part>) {
        for part in old {
            if let Some(id) = part.object {
                culling.objects.remove(id);
            }
            let mesh = handles.get(part.entity).map(|h| h.id()).into_iter().collect();
            self.doomed.push((part.entity, mesh, OVERLAP_FRAMES));
        }
    }

    /// Selects the nodes round `camera`. Nothing is built unasked: [`stream_terrain`] builds
    /// what lines get to; [`Self::start_progress`] says when all are in.
    pub fn start_all(&mut self, camera: Vec3) {
        let selection = select(camera, self.window, crate::dev::config::config().view_distance, &self.split);
        self.split = selection.split;
        self.wanted = selection.leaves.into_iter().collect();
    }

    /// Starts building a node on the async pool, from the samples as they
    /// are now.
    fn start_build(&mut self, key: NodeKey, terrain: &Terrain, edits: &EditStore) {
        let source = self.source(key, terrain, edits);
        let (gen, cache, felled, cards) = (self.gen.clone(), self.bounds.clone(), self.felled.clone(), self.card_extents);
        self.outdated.remove(&key);
        self.pending.insert(key, AsyncComputeTaskPool::get().spawn(async move { build_mesh(key, &gen, source, &cache, ALL_FACES, &felled, cards, 1) }));
    }

    /// The wanted nodes to build: missing or stale, and not being built. One
    /// that goes `unbuilt` (out of sight) has
    /// nothing to build, whatever marked it stale: queued, it took a build's
    /// place, and was dropped and queued again every frame.
    fn to_build(&self, unbuilt: &HashSet<NodeKey>) -> Vec<NodeKey> {
        self.wanted.iter().filter(|k| (!self.resident.contains_key(*k) || self.stale.contains(*k)) && !self.pending.contains_key(*k) && !unbuilt.contains(*k)).copied().collect()
    }

    /// Fills the build queue ([`IN_FLIGHT`]), nearest first.
    #[allow(clippy::too_many_arguments)]
    fn queue_builds(&mut self, commands: &mut Commands, meshes: &mut Assets<Mesh>, handles: &Query<&Mesh3d>, culling: &mut Culling, terrain: &Terrain, edits: &EditStore, eye: Vec3, unbuilt: &HashSet<NodeKey>) {
        let at_once = if crate::dev::config::config().all { ALL_IN_FLIGHT } else { IN_FLIGHT };
        let todo = self.to_build(unbuilt);
        self.stats.queue = todo.len() as u32;
        // Known sky or bedrock needs no build, nor a place among them: an old node out of sight
        // that waits for one is drawn again meanwhile, and then all in its place is built.
        let (empty, todo): (Vec<NodeKey>, Vec<NodeKey>) =
            todo.into_iter().partition(|k| !self.window.owns(*k) && self.bounds.known_empty(*k) && edits_for(*k, edits).is_empty());
        for key in empty {
            let solid = self.bounds.known_uniform(key).unwrap_or(false);
            self.install(commands, meshes, handles, culling, key, Built::uniform(solid));
        }
        if self.pending.len() >= at_once {
            return;
        }
        for key in self.in_order(todo, culling, eye).into_iter().take(at_once - self.pending.len()) {
            self.start_build(key, terrain, edits);
        }
    }

    /// `todo` in the order to build it, by what the screen lacks.
    fn in_order(&self, todo: Vec<NodeKey>, culling: &Culling, eye: Vec3) -> Vec<NodeKey> {
        let old = || self.resident.iter().filter(|(k, r)| !self.wanted.contains(*k) && is_drawn(**k, r, &self.parts, &self.standing, culling));
        // Of some only trees are drawn, on no ground: a line that gets there finds nothing.
        let ground: Vec<NodeKey> = old().filter(|o| o.1.entity.is_some()).map(|o| *o.0).collect();
        let old: Vec<NodeKey> = old().map(|o| *o.0).collect();
        build_order(todo, &old, &self.urgent, eye, |k, instead| {
            let rank = culling.sight().rank(k, instead);
            if instead && !ground.iter().any(|o| o.overlaps(k)) { rank.min(culling.sight().rank(k, false)) } else { rank }
        })
    }

    /// The old nodes that go, and which new ones show ([`swap_risen`]).
    fn swaps(&self, culling: &Culling) -> (Vec<NodeKey>, Vec<(NodeKey, bool)>) {
        // Its ground, or trees on it, though its ground is out of sight. (Not trees that stand
        // without it: the ground in their place matters more.)
        let drawn = |k: &NodeKey| self.resident.get(k).is_some_and(|r| r.entity.is_some() && is_drawn(*k, r, &self.parts, &self.standing, culling));
        let rising = |k: &NodeKey| self.beyond.contains(k) && (self.stale.contains(k) || self.pending.contains_key(k));
        swap_risen(&self.wanted, &self.resident, drawn, rising)
    }

    /// Stand-ins in sight are to be built (`risen`), those out of it (`unbuilt`) aren't, whatever
    /// marked them.
    fn mark_rising(&mut self, risen: Vec<NodeKey>, unbuilt: &HashSet<NodeKey>) {
        let calm: Vec<NodeKey> = self.stale.iter().filter(|k| unbuilt.contains(*k)).copied().collect();
        let risen = risen.into_iter().filter(|k| !self.stale.contains(k)).collect::<Vec<_>>();
        for key in calm {
            self.stale.remove(&key);
            self.stand_in_marked(key);
        }
        for key in risen {
            self.stale.insert(key);
            self.stand_in_marked(key);
        }
    }

    /// Takes a node away. A shown one stays drawn a few frames (with its
    /// parts, which go with it): what is shown in its place this frame is
    /// drawn only from the next. Its trees in sight fade out on their own.
    fn retire(&mut self, commands: &mut Commands, meshes: &mut Assets<Mesh>, handles: &Query<&Mesh3d>, culling: &mut Culling, time: &Time, key: NodeKey) {
        self.forget_faces(key);
        self.relight.gone(key);
        let was_shown = self.is_shown(key);
        let mut doomed_meshes = Vec::new();
        let mut parts = self.parts.remove(&key).unwrap_or_default();
        parts.extend(self.standing.take(key));
        culling.node_gone(key);
        for part in parts {
            let drawn = part.object.is_some_and(|id| culling.objects.remove(id).0);
            if part.tree && !(was_shown && drawn) {
                despawn(commands, meshes, handles, part.entity);
            } else if part.tree {
                // Its trees stay a moment on their own, fading out while the
                // new node's fade in.
                commands.entity(part.entity).remove::<ChildOf>().insert((node_transform(key), fade_tag(time, true)));
                // Still fading in (shown less than a fade ago): that entry
                // would end by tagging it opaque, mid fade-out.
                self.fading.retain(|(f, ..)| *f != part.entity);
                self.fading.push((part.entity, time.elapsed_secs() + self.tree_fade, true));
            } else if was_shown {
                doomed_meshes.extend(handles.get(part.entity).map(|h| h.id()));
            } else {
                despawn(commands, meshes, handles, part.entity);
            }
        }
        if let Some(Resident { entity: Some(e), .. }) = self.resident.remove(&key) {
            if was_shown {
                self.doomed.push((e, doomed_meshes, OVERLAP_FRAMES));
            } else {
                commands.entity(e).despawn();
            }
        }
        self.trees.remove(&key);
        self.stale.remove(&key);
        self.urgent.remove(&key);
        self.beyond.remove(&key);
    }

    pub(crate) fn is_beyond(&self, key: NodeKey) -> bool {
        self.beyond.contains(&key)
    }

    /// Nodes waiting for a rebuild.
    #[cfg(test)]
    pub(crate) fn stale_count(&self) -> usize {
        self.stale.len()
    }

    /// The nodes wanted that no line meets nor asks for (never a far one: `visibility::far`): at once
    /// if they aren't built. Those built stay a moment, and so do builds under way.
    /// A new node in the place of one that is drawn is built whatever the lines say:
    /// they haven't looked at it yet, and the old one waits for it. But not one wholly under
    /// the ground where no line got to that part of the old one: it isn't made unless one does.
    fn out_of_sight(&mut self, culling: &Culling, edits: &EditStore, eye: Vec3, now: f32) -> HashSet<NodeKey> {
        if crate::dev::config::config().all {
            return HashSet::default();
        }
        let sight = culling.sight();
        let TerrainLod { wanted, touched, resident, beyond, pending, bounds, gen, buried, parts, standing, .. } = self;
        touched.retain(|k, _| wanted.contains(k));
        buried.retain(|k, _| wanted.contains(k));
        let home = NodeKey::holding(eye.floor().as_ivec3(), 0);
        let old: Vec<NodeKey> = resident.iter().filter(|(k, r)| !wanted.contains(*k) && is_drawn(**k, r, parts, standing, culling)).map(|(k, _)| *k).collect();
        let mut unseen = |k: &&NodeKey| {
            // No line says anything of a far one: all are there.
            if is_far(**k) {
                return false;
            }
            let built = resident.contains_key(*k) && !beyond.contains(*k);
            if k.contains(home) || sight.wants(**k) || resident.get(*k).is_some_and(|r| !r.shown) && !beyond.contains(*k) {
                touched.insert(**k, now);
                return false;
            }
            if built {
                return now - *touched.entry(**k).or_insert(now) > BUILT_SECS;
            }
            // Known sky or bedrock costs nothing to know.
            let known = !resident.contains_key(*k) && bounds.known_empty(**k) && edits_for(**k, edits).is_empty();
            let needed = |o: &NodeKey| o.overlaps(**k) && !(o.level > k.level && *buried.entry(**k).or_insert_with(|| is_buried(**k, gen)) && !culling.gets_to(*o, **k));
            !known && !pending.contains_key(*k) && !old.iter().any(needed)
        };
        wanted.iter().filter(|k| unseen(k)).copied().collect()
    }

    /// Whether a node is built and not shown yet: an old one is still in its place.
    pub(crate) fn waits(&self, key: NodeKey) -> bool {
        self.resident.get(&key).is_some_and(|r| !r.shown)
    }

    /// The chunks lines go through: those wanted, and while one isn't known, the old one
    /// in its place that is.
    pub(crate) fn looked_through(&self, sight: &sight::Sight) -> Vec<NodeKey> {
        let old: Vec<NodeKey> = self.resident.keys().filter(|k| !self.wanted.contains(*k) && sight.knows(**k)).copied().collect();
        let mut out: Vec<NodeKey> = self.wanted.iter().filter(|w| sight.knows(**w) || !old.iter().any(|o| o.overlaps(**w))).copied().collect();
        out.extend(old.iter().filter(|o| self.wanted.iter().any(|w| w.overlaps(**o) && !sight.knows(*w))));
        out
    }

    /// Meshes there now: parts, triangles and bytes, of the ground, and of trees and grass.
    pub fn mesh_bytes(&self) -> [(usize, usize, usize); 2] {
        let parts = || self.parts.values().flatten().chain(self.standing.parts().map(|p| p.1));
        [false, true].map(|foliage| parts().filter(|p| (p.tree || p.grass) == foliage).fold((0, 0, 0), |s, p| (s.0 + 1, s.1 + p.triangles, s.2 + p.bytes)))
    }

    /// Nodes out of sight: not in memory.
    pub fn beyond_count(&self) -> usize {
        self.beyond.len()
    }

    /// Wanted nodes built, out of all wanted.
    pub fn start_progress(&self) -> (usize, usize) {
        (self.wanted.iter().filter(|k| self.resident.contains_key(*k)).count(), self.wanted.len())
    }
}

/// Whether anything of a node is drawn: its ground, or trees of it, with their ground or without.
fn is_drawn(key: NodeKey, node: &Resident, parts: &HashMap<NodeKey, Vec<Part>>, standing: &Standing, culling: &Culling) -> bool {
    let ground = node.entity.is_some() && !culling.hides(key);
    let mut trees = parts.get(&key).into_iter().flatten().chain(standing.of(key));
    node.shown && (ground || trees.any(|p| p.object.is_some_and(|id| culling.objects.draws(id))))
}

pub(super) fn despawn(commands: &mut Commands, meshes: &mut Assets<Mesh>, handles: &Query<&Mesh3d>, e: Entity) {
    if let Ok(Mesh3d(h)) = handles.get(e) {
        meshes.remove(h.id());
    }
    commands.entity(e).despawn();
}

/// The edit bricks a node's buffer reads: its samples span `CHUNK` steps.
pub(super) fn edits_for(key: NodeKey, edits: &EditStore) -> Overlay {
    let lo = key.sample_origin();
    edits.overlay(lo, lo + CHUNK as i32 * key.step())
}

fn build_buffer(key: NodeKey, gen: &WorldGen, source: &mut Source, cache: &BoundsCache) -> Option<VoxelBuffer> {
    match source.window.take() {
        Some(buffer) => Some(buffer),
        None => node_buffer(key, gen, &source.edits, cache),
    }
}

/// Meshes a chunk buffer with its slabs on the compute pool's threads, in
/// up to `bands` bands ([`flying_edges::mesh_parallel`]): the same mesh as
/// [`flying_edges::mesh_chunk`], sooner. The calling thread helps run the
/// bands while it waits. (For `isosurface_bench`: builds use [`chunk::mesh`],
/// faster on one thread.)
pub fn mesh_chunk_on_pool(buffer: &VoxelBuffer, masks: &Masks, options: &flying_edges::MeshOptions, bands: usize) -> Surface {
    let pool = ComputeTaskPool::get();
    flying_edges::mesh_parallel(buffer, masks, options, bands, |f, k| {
        pool.scope(|s| {
            for i in 0..k {
                s.spawn(async move { f(i) });
            }
        });
    })
}

/// Builds a node, on this thread alone: its contents (from the samples, or a far one's from disk:
/// [`far`]), then what is drawn of them. (`_faces`: once those to make patches for; `_bands`: how
/// many threads meshed it. Tests pass them.)
#[allow(clippy::too_many_arguments)]
fn build_mesh(key: NodeKey, gen: &WorldGen, mut source: Source, cache: &BoundsCache, _faces: u8, felled: &Felled, cards: Option<[Vec2; KINDS.len()]>, _bands: usize) -> Built {
    // Each phase is a span (Tracy, the profile layer): `docs/guides/perf-tooling.md`.
    span!("build node", level = key.level);
    if let Some(disk) = source.disk.take() {
        return match far::contents(key, gen, &source, disk, cache, felled) {
            Ok(far::Far { ground, trees, faces }) => assemble(key, cache, cards, Contents { ground: Some(ground), trees, tufts: Vec::new(), faces, learned: Learned::far_surface() }),
            Err(solid) => Built::uniform(solid),
        };
    }
    // No buffer: all one side of the surface, which the bounds now know.
    let Some(buffer) = ({
        span!("node: buffer");
        build_buffer(key, gen, &mut source, cache)
    }) else {
        return Built::uniform(cache.known_uniform(key).unwrap_or(false));
    };
    let make::Made { masks, sky, mut ground, trees, faces } = make::make(key, gen, &buffer, &source.sunward, cache, felled);
    if let Some(ground) = ground.as_mut().filter(|_| !source.torches.is_empty()) {
        let light = torch_light(&buffer, &source.torches, loss(key.level));
        ground.torch_by(|p| light_at(&light, &buffer, p));
    }
    // Grass and cave mushrooms at level 0 only; the shader fades them out
    // well before it ends.
    let tufts = {
        span!("node: grass");
        if key.level == 0 && ground.is_some() {
            let mut tufts = grass(gen, key, &buffer);
            tufts.extend(mushrooms(gen, key, &buffer));
            tufts
        } else {
            Vec::new()
        }
    };
    let learned = {
        span!("node: sight");
        // The fan never asks what a far chunk's surface is like.
        if is_far(key) && ground.is_some() { Learned::far_surface() } else { Learned::of(Ok(&masks)) }
    };
    let relight = relight::Kept::of(key, gen, cache, ground.as_ref(), masks, &sky, source.sunward.stamp());
    Built { relight, ..assemble(key, cache, cards, Contents { ground, trees, tufts, faces, learned }) }
}

/// What a node with samples holds, however it was come by.
struct Contents {
    ground: Option<Packed>,
    trees: Vec<Plant>,
    tufts: Vec<Tuft>,
    faces: Faces,
    learned: Learned,
}

/// The meshes, boxes and groups of a node's contents.
fn assemble(key: NodeKey, cache: &BoundsCache, cards: Option<[Vec2; KINDS.len()]>, contents: Contents) -> Built {
    let Contents { ground, trees, tufts, faces, learned } = contents;
    // Far out, cards once the atlas is baked.
    let cards = cards.filter(|_| key.level >= CARD_LEVEL);
    let (grass, groups) = {
        span!("node: foliage mesh");
        (foliage_mesh(key, &[], &tufts), tree_groups(key, &trees, cards.as_ref()))
    };
    // Its box, the trees' too.
    let mut bounds = ground.as_ref().map(|g| (key.to_world(g.bounds.0), key.to_world(g.bounds.1)));
    for aabb in grass.iter().map(|g| &g.1).chain(groups.iter().map(|g| &g.aabb)) {
        let (o, step) = (key.sample_origin().as_vec3(), key.step() as f32);
        let (lo, hi) = (o + Vec3::from(aabb.min()) * step, o + Vec3::from(aabb.max()) * step);
        bounds = Some(bounds.map_or((lo, hi), |(a, b)| (a.min(lo), b.max(hi))));
    }
    // (Not known of a node read from disk: a far one, which casts no shadow whatever this says.)
    let buried = bounds.zip(cache.lowest_ground(key)).is_some_and(|((_, hi), ground)| hi.y < ground - 4.0);
    span!("node: pack");
    let parts = (ground.into_iter())
        .map(|g| {
            let (triangles, (lo, hi)) = (g.triangle_count(), g.bounds);
            let mesh = terrain_mesh(g);
            BuiltPart { seam: None, bytes: bytes_of(&mesh), mesh, aabb: Aabb::from_min_max(lo, hi), triangles }
        })
        .collect();
    let trees = if key.level <= RELIT { trees } else { Vec::new() };
    Built { parts, bounds, learned: Some(learned), buried, grass, groups, faces, trees, relight: None }
}

/// The samples of the node one level coarser across `face` on that face,
/// for the transition patch ([`coarse_face_cached`]); `None` where the patch is
/// surely empty: that node is known all one side, as is this node's face,
/// and no edit says otherwise.
#[cfg_attr(not(test), allow(dead_code))]
fn coarser_samples(key: NodeKey, face: usize, gen: &WorldGen, edits: &Overlay, cache: &BoundsCache, buffer: &VoxelBuffer) -> Option<Sheet> {
    let coarse = coarser_across(key, face);
    if let Some(solid) = cache.known_uniform(coarse).filter(|_| !edits.lays(coarse.step())) {
        if Sheet::of_face(buffer, face).samples.iter().all(|s| s.is_solid() == solid) {
            return None;
        }
    }
    Some(coarse_face_cached(key, face, gen, edits, cache))
}

/// A node's transition patches (`mesh/transition.rs`) on `faces`, those
/// with triangles: each a mesh of its own, so it can be shown alone; not lit yet. Out of use since
/// chunks close themselves off ([`caps`]); its test still runs.
#[cfg_attr(not(test), allow(dead_code))]
fn patches(key: NodeKey, gen: &WorldGen, edits: &Overlay, cache: &BoundsCache, buffer: &VoxelBuffer, faces: u8) -> Vec<(usize, Packed)> {
    if key.level + 1 >= LEVELS {
        return Vec::new();
    }
    (0..6)
        .filter(|face| faces & 1 << face != 0)
        .filter_map(|face| {
            let coarse = coarser_samples(key, face, gen, edits, cache, buffer)?;
            Some((face, packed_patch(buffer, face, &coarse)?))
        })
        .collect()
}

/// Each frame: select around the camera, collect finished builds, start new
/// ones nearest first, and swap.
#[allow(clippy::too_many_arguments)]
pub fn stream_terrain(
    mut commands: Commands,
    mut lod: ResMut<TerrainLod>,
    mut culling: ResMut<Culling>,
    terrain: Res<Terrain>,
    edits: Res<EditStore>,
    camera: Query<&GlobalTransform, MainCamera>,
    mut meshes: ResMut<Assets<Mesh>>,
    handles: Query<&Mesh3d>,
    time: Res<Time>,
) {
    let Ok(camera) = camera.single() else { return };
    let eye = culling.eye_for(camera.translation());
    let lod = &mut *lod;
    let ms = |t: std::time::Instant| t.elapsed().as_secs_f32() * 1000.0;
    let t_select = std::time::Instant::now();
    // Crossfades done: old trees go, new ones lose their tag.
    let secs = time.elapsed_secs();
    let mut despawned = 0;
    lod.doomed.retain_mut(|(e, parts, frames)| {
        *frames = frames.saturating_sub(1);
        if *frames > 0 {
            return true;
        }
        despawned += 1;
        for &m in parts.iter() {
            meshes.remove(m);
        }
        commands.entity(*e).try_despawn();
        false
    });
    let mut fading = std::mem::take(&mut lod.fading);
    fading.retain(|&(e, until, goes)| {
        if until > secs {
            return true;
        }
        if goes {
            despawned += 1;
            despawn(&mut commands, &mut meshes, &handles, e);
        } else {
            commands.entity(e).try_insert(MeshTag::new(0));
        }
        false
    });
    lod.fading = fading;
    lod.stats.despawned += despawned;

    for key in std::mem::take(&mut lod.unlearned) {
        culling.unlearn(key);
    }
    let selection = select(eye, lod.window, crate::dev::config::config().view_distance, &lod.split);
    lod.split = selection.split;
    lod.wanted = selection.leaves.into_iter().collect();
    // Those out of sight: nothing built.
    let unbuilt = lod.out_of_sight(&culling, &edits, eye, secs);
    // One going away before it was built again: what is known of it is of its old samples.
    for key in unbuilt.iter().filter(|k| !lod.beyond.contains(*k) && (lod.stale.contains(*k) || lod.pending.contains_key(*k))) {
        culling.unlearn(*key);
    }
    let wanted = &lod.wanted;
    lod.pending.retain(|k, _| wanted.contains(k) && !unbuilt.contains(k));
    let gone: Vec<NodeKey> = unbuilt.iter().filter(|k| !lod.beyond.contains(*k)).copied().collect();
    for key in gone {
        lod.install(&mut commands, &mut meshes, &handles, &mut culling, key, Built::stand_in());
        lod.beyond.insert(key);
    }
    // Come into sight: before anything else, since nothing is drawn in
    // their place meanwhile.
    let risen: Vec<NodeKey> = lod.beyond.iter().filter(|k| !unbuilt.contains(*k)).copied().collect();
    lod.urgent.extend(risen.iter().filter(|k| lod.wanted.contains(*k)));
    lod.mark_rising(risen, &unbuilt);

    lod.stats.select_ms += ms(t_select);
    // Finished builds go in, up to a budget a frame: installing makes the
    // meshes' assets and entities, and a burst of them was a 5–14 ms frame.
    // The rest wait, still finished, for the next frame.
    let started = std::time::Instant::now();
    let done: Vec<NodeKey> = lod.pending.iter().filter(|(_, t)| t.is_finished()).map(|(k, _)| *k).collect();
    for key in done {
        if started.elapsed() > INSTALL_BUDGET {
            break;
        }
        let task = lod.pending.remove(&key).unwrap();
        let built = block_on(task);
        let again = lod.outdated.remove(&key);
        lod.install(&mut commands, &mut meshes, &handles, &mut culling, key, built);
        lod.came_from_behind(key);
        if again {
            lod.stale.insert(key);
        }
    }
    let pending = &lod.pending;
    lod.outdated.retain(|k| pending.contains_key(k));
    lod.tend_standing(&mut commands, &mut meshes, &handles, &mut culling, &edits, eye, secs, started + INSTALL_BUDGET);
    lod.stats.install_ms += ms(started);

    let t_queue = std::time::Instant::now();
    lod.queue_builds(&mut commands, &mut meshes, &handles, &mut culling, &terrain, &edits, eye, &unbuilt);
    lod.stats.queue_ms += ms(t_queue);
    let t_swap = std::time::Instant::now();
    if crate::dev::exp("sightlog") {
        let sight = culling.sight();
        let mut out: Vec<String> = lod.wanted.iter().filter(|k| sight.wants(**k) && (lod.beyond.contains(*k) || !lod.resident.contains_key(*k)))
            .map(|k| format!("L{} {}{}{}{}", k.level, k.index, if lod.pending.contains_key(k) { " pending" } else { "" }, if lod.stale.contains(k) { " stale" } else { "" }, if sight.draws(*k) { " DRAWS" } else { "" })).collect();
        out.sort();
        info!("frame: {} building, {} queued; lacking {}: {}", lod.pending.len(), lod.stats.queue, out.len(), out.join("; "));
        lod.stats.queue = 0;
    }
    let (retire, shown) = lod.swaps(&culling);
    lod.stats.retired += retire.len() as u32;
    for key in retire {
        lod.retire(&mut commands, &mut meshes, &handles, &mut culling, &time, key);
    }
    for (key, show) in shown {
        let r = lod.resident.get_mut(&key).unwrap();
        if r.shown != show {
            r.shown = show;
            lod.touch_caps(key);
            let r = lod.resident.get_mut(&key).unwrap();
            let standing = lod.standing.of(key);
            // No node's children: they are shown and hidden by themselves.
            let visibility = if show && lod.foliage { Visibility::Inherited } else { Visibility::Hidden };
            standing.iter().for_each(|p| { commands.entity(p.entity).insert(visibility); });
            if show {
                for part in lod.parts.get(&key).into_iter().flatten().chain(standing).filter(|p| p.tree) {
                    commands.entity(part.entity).insert(fade_tag(&time, false));
                    lod.fading.push((part.entity, secs + lod.tree_fade, false));
                }
            }
            if let Some(e) = r.entity {
                commands.entity(e).insert(if show { Visibility::Inherited } else { Visibility::Hidden });
            }
        }
    }
    lod.update_caps(&mut commands, &mut meshes, &handles, &culling);
    lod.stats.swap_ms += ms(t_swap);
}

/// How long a node just built stays though no line met it.
const BUILT_SECS: f32 = 1.5;

/// Main-thread time a frame for putting finished builds in place.
const INSTALL_BUDGET: std::time::Duration = std::time::Duration::from_millis(3);

/// The node of `key`'s level across its `face` (`-x, +x, -y, +y, -z, +z`).
fn across(key: NodeKey, face: usize) -> NodeKey {
    let mut index = key.index;
    index[face / 2] += if face % 2 == 0 { -1 } else { 1 };
    NodeKey { level: key.level, index }
}

/// The node one level coarser holding the node across `key`'s `face`.
/// Where it is a leaf, `key`'s face lies on its face (were it on no face,
/// it would hold `key` too, so it would be split).
fn coarser_across(key: NodeKey, face: usize) -> NodeKey {
    ancestor(across(key, face), key.level + 1)
}

/// The four nodes one level finer across `key`'s `face`, those touching it.
fn finer_across(key: NodeKey, face: usize) -> [NodeKey; 4] {
    let (axis, [u, v]) = (face / 2, plane_axes(face / 2));
    let mut base = across(key, face).index * 2;
    if face % 2 == 0 {
        base[axis] += 1;
    }
    [0, 1, 2, 3].map(|i| {
        let mut index = base;
        index[u] += i & 1;
        index[v] += i >> 1;
        NodeKey { level: key.level - 1, index }
    })
}

/// Whether the ray from `o` along `d` meets the box `lo..hi` within `reach`.
fn ray_meets_box(o: Vec3, d: Vec3, reach: f32, lo: Vec3, hi: Vec3) -> bool {
    let inv = d.recip();
    let (a, b) = ((lo - o) * inv, (hi - o) * inv);
    let (near, far) = (a.min(b).max_element().max(0.0), a.max(b).min_element().min(reach));
    near <= far
}

/// Where the ray from `o` along unit `d` enters the upright cylinder round
/// `axis` of radius `r` from height `y0` to `y1` (its side, or from
/// inside).
fn ray_cylinder(o: Vec3, d: Vec3, axis: Vec2, r: f32, y0: f32, y1: f32) -> Option<f32> {
    let (p, v) = (o.xz() - axis, d.xz());
    let a = v.length_squared();
    let inside = p.length_squared() <= r * r;
    let t = if inside {
        0.0
    } else {
        if a < 1e-9 {
            return None;
        }
        let b = p.dot(v);
        let disc = b * b - a * (p.length_squared() - r * r);
        if disc < 0.0 {
            return None;
        }
        let t = (-b - disc.sqrt()) / a;
        if t < 0.0 {
            return None;
        }
        t
    };
    let y = o.y + d.y * t;
    if (y0..=y1).contains(&y) {
        return Some(t);
    }
    // Through the top or bottom cap.
    for cap in [y0, y1] {
        if d.y.abs() > 1e-6 {
            let t = (cap - o.y) / d.y;
            if t >= 0.0 && (o + d * t).xz().distance_squared(axis) <= r * r {
                return Some(t);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// However many caves it has, a node's ground is one part, all of it.
    #[test]
    fn the_ground_is_one_part() {
        let gen = WorldGen::default();
        let key = NodeKey { level: 0, index: IVec3::new(-13, 0, -4) };
        let cache = BoundsCache::default();
        let buffer = node_buffer(key, &gen, &Overlay::default(), &cache).expect("a node with a surface");
        let built = build_mesh(key, &gen, Source { window: None, edits: Overlay::default(), sunward: Overlay::default(), torches: Vec::new(), disk: None }, &cache, ALL_FACES, &Felled::default(), None, 1);
        let ground: Vec<&BuiltPart> = built.parts.iter().filter(|p| p.seam.is_none()).collect();
        assert_eq!(ground.len(), 1);
        assert_eq!(ground[0].triangles, flying_edges::mesh_chunk(&buffer).triangle_count());
        let (lo, hi) = built.bounds.unwrap();
        assert!(lo.cmpge(key.min().as_vec3() - 1.0).all() && hi.cmpge(lo).all());
    }
    fn lod() -> TerrainLod {
        TerrainLod::new(WorldGen::default(), Window::at_origin(atlas_world::generator::WINDOW_CHUNKS), Handle::default())
    }

    /// An edit under a node that is being built has it built again, whether
    /// it was drawn before or not; what the edit doesn't touch is left.
    #[test]
    fn an_edit_outdates_the_builds_in_flight() {
        AsyncComputeTaskPool::get_or_init(Default::default);
        ComputeTaskPool::get_or_init(Default::default);
        let mut lod = lod();
        let over = NodeKey { level: 1, index: IVec3::new(5, 0, 5) };
        let away = NodeKey { level: 1, index: IVec3::new(-5, 0, 5) };
        let fine = NodeKey { level: 0, index: IVec3::new(10, 0, 10) };
        for key in [over, away, fine] {
            lod.pending.insert(key, AsyncComputeTaskPool::get().spawn(async { Built::uniform(false) }));
        }
        let at = over.min() + 20;
        lod.edited(at, at + 5);
        assert_eq!(lod.outdated, HashSet::from_iter([over]));
        // Level 0 comes by its remesh, though there is nothing to remesh yet.
        let terrain = Terrain::new(atlas_world::generator::WINDOW_CHUNKS);
        lod.remesh(&terrain, &EditStore::default(), [fine]);
        assert!(lod.outdated.contains(&fine) && lod.pending.contains_key(&fine) && !lod.remeshing());
    }

    /// A stand-in that stays one isn't queued, however stale.
    #[test]
    fn a_node_out_of_sight_takes_no_build() {
        let mut lod = lod();
        let (away, risen, missing) = (IVec3::X, IVec3::Y, IVec3::Z);
        let key = |index| NodeKey { level: 0, index };
        lod.wanted = [away, risen, missing].map(key).into_iter().collect();
        for k in [away, risen].map(key) {
            lod.resident.insert(k, Resident { entity: None, shown: true, faces: ALL_FACES });
            lod.beyond.insert(k);
            lod.stale.insert(k);
        }
        let mut todo = lod.to_build(&HashSet::from_iter([key(away)]));
        todo.sort_by_key(|k| k.index.z);
        assert_eq!(todo, [key(risen), key(missing)]);
    }

    /// A node split just after it was built hasn't been looked at: its parts under the ground
    /// are made too, or it would go with nothing in its place. Looked at in vain, they aren't.
    #[test]
    fn a_node_split_before_it_was_looked_at_is_not_let_go() {
        let mut lod = lod();
        let old = NodeKey { level: 2, index: IVec3::new(3, -1, 3) };
        assert!(old.children().iter().all(|k| is_buried(*k, &lod.gen)));
        lod.wanted = old.children().into_iter().collect();
        lod.resident.insert(old, Resident { entity: Some(Entity::PLACEHOLDER), shown: true, faces: ALL_FACES });
        let mut culling = Culling::default();
        let away = |lod: &mut TerrainLod, culling: &Culling| lod.out_of_sight(culling, &EditStore::default(), Vec3::new(0.0, 500.0, 0.0), 0.0).len();
        assert_eq!(away(&mut lod, &culling), 8, "no line got to it, long after it was built");
        culling.node_built(old, None, Some(Learned::of(Err(false))));
        assert_eq!(away(&mut lod, &culling), 0);
    }

    /// No line says what of a far node is seen, however long it was there: its parts under the
    /// ground are made too, or a ravine in it would be a hole when it splits.
    #[test]
    fn a_far_node_split_waits_for_its_parts_under_the_ground() {
        let mut lod = lod();
        let old = NodeKey { level: 4, index: IVec3::new(3, -1, 3) };
        assert!(old.children().iter().all(|k| is_buried(*k, &lod.gen)));
        lod.wanted = old.children().into_iter().collect();
        lod.resident.insert(old, Resident { entity: Some(Entity::PLACEHOLDER), shown: true, faces: ALL_FACES });
        let away = lod.out_of_sight(&Culling::default(), &EditStore::default(), Vec3::new(0.0, 500.0, 0.0), 0.0);
        assert!(away.is_empty(), "left out: {away:?}");
    }

    /// Runs `test` with an old node whose ground is hidden and a tree on it drawn.
    fn with_a_tree(old: NodeKey, test: impl Fn(&mut Commands, &mut Culling, Part) + Send + Sync + 'static) {
        use atlas_visibility::objects::Group;
        use bevy::ecs::system::RunSystemOnce;
        World::new().run_system_once(move |mut commands: Commands| {
            let mut culling = Culling::default();
            let entity = commands.spawn_empty().id();
            let id = culling.objects.add(&mut commands, Group { chunks: vec![old], top: 0.0 }, entity);
            culling.stage(&mut commands, old, old);
            assert!(culling.hides(old) && culling.objects.draws(id));
            test(&mut commands, &mut culling, Part { entity, triangles: 1, bytes: 1, tree: true, grass: false, object: Some(id), seam: None });
        }).unwrap();
    }

    /// Its trees would go before those in their place are there.
    #[test]
    fn an_old_node_with_only_its_trees_in_sight_waits_too() {
        let old = NodeKey { level: 1, index: IVec3::new(4, 0, 4) };
        with_a_tree(old, move |_, culling, tree| {
            let mut lod = lod();
            lod.wanted = old.children().into_iter().collect();
            for k in old.children() {
                lod.resident.insert(k, Resident { entity: None, shown: false, faces: ALL_FACES });
            }
            let risen = old.children()[3];
            lod.beyond.insert(risen);
            lod.stale.insert(risen);
            lod.resident.insert(old, Resident { entity: Some(Entity::PLACEHOLDER), shown: true, faces: ALL_FACES });
            assert_eq!(lod.swaps(culling).0, [old], "nothing of it is drawn");
            lod.parts.insert(old, vec![tree]);
            let (gone, shown) = lod.swaps(culling);
            assert!(gone.is_empty() && shown.iter().all(|s| !s.1), "{gone:?} {shown:?}");
            lod.stale.remove(&risen);
            assert_eq!(lod.swaps(culling).0, [old], "nothing is being built in its place");
        });
    }

    /// The old one goes only when all in its place are there, though nothing but trees is left of
    /// it: they aren't built after what nobody sees.
    #[test]
    fn what_replaces_a_node_with_only_its_trees_left_is_not_built_last() {
        let old = NodeKey { level: 1, index: IVec3::new(9, 0, 9) };
        with_a_tree(old, move |commands, culling, tree| {
            let mut lod = lod();
            let unseen = NodeKey { level: 0, index: IVec3::ZERO };
            lod.wanted = old.children().into_iter().chain([unseen]).collect();
            lod.resident.insert(old, Resident { entity: None, shown: true, faces: ALL_FACES });
            lod.beyond.insert(old);
            let todo: Vec<NodeKey> = [unseen].into_iter().chain(old.children()).collect();
            assert_eq!(lod.in_order(todo.clone(), culling, Vec3::ZERO)[0], unseen, "the nearest");
            lod.standing.keep(commands, old, vec![tree], false, 0.0);
            assert_eq!(lod.in_order(todo, culling, Vec3::ZERO)[8], unseen);
        });
    }

    /// Known rock goes in however many builds are under way.
    #[test]
    fn known_rock_waits_for_no_build() {
        use bevy::ecs::system::RunSystemOnce;
        AsyncComputeTaskPool::get_or_init(Default::default);
        ComputeTaskPool::get_or_init(Default::default);
        let mut lod = lod();
        let rock = NodeKey { level: 0, index: IVec3::new(20, -20, 20) };
        let ground = NodeKey { level: 0, index: IVec3::new(20, 0, 20) };
        assert!(lod.bounds.known_empty(rock) && !lod.bounds.known_empty(ground));
        lod.wanted = [rock, ground].into_iter().collect();
        for x in 0..IN_FLIGHT as i32 {
            lod.pending.insert(NodeKey { level: 1, index: IVec3::new(x, 0, 0) }, AsyncComputeTaskPool::get().spawn(std::future::pending()));
        }
        let mut world = World::new();
        world.init_resource::<Assets<Mesh>>();
        world.insert_resource(lod);
        world.init_resource::<Culling>();
        world.run_system_once(|mut commands: Commands, mut lod: ResMut<TerrainLod>, mut meshes: ResMut<Assets<Mesh>>, handles: Query<&Mesh3d>, mut culling: ResMut<Culling>| {
            let terrain = Terrain::new(atlas_world::generator::WINDOW_CHUNKS);
            lod.queue_builds(&mut commands, &mut meshes, &handles, &mut culling, &terrain, &EditStore::default(), Vec3::ZERO, &HashSet::default());
        }).unwrap();
        let lod = world.resource::<TerrainLod>();
        assert!(lod.is_resident(rock) && !lod.is_resident(ground) && lod.building() == IN_FLIGHT);
    }

    #[test]
    fn finer_and_coarser_nodes_across_a_face_are_each_others() {
        for key in [NodeKey { level: 2, index: IVec3::new(-3, 0, 5) }, NodeKey { level: 1, index: IVec3::new(4, -1, -7) }] {
            for face in 0..6 {
                let opposite = face ^ 1;
                for n in finer_across(key, face) {
                    // The fine node touches the face, and its coarser node across
                    // the opposite face is `key`.
                    assert_eq!(coarser_across(n, opposite), key, "{key:?} face {face}: {n:?}");
                    assert_eq!(ancestor(across(n, opposite), key.level), key);
                }
                let mut distinct = finer_across(key, face).to_vec();
                distinct.dedup();
                assert_eq!(distinct.len(), 4);
            }
        }
    }

    #[test]
    fn patches_are_built_by_face() {
        let gen = WorldGen::default();
        let key = NodeKey { level: 0, index: IVec3::new(-13, 0, -4) };
        let (edits, cache) = (Overlay::default(), BoundsCache::default());
        let buffer = node_buffer(key, &gen, &edits, &cache).expect("a node with a surface");
        let all = patches(key, &gen, &edits, &cache, &buffer, ALL_FACES);
        assert!(!all.is_empty(), "the coarser samples cut the faces somewhere");
        for (face, patch) in &all {
            // On its face's plane, and the same built alone.
            let plane = if face % 2 == 0 { atlas_voxel::APRON } else { CHUNK - atlas_voxel::APRON } as f32;
            assert!(!patch.is_empty() && patch.positions.iter().all(|p| p[face / 2] == plane), "face {face}");
            let alone = patches(key, &gen, &edits, &cache, &buffer, 1 << face);
            assert!(alone.len() == 1 && alone[0].0 == *face && alone[0].1 == *patch, "face {face}");
        }
        // None at the top level: nothing is coarser.
        let top = NodeKey { level: LEVELS - 1, index: IVec3::ZERO };
        assert!(patches(top, &gen, &edits, &cache, &buffer, ALL_FACES).is_empty());
    }
}
