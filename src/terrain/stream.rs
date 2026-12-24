//! Streams terrain LOD nodes around the camera (`world/lod.rs` picks them):
//! builds wanted nodes on the async pool, nearest first, and swaps them in
//! without holes. The window's own chunks are built at startup and remeshed
//! on edits ([`TerrainLod::remesh`]: on the compute pool, from copies, put
//! in place a frame or two later, so the frame never waits for a mesh);
//! everything else comes and goes as the camera moves.

use std::sync::Arc;

use crate::dev::span;
use crate::render::MainCamera;
use std::collections::VecDeque;

use bevy::{
    pbr::NotShadowCaster,
    platform::collections::{HashMap, HashSet},
    prelude::*,
    render::{mesh::MeshTag, primitives::Aabb},
    tasks::{block_on, AsyncComputeTaskPool, ComputeTaskPool, Task},
};

use atlas_voxel::VoxelBuffer;
use atlas_mesh::{flying_edges, transition::{add_patch, plane_axes, Sheet, ALL_FACES}, Masks, Surface};
use atlas_world::{generator::WorldGen, edits::{EditStore, Overlay}, foliage::{grass, mushrooms, place, Felled, Tree as Plant}, light::{light_at, sky_light}, lod::{ancestor, coarse_face, node_buffer, select, swap, BoundsCache, NodeKey, Window, LEVELS}, terrain::{Terrain, CHUNK}};
use atlas_visibility::{
    far::FAR_LEVEL,
    solids::{Chunk as Solid, Fill},
};
use crate::visibility::{sight::{self, Learned}, Culling};
use crate::render::{
        terrain::material::{terrain_mesh, TerrainMaterial},
        foliage::trees::{foliage_mesh, tree_fade, widening, TreeMaterial},
        foliage::impostors::{cards_mesh, CardMaterial, CARD_LEVEL, KINDS},
    };

/// Nodes being built at once.
const IN_FLIGHT: usize = 16;

/// The same while the fan of lines says what to build: few, so that what comes into sight
/// doesn't wait behind what may.
const FEW_IN_FLIGHT: usize = 6;

fn in_flight() -> usize {
    if sight::way().is_some() { FEW_IN_FLIGHT } else { IN_FLIGHT }
}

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
    MeshTag(start | if out { 1 << 31 } else { 0 })
}

/// What is drawn for a node: built nodes have a mesh entity unless empty.
#[derive(Clone, Copy, Debug)]
pub struct Resident {
    pub entity: Option<Entity>,
    /// Whether the entity is visible (see [`swap`]).
    pub shown: bool,
    /// The faces it has transition patches for ([`Built::faces`]).
    faces: u8,
}

/// Where a node's mesh, built in buffer-local cells, goes.
pub fn node_transform(key: NodeKey) -> Transform {
    Transform::from_translation(key.sample_origin().as_vec3()).with_scale(Vec3::splat(key.step() as f32))
}

/// The node a terrain entity draws: a parent (shown or hidden by the swap)
/// whose children are its mesh's parts: the ground, one mesh for the whole
/// node; what closes its seams, a part per face; its trees.
#[derive(Component, Clone, Copy, Debug)]
pub struct Chunk(pub NodeKey);

/// A drawn part of a node's mesh (a child of its entity).
pub(crate) struct Part {
    pub(crate) entity: Entity,
    pub(crate) triangles: usize,
    /// What its mesh takes: 24 a vertex, and its indices.
    pub(crate) bytes: usize,
    /// Its trees and grass (`render/foliage/trees.rs`), not ground.
    pub(crate) tree: bool,
    /// The face whose seam it closes, if it is a transition patch
    /// (`mesh/transition.rs`): shown only while the node across that face is
    /// a level coarser ([`TerrainLod::update_seams`]); its visibility is its
    /// alone (the culling sets it only on parts with a space).
    seam: Option<usize>,
    /// Whether this seam part is shown now.
    seam_shown: bool,
}

/// A built part of a node's mesh: the ground, or one face's seam.
struct BuiltPart {
    /// The face whose seam it closes; `None`: the ground.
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
    mesh.count_vertices() * each + mesh.indices().map_or(0, |i| i.len() * if matches!(i, bevy::render::mesh::Indices::U16(_)) { 2 } else { 4 })
}

/// A built node: its mesh parts, culling data and trees.
pub struct Built {
    /// The ground first, then the seams.
    parts: Vec<BuiltPart>,
    /// What the culling keeps of it.
    solid: Solid,
    /// What the fan of lines keeps of it ([`crate::visibility::sight`]), if that runs;
    /// `None` too for a stand-in, which says nothing of its chunk.
    learned: Option<Learned>,
    /// All of it under the ground: it casts no shadow (the ground above it
    /// already keeps the sun off anything it could shade).
    buried: bool,
    /// Its trees as one mesh (`render/foliage/trees.rs`): mesh, box, triangles.
    trees_mesh: Option<(Mesh, Aabb, usize)>,
    /// The trees are cards ([`CardMaterial`]), not meshes.
    cards: bool,
    /// The faces it has transition patches for: every one, but for an edit's
    /// remesh in the window ([`TerrainLod::remesh`]).
    faces: u8,
    /// The trees themselves, kept for level 0 (felling).
    trees: Vec<Plant>,
}

impl Built {
    /// No surface: all rock, or all air.
    fn uniform(solid: bool) -> Built {
        Built { learned: sight::way().map(|_| Learned::of(Err(solid))), ..Built::stand_in(solid) }
    }

    /// Nothing built: taken as all rock, or all air.
    fn stand_in(solid: bool) -> Built {
        Built { learned: None, parts: Vec::new(), solid: Solid::uniform(solid), buried: false, trees_mesh: None, cards: false, faces: ALL_FACES, trees: Vec::new() }
    }
}

/// What a node's build needs from the main thread.
struct Source {
    /// The window's own chunk: its buffer, copied out (`None`: anywhere
    /// else, from the generator).
    window: Option<VoxelBuffer>,
    /// The edits in reach: laid over the generated buffer, and over the
    /// coarser samples the transition patches meet.
    edits: Overlay,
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
    /// Trees felled: gone for good (saved). Change it through
    /// [`Self::fell`].
    pub felled: Felled,
    /// Level-0 nodes' trees, for felling.
    trees: HashMap<NodeKey, Vec<Plant>>,
    split: HashSet<NodeKey>,
    wanted: HashSet<NodeKey>,
    resident: HashMap<NodeKey, Resident>,
    pending: HashMap<NodeKey, Task<Built>>,
    bounds: BoundsCache,
    /// Built from data that changed since (edits far out, a window move, a
    /// load): rebuilt, then replaced in place.
    stale: HashSet<NodeKey>,
    /// Builds in flight whose samples were edited after they were copied:
    /// put in place when done, then built again.
    outdated: HashSet<NodeKey>,
    /// Rebuilt before anything else: edited chunks the window left (remeshed
    /// without patches on their inner faces, they crack once a neighbour turns
    /// coarse), and far nodes come over the horizon (a gap until built).
    urgent: HashSet<NodeKey>,
    /// Edit remeshes in flight, oldest first.
    remeshes: VecDeque<EditBatch>,
    /// Per built node, its mesh's parts.
    parts: HashMap<NodeKey, Vec<Part>>,
    /// Buried nodes built only once seen into (`docs/design/cave-lod.md`); off
    /// (`ATLAS_ALL_CAVES`), every node is built.
    pub caves_on_demand: bool,
    /// Resident nodes that are solid stand-ins for buried nodes nothing
    /// has looked into ([`TerrainLod::is_cold`]): nothing built.
    stand_ins: HashSet<NodeKey>,
    /// Resident far nodes behind the horizon ([`Culling::wants`]): nothing
    /// built, nothing kept.
    beyond: HashSet<NodeKey>,
    /// Nodes whose samples changed while a stand-in was there: what the fan knew of them
    /// is wrong.
    unlearned: Vec<NodeKey>,
    /// Per far node wanted, when the horizon walk last touched it.
    touched: HashMap<NodeKey, f32>,
    /// Nodes whose seam parts may have to show or hide: a node across a
    /// face came, went, showed, hid or changed.
    seams_dirty: HashSet<NodeKey>,
    /// Nodes with seam parts to hide, and the frames until they are looked
    /// at again ([`OVERLAP_FRAMES`]: the neighbour that makes them needless
    /// may have been shown only this frame).
    seam_hides: Vec<(NodeKey, u32)>,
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
            caves_on_demand: !crate::dev::config::config().all_caves && sight::way().is_none(),
            unlearned: Vec::new(),
            stand_ins: HashSet::default(),
            beyond: HashSet::default(),
            touched: HashMap::default(),
            seams_dirty: HashSet::default(),
            seam_hides: Vec::new(),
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

    /// The resident stand-ins.
    pub(crate) fn stand_ins(&self) -> impl Iterator<Item = NodeKey> + '_ {
        self.stand_ins.iter().copied()
    }

    /// Every built node's parts.
    #[cfg(test)]
    pub(crate) fn parts(&self) -> &HashMap<NodeKey, Vec<Part>> {
        &self.parts
    }

    /// The parts of every shown node with a mesh.
    pub(crate) fn shown_parts(&self) -> impl Iterator<Item = (NodeKey, &[Part])> + '_ {
        self.drawn_keys().map(|k| (k, self.parts.get(&k).map_or(&[][..], |p| &p[..])))
    }

    /// Nodes drawn (with a mesh), and being built.
    pub fn counts(&self) -> (usize, usize) {
        (self.drawn_keys().count(), self.pending.len())
    }

    /// Every drawn part of a shown node: its level, entity, triangles and
    /// whether it is trees (for the debug page's counts).
    pub fn drawn_parts(&self) -> impl Iterator<Item = (u8, Entity, usize, bool)> + '_ {
        self.shown_parts().flat_map(|(key, parts)| parts.iter().map(move |p| (key.level, p.entity, p.triangles, p.tree)))
    }

    /// The shown nodes with a mesh.
    pub fn drawn_keys(&self) -> impl Iterator<Item = NodeKey> + '_ {
        self.resident.iter().filter(|(_, r)| r.entity.is_some() && r.shown).map(|(&k, _)| k)
    }

    /// Nodes with trees drawn, and their triangles.
    pub fn tree_counts(&self) -> (usize, usize) {
        let trees = self.parts.values().flatten().filter(|p| p.tree);
        trees.fold((0, 0), |(n, t), p| (n + 1, t + p.triangles))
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
        Source { window, edits: edits_for(key, edits) }
    }

    /// Moves the window. The chunks it owned and now owns have the same
    /// samples either way (the window is the generator plus the edits), so
    /// they stay drawn as built, and builds in flight stay good: a node has
    /// patches for all its faces, shown as needed, and its grass wherever it
    /// is. Only chunks edited in the old window lack some patches
    /// ([`Self::remesh`]): those now needed are rebuilt in the background.
    pub fn set_window(&mut self, window: Window) {
        self.window = window;
        self.stats.window_moved = true;
        let lacking: Vec<NodeKey> = self.resident.iter().filter(|(k, r)| lacks_patches(window, **k, r.faces)).map(|(k, _)| *k).collect();
        self.urgent.extend(lacking.iter().filter(|k| !window.owns(**k)));
        self.stale.extend(lacking);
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
        self.stale.extend(self.resident.keys().filter(reads).copied());
        self.outdated.extend(self.pending.keys().filter(reads).copied());
        self.unlearned.extend(self.beyond.iter().filter(reads).copied());
    }

    /// The node's patches, and those of the finer nodes across its faces,
    /// may have to change.
    fn touch_seams(&mut self, key: NodeKey) {
        self.seams_dirty.insert(key);
        if key.level > 0 {
            self.seams_dirty.extend((0..6).flat_map(|face| finer_across(key, face)));
        }
    }

    /// The faces of a node across which the drawn node is a level coarser:
    /// this node's transition patch there closes the seam. Between nodes of
    /// one level nothing is needed: they end on the same samples. While
    /// nodes load, two drawn side by side can be further apart for a moment;
    /// that seam stays open.
    fn patched(&self, key: NodeKey) -> u8 {
        if key.level + 1 >= LEVELS {
            return 0;
        }
        (0..6).fold(0, |mask, face| mask | (self.is_shown(coarser_across(key, face)) as u8) << face)
    }

    /// Shows the seam parts now needed, and hides the needless ones
    /// [`OVERLAP_FRAMES`] later if they still are.
    fn update_seams(&mut self, commands: &mut Commands) {
        let mut due = Vec::new();
        self.seam_hides.retain_mut(|(key, frames)| {
            *frames -= 1;
            if *frames == 0 {
                due.push(*key);
            }
            *frames > 0
        });
        let dirty: Vec<NodeKey> = self.seams_dirty.drain().collect();
        for (key, hide) in dirty.into_iter().map(|k| (k, false)).chain(due.into_iter().map(|k| (k, true))) {
            if !self.parts.contains_key(&key) {
                continue;
            }
            let patched = self.patched(key);
            let parts = self.parts.get_mut(&key).unwrap();
            let mut later = false;
            for part in parts.iter_mut() {
                let Some(face) = part.seam else { continue };
                let need = patched & 1 << face != 0;
                if need && !part.seam_shown {
                    part.seam_shown = true;
                    commands.entity(part.entity).try_insert(Visibility::Inherited);
                } else if !need && part.seam_shown {
                    if hide {
                        part.seam_shown = false;
                        commands.entity(part.entity).try_insert(Visibility::Hidden);
                    } else {
                        later = true;
                    }
                }
            }
            if later && !self.seam_hides.iter().any(|(k, _)| *k == key) {
                self.seam_hides.push((key, OVERLAP_FRAMES));
            }
        }
    }

    /// Marks every resident node for a rebuild, and drops the builds in
    /// flight: the edits changed everywhere (a save was loaded).
    pub fn rebuild_all(&mut self) {
        self.pending.clear();
        self.remeshes.clear();
        self.stale.extend(self.resident.keys().copied());
        self.unlearned.extend(self.beyond.iter().copied());
    }

    /// The nearest standing tree the ray from `origin` along `dir` (unit)
    /// meets within `reach`: its node, the tree, and the distance. Trunks
    /// and canopies are upright cylinders.
    pub fn tree_hit(&self, origin: Vec3, dir: Vec3, reach: f32) -> Option<(NodeKey, Plant, f32)> {
        let mut best: Option<(NodeKey, Plant, f32)> = None;
        for (&key, trees) in &self.trees {
            let (lo, hi) = (key.min().as_vec3() - 20.0, key.max().as_vec3() + 20.0);
            if !ray_meets_box(origin, dir, reach, lo, hi) {
                continue;
            }
            for tree in trees {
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

    /// Starts remeshing level-0 nodes after an edit: their sources are
    /// copied here (the window's chunk buffers, the edits in reach), the
    /// meshes built on the compute pool, all at once, and put in place by
    /// [`Self::finish_remeshes`] when every one is done. The old meshes
    /// stay drawn until then. Patches only on the window's border faces: the
    /// others would keep the edit waiting for nothing.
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
            let (gen, cache, faces, felled) = (self.gen.clone(), self.bounds.clone(), self.window.seam_faces(key), self.felled.clone());
            let cards = self.card_extents;
            // An edit waits on these: each chunk's slabs meshed on every
            // compute thread.
            let bands = pool.thread_num();
            tasks.push((key, pool.spawn(async move {
                span!("edit remesh");
                build_mesh(key, &gen, source, &cache, faces, &felled, cards, bands)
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
        let Built { parts, solid, learned, buried, trees_mesh, cards, faces, trees } = built;
        self.stats.installed += 1;
        self.stats.installed_triangles += parts.iter().map(|p| p.triangles as u32).sum::<u32>();
        self.stand_ins.remove(&key);
        self.beyond.remove(&key);
        if trees.is_empty() {
            self.trees.remove(&key);
        } else {
            self.trees.insert(key, trees);
        }
        self.stale.remove(&key);
        self.urgent.remove(&key);
        self.touch_seams(key);
        // An edit's remesh, and the window moved meanwhile.
        if lacks_patches(self.window, key, faces) {
            self.stale.insert(key);
        }
        let shown = self.resident.get(&key).is_some_and(|r| r.shown);
        let old = self.resident.get(&key).and_then(|r| r.entity);
        // The old parts go (a few frames later, so the new ones are drawn
        // by then); the new ones are spawned fresh (so each gets its mesh's
        // bounds) and drawn until the next culling pass says otherwise.
        let old_parts = self.parts.remove(&key).unwrap_or_default();
        culling.node_built(key, solid, learned);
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
                let patched = self.patched(key);
                let mut parts: Vec<Part> = parts
                    .into_iter()
                    .map(|BuiltPart { seam, mesh, aabb, triangles, bytes }| {
                        let seam_shown = seam.is_some_and(|face| patched & 1 << face != 0);
                        let visibility = if seam.is_none() || seam_shown { Visibility::Inherited } else { Visibility::Hidden };
                        let mut child = commands.spawn((Mesh3d(meshes.add(mesh)), aabb, MeshMaterial3d(self.material.clone()), Transform::IDENTITY, visibility, ChildOf(e)));
                        if no_shadow {
                            child.insert(NotShadowCaster);
                        }
                        Part { entity: child.id(), triangles, bytes, tree: false, seam, seam_shown }
                    })
                    .collect();
                // The trees: drawn whenever the node is (on its surface).
                if let Some((mesh, aabb, triangles)) = trees_mesh.filter(|_| !crate::dev::exp("notrees")) {
                    let bytes = bytes_of(&mesh);
                    let mut child = commands.spawn((Mesh3d(meshes.add(mesh)), aabb, Transform::IDENTITY, if self.foliage { Visibility::Inherited } else { Visibility::Hidden }, ChildOf(e)));
                    if cards {
                        child.insert(MeshMaterial3d(self.card_material.clone()));
                    } else {
                        child.insert(MeshMaterial3d(self.tree_material.clone()));
                    }
                    if key.level >= TREE_SHADOW_LEVELS {
                        child.insert(NotShadowCaster);
                    }
                    parts.push(Part { entity: child.id(), triangles, bytes, tree: true, seam: None, seam_shown: false });
                }
                self.parts.insert(key, parts);
                Some(e)
            }
        };
        self.resident.insert(key, Resident { entity, shown, faces });
    }

    /// Starts building the whole selection around `camera` at once (not
    /// [`IN_FLIGHT`] at a time): the start-up build. [`stream_terrain`]
    /// installs the nodes as they land, so each mesh goes to the GPU and
    /// leaves main memory as soon as it is built; [`Self::start_progress`]
    /// says when all are in. Far nodes behind the horizon are left out.
    pub fn start_all(&mut self, terrain: &Terrain, edits: &EditStore, culling: &Culling, camera: Vec3) {
        let selection = select(camera, self.window, &self.split);
        // The surface's row first, bottom-up, so the sky over a column and
        // the rock under it (the row below) find its bounds cached and are
        // known uniform without generating it again.
        let mut keys: Vec<NodeKey> = selection.leaves.iter().filter(|k| culling.wants(**k)).copied().collect();
        keys.sort_by_key(|k| (k.index.y < 0, k.index.y));
        // The fan of lines asks for what it gets to; nothing is built unasked.
        for key in keys.into_iter().filter(|_| sight::way().is_none()) {
            self.start_build(key, terrain, edits);
        }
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

    /// Whether a node is built, shown, and not known to be out of sight.
    fn in_sight(&self, key: NodeKey, culling: &Culling) -> bool {
        self.is_shown(key) && self.parts.contains_key(&key) && !culling.hides(key)
    }

    /// Whether a wanted node can go unbuilt, a solid stand-in: level 0,
    /// outside the window and the ring round it, under all but deep caves,
    /// unedited, and not warmed: never looked into. One built already (the
    /// ring moved on) stays while it is in sight.
    fn is_cold(&self, key: NodeKey, edits: &EditStore, culling: &Culling) -> bool {
        let lo = key.sample_origin();
        self.caves_on_demand
            && key.level == 0
            && !near(self.window, key)
            && !culling.is_warm(key)
            && self.bounds.buried(key)
            && !edits.any_in(lo, lo + CHUNK as i32)
            && !self.in_sight(key, culling)
    }

    /// Puts a solid stand-in in place of a cold node.
    fn install_stand_in(&mut self, commands: &mut Commands, meshes: &mut Assets<Mesh>, handles: &Query<&Mesh3d>, culling: &mut Culling, key: NodeKey) {
        self.install(commands, meshes, handles, culling, key, Built::stand_in(true));
        self.stand_ins.insert(key);
    }

    /// The wanted nodes to build: missing or stale, and not being built. One
    /// that goes `unbuilt` (a cold cave, a far node behind the horizon) has
    /// nothing to build, whatever marked it stale: queued, it took a build's
    /// place, and was dropped and queued again every frame.
    fn to_build(&self, unbuilt: &HashSet<NodeKey>) -> Vec<NodeKey> {
        self.wanted.iter().filter(|k| (!self.resident.contains_key(*k) || self.stale.contains(*k)) && !self.pending.contains_key(*k) && !unbuilt.contains(*k)).copied().collect()
    }

    /// Fills the build queue ([`IN_FLIGHT`]), nearest first.
    #[allow(clippy::too_many_arguments)]
    fn queue_builds(&mut self, commands: &mut Commands, meshes: &mut Assets<Mesh>, handles: &Query<&Mesh3d>, culling: &mut Culling, terrain: &Terrain, edits: &EditStore, eye: Vec3, unbuilt: &HashSet<NodeKey>) {
        if self.pending.len() >= in_flight() {
            return;
        }
        let todo = self.to_build(unbuilt);
        self.stats.queue = todo.len() as u32;
        // Known sky or bedrock needs no build.
        let (empty, mut todo): (Vec<NodeKey>, Vec<NodeKey>) =
            todo.into_iter().partition(|k| !self.window.owns(*k) && self.bounds.known_empty(*k) && edits_for(*k, edits).is_empty());
        for key in empty {
            let solid = self.bounds.known_uniform(key).unwrap_or(false);
            self.install(commands, meshes, handles, culling, key, Built::uniform(solid));
        }
        // Nearest first; the rock row below the surface last, by when its
        // footprints' bounds are cached (it is mostly known solid).
        todo.sort_by(|a, b| {
            let urgent = |k: &NodeKey| !self.urgent.contains(k);
            let rank = |k: &NodeKey| culling.sight().map_or(0, |s| s.rank(*k));
            rank(a).cmp(&rank(b)).then(urgent(a).cmp(&urgent(b)))
                .then((a.index.y < 0).cmp(&(b.index.y < 0))).then(a.distance(eye).total_cmp(&b.distance(eye))).then(a.index.y.cmp(&b.index.y))
        });
        for key in todo.into_iter().take(in_flight() - self.pending.len()) {
            self.start_build(key, terrain, edits);
        }
    }

    /// Takes a node away. A shown one stays drawn a few frames (with its
    /// parts, which go with it): what is shown in its place this frame is
    /// drawn only from the next. Its trees fade out on their own.
    fn retire(&mut self, commands: &mut Commands, meshes: &mut Assets<Mesh>, handles: &Query<&Mesh3d>, culling: &mut Culling, time: &Time, key: NodeKey) {
        self.touch_seams(key);
        let was_shown = self.is_shown(key);
        let mut doomed_meshes = Vec::new();
        let parts = self.parts.remove(&key).unwrap_or_default();
        culling.node_gone(key);
        for part in parts {
            if part.tree && was_shown {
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
        self.stand_ins.remove(&key);
        self.beyond.remove(&key);
    }

    #[cfg(test)]
    pub(crate) fn is_beyond(&self, key: NodeKey) -> bool {
        self.beyond.contains(&key)
    }

    /// Nodes waiting for a rebuild.
    #[cfg(test)]
    pub(crate) fn stale_count(&self) -> usize {
        self.stale.len()
    }

    /// The far nodes wanted that are behind the horizon: at once if they
    /// aren't built, after [`KEEP_SECS`] if they are, so a hill walked over and
    /// back doesn't build its valley again.
    fn beyond_horizon(&mut self, culling: &Culling, edits: &EditStore, eye: Vec3, now: f32) -> HashSet<NodeKey> {
        if let Some(sight) = culling.sight() {
            return self.out_of_sight(culling, sight, edits, eye, now);
        }
        let TerrainLod { wanted, touched, resident, beyond, .. } = self;
        touched.retain(|k, _| wanted.contains(k));
        let far = wanted.iter().filter(|k| k.level >= FAR_LEVEL);
        far.filter(|k| {
            if culling.wants(**k) {
                touched.insert(**k, now);
                return false;
            }
            let built = resident.contains_key(*k) && !beyond.contains(*k);
            !built || touched.get(*k).is_none_or(|t| now - t > KEEP_SECS)
        })
        .copied()
        .collect()
    }

    /// The nodes wanted that no line of the fan meets nor asks for, of every level: at once
    /// if they aren't built. Those built stay a moment, and so do builds under way.
    /// A new node in the place of one that is drawn is built whatever the lines say:
    /// they haven't looked at it yet, and the old one waits for it.
    fn out_of_sight(&mut self, culling: &Culling, sight: &sight::Sight, edits: &EditStore, eye: Vec3, now: f32) -> HashSet<NodeKey> {
        let TerrainLod { wanted, touched, resident, beyond, pending, bounds, .. } = self;
        touched.retain(|k, _| wanted.contains(k));
        let home = NodeKey::holding(eye.floor().as_ivec3(), 0);
        let old: Vec<NodeKey> = resident.iter().filter(|(k, r)| !wanted.contains(*k) && r.entity.is_some() && r.shown && !culling.hides(**k)).map(|(k, _)| *k).collect();
        // Built, and lines wait for samples that are gone: only a build brings them back.
        let lacking = |k: &&NodeKey| resident.contains_key(*k) && !beyond.contains(*k) && !pending.contains_key(*k) && culling.lacks_samples(**k);
        self.stale.extend(wanted.iter().filter(lacking).copied());
        let mut unseen = |k: &&NodeKey| {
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
            !known && !pending.contains_key(*k) && !old.iter().any(|o| o.overlaps(**k))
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

    /// Meshes there now: parts, triangles and bytes, of the ground and of the trees.
    pub fn mesh_bytes(&self) -> [(usize, usize, usize); 2] {
        [false, true].map(|tree| self.parts.values().flatten().filter(|p| p.tree == tree).fold((0, 0, 0), |s, p| (s.0 + 1, s.1 + p.triangles, s.2 + p.bytes)))
    }

    /// Far nodes behind the horizon: not in memory.
    pub fn beyond_count(&self) -> usize {
        self.beyond.len()
    }

    /// Stand-ins resident.
    pub fn stand_in_count(&self) -> usize {
        self.stand_ins.len()
    }

    /// Wanted nodes built, out of all wanted.
    pub fn start_progress(&self) -> (usize, usize) {
        (self.wanted.iter().filter(|k| self.resident.contains_key(*k)).count(), self.wanted.len())
    }
}

fn despawn(commands: &mut Commands, meshes: &mut Assets<Mesh>, handles: &Query<&Mesh3d>, e: Entity) {
    if let Ok(Mesh3d(h)) = handles.get(e) {
        meshes.remove(h.id());
    }
    commands.entity(e).despawn();
}

/// The edit bricks a node's buffer reads: its samples span `CHUNK` steps.
fn edits_for(key: NodeKey, edits: &EditStore) -> Overlay {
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
/// bands while it waits.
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

/// Builds a node: buffer, mesh in `bands` slabs at once (1: on this thread
/// alone; streaming keeps every core busy with whole nodes and leaves the
/// compute pool to the frame's systems), seams (transition patches on
/// `faces`), culling data, foliage.
#[allow(clippy::too_many_arguments)]
fn build_mesh(key: NodeKey, gen: &WorldGen, mut source: Source, cache: &BoundsCache, faces: u8, felled: &Felled, cards: Option<[Vec2; KINDS.len()]>, bands: usize) -> Built {
    // Each phase is a span (Tracy, the profile layer): `docs/guides/perf-tooling.md`.
    span!("build node", level = key.level);
    // No buffer: all one side of the surface, which the bounds now know.
    let Some(buffer) = ({
        span!("node: buffer");
        build_buffer(key, gen, &mut source, cache)
    }) else {
        return Built::uniform(cache.known_uniform(key).unwrap_or(false));
    };
    // Its solid samples as bits, once: the mesher and the culling read them.
    let masks = {
        span!("node: masks");
        Masks::of_buffer(&buffer)
    };
    // The whole node, always: what of it can be seen is not asked here.
    let surface = {
        span!("node: mesh");
        if bands > 1 { mesh_chunk_on_pool(&buffer, &masks, &flying_edges::MeshOptions::chunk(buffer.size()), bands) } else { flying_edges::mesh_chunk_masked(&buffer, &masks) }
    };
    let trees = {
        span!("node: trees");
        if surface.is_empty() { Vec::new() } else { place(gen, key, &buffer, felled) }
    };
    let patches = {
        span!("node: patches");
        if crate::dev::exp("nopatches") { Vec::new() } else { patches(key, gen, &source.edits, cache, &buffer, faces) }
    };
    // Grass and cave mushrooms at level 0 only; the shader fades them out
    // well before it ends.
    let tufts = {
        span!("node: grass");
        if key.level == 0 && !surface.is_empty() {
            let mut tufts = grass(gen, key, &buffer);
            tufts.extend(mushrooms(gen, key, &buffer));
            tufts
        } else {
            Vec::new()
        }
    };
    // Far out, cards once the atlas is baked.
    let cards = cards.filter(|_| key.level >= CARD_LEVEL);
    let trees_mesh = {
        span!("node: foliage mesh");
        match &cards {
            Some(extents) => cards_mesh(&trees, key.sample_origin().as_vec3(), key.step(), widening(key.level), extents),
            None => foliage_mesh(key, &trees, &tufts),
        }
    };
    let boxes = match (&trees_mesh, sight::way()) {
        (Some((mesh, ..)), Some(_)) => sight::foliage_boxes(key, mesh, cards.is_some().then_some(&trees)),
        _ => Vec::new(),
    };
    // Its box, the trees' too.
    let mut bounds = surface.positions.iter().fold(None, |b: Option<(Vec3, Vec3)>, &p| Some(b.map_or((p, p), |(lo, hi)| (lo.min(p), hi.max(p))))).map(|(lo, hi)| (key.to_world(lo), key.to_world(hi)));
    if let Some((_, aabb, _)) = &trees_mesh {
        let (o, step) = (key.sample_origin().as_vec3(), key.step() as f32);
        let (lo, hi) = (o + Vec3::from(aabb.min()) * step, o + Vec3::from(aabb.max()) * step);
        bounds = Some(bounds.map_or((lo, hi), |(a, b)| (a.min(lo), b.max(hi))));
    }
    // Sky light: a node wholly under its footprint's lowest ground has no
    // sky over its top face.
    let top = (key.sample_origin().y + (CHUNK as i32 - 1) * key.step()) as f32;
    let open_top = cache.lowest_ground(key).is_none_or(|ground| top > ground - 2.0);
    let light = {
        span!("node: sky light");
        sky_light(&buffer, open_top)
    };
    let buried = bounds.zip(cache.lowest_ground(key)).is_some_and(|((_, hi), ground)| hi.y < ground - 4.0);
    span!("node: pack");
    let parts = std::iter::once((None, surface))
        .chain(patches.into_iter().map(|(face, s)| (Some(face), s)))
        .filter_map(|(seam, s)| {
            let triangles = s.triangle_count();
            let lo = s.positions.iter().copied().reduce(Vec3::min)?;
            let hi = s.positions.iter().copied().reduce(Vec3::max)?;
            let mesh = terrain_mesh(s, |p| light_at(&light, &buffer, p));
            Some(BuiltPart { seam, bytes: bytes_of(&mesh), mesh, aabb: Aabb::from_min_max(lo, hi), triangles })
        })
        .collect();
    let trees = if key.level == 0 { trees } else { Vec::new() };
    let masks = Arc::new(masks);
    let learned = sight::way().map(|_| {
        span!("node: sight");
        Learned::of(Ok(&masks)).under(&boxes, key)
    });
    // The samples' bits, unless the fan keeps its own.
    let fill = if learned.is_some() { Fill::Air } else { Fill::Samples(masks) };
    let solid = Solid { fill, bounds };
    Built { parts, solid, learned, buried, trees_mesh, cards: cards.is_some(), faces, trees }
}

/// The samples of the node one level coarser across `face` on that face,
/// for the transition patch ([`coarse_face`]); `None` where the patch is
/// surely empty: that node is known all one side, as is this node's face,
/// and no edit says otherwise.
fn coarser_samples(key: NodeKey, face: usize, gen: &WorldGen, edits: &Overlay, cache: &BoundsCache, buffer: &VoxelBuffer) -> Option<Sheet> {
    let coarse = coarser_across(key, face);
    if let Some(solid) = cache.known_uniform(coarse).filter(|_| !edits.lays(coarse.step())) {
        if Sheet::of_face(buffer, face).samples.iter().all(|s| s.is_solid() == solid) {
            return None;
        }
    }
    Some(coarse_face(key, face, gen, edits))
}

/// A node's transition patches (`mesh/transition.rs`) on `faces`, those
/// with triangles: each a surface of its own, so it can be shown alone.
fn patches(key: NodeKey, gen: &WorldGen, edits: &Overlay, cache: &BoundsCache, buffer: &VoxelBuffer, faces: u8) -> Vec<(usize, Surface)> {
    if key.level + 1 >= LEVELS {
        return Vec::new();
    }
    (0..6)
        .filter(|face| faces & 1 << face != 0)
        .filter_map(|face| {
            let coarse = coarser_samples(key, face, gen, edits, cache, buffer)?;
            let mut patch = Surface::default();
            (add_patch(&mut patch, buffer, face, &coarse) > 0).then_some((face, patch))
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
            commands.entity(e).try_insert(MeshTag(0));
        }
        false
    });
    lod.fading = fading;
    lod.stats.despawned += despawned;

    for key in std::mem::take(&mut lod.unlearned) {
        culling.unlearn(key);
    }
    let selection = select(eye, lod.window, &lod.split);
    lod.split = selection.split;
    lod.wanted = selection.leaves.into_iter().collect();
    // Buried nodes the eye can't look into: stand-ins, nothing built.
    let cold: HashSet<NodeKey> = lod.wanted.iter().filter(|k| lod.is_cold(**k, &edits, &culling)).copied().collect();
    // Far ones behind the horizon: open air, nothing built.
    let beyond = lod.beyond_horizon(&culling, &edits, eye, secs);
    let unbuilt: HashSet<NodeKey> = cold.union(&beyond).copied().collect();
    // One going away before it was built again: what is known of it is of its old samples.
    for key in beyond.iter().filter(|k| !lod.beyond.contains(*k) && (lod.stale.contains(*k) || lod.pending.contains_key(*k))) {
        culling.unlearn(*key);
    }
    let wanted = &lod.wanted;
    lod.pending.retain(|k, _| wanted.contains(k) && !unbuilt.contains(k));
    // Cold nodes (new, or built and gone cold) become stand-ins; stand-ins
    // grown hot get built.
    let to_stand_in: Vec<NodeKey> = cold.iter().filter(|k| !lod.stand_ins.contains(*k)).copied().collect();
    for key in to_stand_in {
        lod.install_stand_in(&mut commands, &mut meshes, &handles, &mut culling, key);
    }
    let gone: Vec<NodeKey> = beyond.iter().filter(|k| !lod.beyond.contains(*k)).copied().collect();
    for key in gone {
        lod.install(&mut commands, &mut meshes, &handles, &mut culling, key, Built::stand_in(false));
        lod.beyond.insert(key);
    }
    let warmed: Vec<NodeKey> = lod.stand_ins.iter().filter(|k| !cold.contains(*k)).copied().collect();
    lod.stale.extend(warmed);
    // Over the horizon now: before anything else, since nothing is drawn in
    // their place meanwhile.
    let risen: Vec<NodeKey> = lod.beyond.iter().filter(|k| !beyond.contains(*k)).copied().collect();
    lod.urgent.extend(risen.iter().filter(|k| lod.wanted.contains(*k)));
    lod.stale.extend(risen);
    lod.stale.retain(|k| !unbuilt.contains(k));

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
        if again {
            lod.stale.insert(key);
        }
    }
    let pending = &lod.pending;
    lod.outdated.retain(|k| pending.contains_key(k));
    lod.stats.install_ms += ms(started);

    let t_queue = std::time::Instant::now();
    lod.queue_builds(&mut commands, &mut meshes, &handles, &mut culling, &terrain, &edits, eye, &unbuilt);
    lod.stats.queue_ms += ms(t_queue);
    let t_swap = std::time::Instant::now();
    if let Some(sight) = culling.sight().filter(|_| crate::dev::exp("sightlog")) {
        let mut out: Vec<String> = lod.wanted.iter().filter(|k| sight.wants(**k) && (lod.beyond.contains(*k) || !lod.resident.contains_key(*k)))
            .map(|k| format!("L{} {}{}{}{}", k.level, k.index, if lod.pending.contains_key(k) { " pending" } else { "" }, if lod.stale.contains(k) { " stale" } else { "" }, if sight.draws(*k) { " DRAWS" } else { "" })).collect();
        out.sort();
        info!("frame: {} building, {} queued; lacking {}: {}", lod.pending.len(), lod.stats.queue, out.len(), out.join("; "));
        lod.stats.queue = 0;
    }
    let (retire, shown) = swap(&lod.wanted, &lod.resident);
    lod.stats.retired += retire.len() as u32;
    for key in retire {
        lod.retire(&mut commands, &mut meshes, &handles, &mut culling, &time, key);
    }
    for (key, show) in shown {
        let r = lod.resident.get_mut(&key).unwrap();
        if r.shown != show {
            r.shown = show;
            lod.touch_seams(key);
            let r = lod.resident.get_mut(&key).unwrap();
            if show {
                for part in lod.parts.get(&key).into_iter().flatten().filter(|p| p.tree) {
                    commands.entity(part.entity).insert(fade_tag(&time, false));
                    lod.fading.push((part.entity, secs + lod.tree_fade, false));
                }
            }
            if let Some(e) = r.entity {
                commands.entity(e).insert(if show { Visibility::Inherited } else { Visibility::Hidden });
            }
        }
    }
    lod.update_seams(&mut commands);
    lod.stats.swap_ms += ms(t_swap);
}

/// Seconds a built far node is kept behind the horizon.
const KEEP_SECS: f32 = 3.0;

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

/// Whether a node is near: level 0, in the window or the ring of nodes
/// round it. Near nodes are built however deep they lie.
fn near(window: Window, key: NodeKey) -> bool {
    let l = key.index - window.origin;
    key.level == 0 && l.cmpge(IVec3::NEG_ONE).all() && l.cmple(window.chunks.as_ivec3()).all()
}

/// Whether a node built with patches on `faces` needs one it lacks.
fn lacks_patches(window: Window, key: NodeKey, faces: u8) -> bool {
    window.seam_faces(key) & !faces != 0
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
        let built = build_mesh(key, &gen, Source { window: None, edits: Overlay::default() }, &cache, ALL_FACES, &Felled::default(), None, 1);
        let ground: Vec<&BuiltPart> = built.parts.iter().filter(|p| p.seam.is_none()).collect();
        assert_eq!(ground.len(), 1);
        assert_eq!(ground[0].triangles, flying_edges::mesh_chunk(&buffer).triangle_count());
        let (lo, hi) = built.solid.bounds.unwrap();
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
    fn a_cold_stand_in_takes_no_build() {
        let mut lod = lod();
        let (cold, warmed, missing) = (IVec3::X, IVec3::Y, IVec3::Z);
        let key = |index| NodeKey { level: 0, index };
        lod.wanted = [cold, warmed, missing].map(key).into_iter().collect();
        for k in [cold, warmed].map(key) {
            lod.resident.insert(k, Resident { entity: None, shown: true, faces: ALL_FACES });
            lod.stand_ins.insert(k);
            lod.stale.insert(k);
        }
        let mut todo = lod.to_build(&HashSet::from_iter([key(cold)]));
        todo.sort_by_key(|k| k.index.z);
        assert_eq!(todo, [key(warmed), key(missing)]);
    }

    /// A buried cave built while it was near is not swapped for rock when
    /// the ring moves on, so long as it is in sight.
    #[test]
    fn a_cave_in_sight_stays_built() {
        let mut lod = lod();
        lod.caves_on_demand = true;
        let (edits, mut culling) = (EditStore::default(), Culling::default());
        let key = NodeKey { level: 0, index: IVec3::new(12, -1, 12) };
        node_buffer(key, &lod.gen, &Overlay::default(), &lod.bounds);
        assert!(lod.bounds.buried(key) && lod.is_cold(key, &edits, &culling), "the node is wrong for this");
        let part = Entity::from_raw(7);
        lod.resident.insert(key, Resident { entity: Some(Entity::from_raw(6)), shown: true, faces: ALL_FACES });
        lod.parts.insert(key, vec![Part { entity: part, triangles: 1, bytes: 1, tree: false, seam: None, seam_shown: false }]);
        assert!(!lod.is_cold(key, &edits, &culling), "in sight");
        culling.hide(key);
        assert!(lod.is_cold(key, &edits, &culling), "out of sight");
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
