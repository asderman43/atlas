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
    render::{mesh::MeshTag, primitives::Aabb, view::RenderLayers},
    tasks::{block_on, AsyncComputeTaskPool, ComputeTaskPool, Task},
};

use atlas_voxel::{VoxelBuffer, ISO};
use atlas_mesh::{flying_edges, skirt::add_skirts, transition::{add_patch, plane_axes, Sheet}, Surface};
use atlas_world::{generator::WorldGen, edits::{EditStore, Overlay}, foliage::{grass, mushrooms, place, Felled, Tree as Plant}, light::{light_at, sky_light}, lod::{ancestor, coarse_face, node_buffer, select, swap, BoundsCache, NodeKey, Window, HOT_SECS, LEVELS}, occluder::{Blocks, CubeMemory, DepthCube, Rock, RockMap}, occlusion::{built_walk, cave_frontier, cave_walk, horizon_hidden, sky_spaces, surely_open, CullData, EyeCells, Reached, Space, Tree, EYE_SLACK, NO_SPACE}, terrain::{Terrain, CHUNK}};
use crate::render::{
        terrain::material::{terrain_mesh, TerrainMaterial},
        foliage::trees::{foliage_mesh, tree_fade, widening, TreeMaterial},
        foliage::impostors::{cards_mesh, CardMaterial, CARD_LEVEL, KINDS},
    };

/// Nodes being built at once.
const IN_FLIGHT: usize = 16;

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

/// The render layer culled nodes go to: the sun's shadows see it, the
/// camera doesn't (`docs/culling.md`), so a ridge out of sight still
/// shadows the valley in sight.
pub const CULLED_LAYER: usize = 1;


/// What is drawn for a node: built nodes have a mesh entity unless empty.
#[derive(Clone, Copy, Debug)]
pub struct Resident {
    pub entity: Option<Entity>,
    /// Whether the entity is visible (see [`swap`]).
    pub shown: bool,
}

/// Where a node's mesh, built in buffer-local cells, goes.
pub fn node_transform(key: NodeKey) -> Transform {
    Transform::from_translation(key.sample_origin().as_vec3()).with_scale(Vec3::splat(key.step() as f32))
}

/// The node a terrain entity draws: a parent (shown or hidden by the swap)
/// whose children are its mesh's parts, one per open space it has enough
/// triangles of, and one for the rest, so the cave walk hides the caves in
/// a node without the ground over them.
#[derive(Component, Clone, Copy, Debug)]
pub struct Chunk(pub NodeKey);

/// A space with fewer triangles than this shares the node's last part.
const PART_MIN: usize = 1500;

/// A level-0 part is split into pieces of the node, this many samples a
/// side, so the occlusion by rock can hide the pieces behind rock while
/// others show (`docs/culling.md`).
const PIECE: usize = 16;

/// A piece smaller than this joins its space's rest.
const PIECE_MIN: usize = 300;

/// A drawn part of a node's mesh (a child of its entity).
struct Part {
    entity: Entity,
    /// Its open space, or `NO_SPACE`: drawn whenever the node is.
    space: u16,
    triangles: usize,
    /// Its trees (`render/trees.rs`), not ground.
    tree: bool,
    /// The blocks its triangles touch, for the occlusion by rock (`None`:
    /// never hidden by it).
    blocks: Option<Arc<Blocks>>,
    /// What closes the seams to its neighbours, if that is what it is
    /// ([`Seam`]): shown only while needed ([`TerrainLod::update_seams`]);
    /// its visibility is its alone (the culling sets it only on parts with
    /// a space).
    seam: u8,
    /// Whether this seam part is shown now.
    seam_shown: bool,
}

/// What a part closes, as [`Part::seam`] holds it: 0, nothing (ground);
/// skirts, the faces they hang by (bits 0-5, `mesh/skirt.rs`); a
/// transition patch (`mesh/transition.rs`), [`Seam::PATCH`] and its face.
struct Seam;

impl Seam {
    const PATCH: u8 = 0x80;

    fn patch(face: usize) -> u8 {
        Self::PATCH | face as u8
    }

    /// The face of a patch; `None` for skirts and ground.
    fn patch_face(seam: u8) -> Option<usize> {
        (seam & Self::PATCH != 0).then_some((seam & !Self::PATCH) as usize)
    }

    /// Whether a seam part must show: a patch while the node one level
    /// coarser across its face is drawn (`patched`, per face), skirts while
    /// one of their faces isn't closed otherwise (`closed`).
    fn needed(seam: u8, closed: u8, patched: u8) -> bool {
        match Self::patch_face(seam) {
            Some(face) => patched & 1 << face != 0,
            None => seam & !closed != 0,
        }
    }
}

/// A built node: its mesh parts, culling data and trees.
pub struct Built {
    /// The mesh's parts: space, seam ([`Seam`]; 0: ground), mesh (GPU
    /// only), its box, triangles, the blocks they touch.
    parts: Vec<(u16, u8, Mesh, Aabb, usize, Option<Arc<Blocks>>)>,
    /// What the culling needs: open spaces, occluders, the mesh's box.
    cull: CullData,
    /// All of it under the ground: it casts no shadow (the ground above it
    /// already keeps the sun off anything it could shade).
    buried: bool,
    /// Its trees as one mesh (`render/trees.rs`): mesh, box, triangles.
    trees_mesh: Option<(Mesh, Aabb, usize)>,
    /// The trees are cards ([`CardMaterial`]), not meshes.
    cards: bool,
    /// The trees themselves, kept for level 0 (felling).
    trees: Vec<Plant>,
}

impl Built {
    /// No surface: all rock, or all air.
    fn uniform(solid: bool) -> Built {
        Built { parts: Vec::new(), cull: CullData::uniform(solid), buried: false, trees_mesh: None, cards: false, trees: Vec::new() }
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
    /// The window they were started under: their skirts follow it.
    window: Window,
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
    /// Far trees' cards (`render/impostors.rs`): their material, and the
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
    /// Chunks the window left: built without skirts on their inner faces, so
    /// they crack once a neighbour turns coarse. Rebuilt before anything else.
    urgent: HashSet<NodeKey>,
    /// Edit remeshes in flight, oldest first.
    remeshes: VecDeque<EditBatch>,
    /// Per built node, what the culling reads, and its mesh's parts.
    cull: HashMap<NodeKey, CullData>,
    parts: HashMap<NodeKey, Vec<Part>>,
    /// Culling on (C toggles it), the parts it hides, and the eye and
    /// state it last worked from.
    pub culling: bool,
    culled: HashSet<Entity>,
    /// Of those, the ones in spaces closed in rock: hidden from the sun
    /// too.
    dark: HashSet<Entity>,
    cull_eye: Option<Vec3>,
    /// The eye last frame, its speed and velocity (smoothed), for the
    /// slack a pass needs ([`horizon_hidden`]) and where the eye may go
    /// while the occlusion by rock holds.
    eye_motion: Option<(Vec3, f32, Vec3)>,
    /// The last pass applied, while its occlusion by rock hides anything:
    /// dropped (applied again without it) once the eye leaves the box it
    /// allowed for or rock it used changes.
    last_cull: Option<CullResult>,
    /// The rock test's cube memory between passes.
    cubes: Vec<CubeMemory>,
    /// The eye's node's spaces per cell (`EyeCells`), while it stays as
    /// built: node, its culling data's spaces (as a pointer), the cells.
    eye_cells: Option<(NodeKey, usize, Arc<EyeCells>)>,
    cull_dirty: bool,
    cull_task: Option<CullTask>,
    pub cull_stats: CullStats,
    /// Caves built only where the cave walk can reach (`docs/cave-lod.md`);
    /// off (`ATLAS_ALL_CAVES`), every node is built.
    pub caves_on_demand: bool,
    /// Level-0 nodes the cave walk came near, until when they stay built.
    hot: HashMap<NodeKey, std::time::Instant>,
    /// The last walk's frontier: kept hot while it stands, since the walk
    /// runs only when the eye moves or nodes change (expiring meanwhile, a
    /// still camera's caves went cold, were rebuilt and went cold again).
    frontier: HashSet<NodeKey>,
    /// Wanted level-0 nodes under all but deep caves that the walk hasn't
    /// come near: drawn as solid stand-ins, nothing built.
    cold: HashSet<NodeKey>,
    /// Resident nodes that are such stand-ins.
    stand_ins: HashSet<NodeKey>,
    /// Nodes whose samples changed since they were built (edits far out, a
    /// load): until rebuilt, they may not meet their neighbours exactly.
    reshaped: HashSet<NodeKey>,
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

/// What the last culling pass did.
#[derive(Clone, Copy, Debug, Default)]
pub struct CullStats {
    pub hidden: usize,
    pub by_caves: usize,
    pub by_horizon: usize,
    pub by_rock: usize,
    pub triangles: usize,
    pub hidden_triangles: usize,
    pub micros: u128,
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
            urgent: HashSet::default(),
            remeshes: VecDeque::new(),
            cull: HashMap::default(),
            parts: HashMap::default(),
            culling: true,
            culled: HashSet::default(),
            dark: HashSet::default(),
            cull_eye: None,
            eye_motion: None,
            last_cull: None,
            cubes: Vec::new(),
            eye_cells: None,
            cull_dirty: true,
            cull_task: None,
            cull_stats: CullStats::default(),
            caves_on_demand: !crate::dev::config::config().all_caves,
            hot: HashMap::default(),
            frontier: HashSet::default(),
            cold: HashSet::default(),
            stand_ins: HashSet::default(),
            reshaped: HashSet::default(),
            seams_dirty: HashSet::default(),
            seam_hides: Vec::new(),
            fading: Vec::new(),
            tree_fade: tree_fade(),
            doomed: Vec::new(),
            stats: StreamStats::default(),
        }
    }

    /// Turns culling on or off; the next pass shows the difference.
    pub fn set_culling(&mut self, on: bool) {
        self.culling = on;
        self.cull_dirty = true;
    }

    /// Nodes drawn (with a mesh), and being built.
    pub fn counts(&self) -> (usize, usize) {
        (self.resident.values().filter(|r| r.entity.is_some() && r.shown).count(), self.pending.len())
    }

    /// Every drawn part of a shown node: its level, entity, triangles and
    /// whether it is trees (for the debug page's counts).
    pub fn drawn_parts(&self) -> impl Iterator<Item = (u8, Entity, usize, bool)> + '_ {
        self.parts
            .iter()
            .filter(|(key, _)| self.resident.get(*key).is_some_and(|r| r.entity.is_some() && r.shown))
            .flat_map(|(key, parts)| parts.iter().map(move |p| (key.level, p.entity, p.triangles, p.tree)))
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

    /// Per level of the shown nodes: nodes, ground parts, ground triangles,
    /// those in spaces joined to the sky, in no space (small spaces,
    /// skirts), hidden with no shadow (`dark`), hidden; tree triangles.
    pub fn census(&self) -> Vec<[usize; 8]> {
        let mut out = vec![[0usize; 8]; atlas_world::lod::LEVELS as usize];
        let sky = self.last_cull.as_ref().map(|r| &r.sky);
        for (key, r) in &self.resident {
            if r.entity.is_none() || !r.shown {
                continue;
            }
            let row = &mut out[key.level as usize];
            row[0] += 1;
            for p in self.parts.get(key).into_iter().flatten() {
                if p.tree {
                    row[7] += p.triangles;
                    continue;
                }
                row[1] += 1;
                row[2] += p.triangles;
                if p.space == NO_SPACE {
                    row[4] += p.triangles;
                } else if sky.is_some_and(|s| s.contains(&(*key, p.space))) {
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
    /// they stay drawn; only their skirts change, so they rebuild in the
    /// background.
    pub fn set_window(&mut self, window: Window) {
        let (old, new) = (self.window, window);
        self.window = window;
        self.stats.window_moved = true;
        let keys: Vec<NodeKey> = self.resident.keys().filter(|k| old.owns(**k) || new.owns(**k)).copied().collect();
        self.stale.extend(keys);
        self.urgent.extend(self.stale.iter().filter(|k| old.owns(**k) && !new.owns(**k)));
        // Builds started for the old window have its skirts and buffers:
        // installed, they would clear the stale mark. Built again instead.
        let moved: Vec<NodeKey> = self.pending.keys().filter(|k| old.owns(**k) || new.owns(**k) || near(new, **k) != near(old, **k)).copied().collect();
        for key in moved {
            self.pending.remove(&key);
        }
        // Grass only round the window: the nodes it came to are built with
        // it, the ones it left without.
        let changed: Vec<NodeKey> = self.resident.keys().filter(|k| near(new, **k) != near(old, **k)).copied().collect();
        self.stale.extend(changed);
    }

    /// Marks the coarse nodes whose buffers read the world samples
    /// `min..=max` for a rebuild in the background (level 0 remeshes at
    /// at once: [`Self::remesh`]).
    pub fn edited(&mut self, min: IVec3, max: IVec3) {
        let keys: Vec<NodeKey> = self
            .resident
            .keys()
            .filter(|k| {
                let lo = k.sample_origin();
                let hi = lo + (CHUNK as i32 - 1) * k.step();
                k.level > 0 && lo.cmple(max).all() && hi.cmpge(min).all()
            })
            .copied()
            .collect();
        self.reshape(&keys);
        self.stale.extend(keys);
    }

    /// Marks nodes as built from samples that have changed since.
    fn reshape(&mut self, keys: &[NodeKey]) {
        for &key in keys {
            self.reshaped.insert(key);
            self.touch_seams(key);
        }
    }

    /// The node's seams, and those of the nodes across its faces (of its
    /// level, a level coarser and a level finer), may have to change.
    fn touch_seams(&mut self, key: NodeKey) {
        self.seams_dirty.insert(key);
        for face in 0..6 {
            self.seams_dirty.insert(across(key, face));
            if key.level + 1 < LEVELS {
                self.seams_dirty.insert(coarser_across(key, face));
            }
            if key.level > 0 {
                self.seams_dirty.extend(finer_across(key, face));
            }
        }
    }

    /// Whether a node is drawn as built from the samples as they are (not a
    /// stand-in): a mesh beside it built from the same samples meets it.
    fn drawn(&self, key: NodeKey) -> bool {
        self.resident.get(&key).is_some_and(|r| r.shown) && !self.stand_ins.contains(&key) && !self.reshaped.contains(&key)
    }

    /// The faces of a node across which a drawn node of the same level
    /// stands: the two meshes end on the same samples there, so they meet
    /// exactly and need nothing between them.
    fn meets(&self, key: NodeKey) -> u8 {
        self.faces_where(key, |face| self.drawn(across(key, face)))
    }

    /// The faces of a node across which the drawn node is a level coarser:
    /// this node's transition patch there closes the seam.
    fn patched(&self, key: NodeKey) -> u8 {
        if key.level + 1 >= LEVELS {
            return 0;
        }
        self.faces_where(key, |face| self.drawn(coarser_across(key, face)))
    }

    /// The faces of a node across which the drawn nodes are a level finer,
    /// all four of them: their patches close the seam.
    fn patched_from_finer(&self, key: NodeKey) -> u8 {
        if key.level == 0 {
            return 0;
        }
        self.faces_where(key, |face| finer_across(key, face).iter().all(|&n| self.drawn(n)))
    }

    /// The faces of a node closed without skirts.
    fn closed(&self, key: NodeKey) -> u8 {
        self.meets(key) | self.patched(key) | self.patched_from_finer(key)
    }

    /// The faces for which `test` holds; none while the node itself was
    /// built from samples that have changed since.
    fn faces_where(&self, key: NodeKey, test: impl Fn(usize) -> bool) -> u8 {
        if self.reshaped.contains(&key) {
            return 0;
        }
        (0..6).fold(0, |mask, face| mask | (test(face) as u8) << face)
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
            let (closed, patched) = (self.closed(key), self.patched(key));
            let parts = self.parts.get_mut(&key).unwrap();
            let mut later = false;
            for part in parts.iter_mut().filter(|p| p.seam != 0) {
                let need = Seam::needed(part.seam, closed, patched);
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
        let keys: Vec<NodeKey> = self.resident.keys().copied().collect();
        self.reshape(&keys);
        self.stale.extend(keys);
    }

    /// Marks every resident node but the window's for a rebuild.
    pub fn rebuild_generated(&mut self) {
        let keys: Vec<NodeKey> = self.resident.keys().filter(|k| !self.window.owns(**k)).copied().collect();
        self.reshape(&keys);
        self.stale.extend(keys);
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
    /// stay drawn until then.
    pub fn remesh(&mut self, terrain: &Terrain, edits: &EditStore, keys: impl IntoIterator<Item = NodeKey>) {
        let pool = ComputeTaskPool::get();
        let mut tasks = Vec::new();
        for key in keys {
            if !self.is_resident(key) {
                continue;
            }
            // A background build of it read the old samples.
            self.cancel(key);
            let source = self.source(key, terrain, edits);
            let (gen, cache, faces, felled) = (self.gen.clone(), self.bounds.clone(), self.window.skirt_faces(key), self.felled.clone());
            let (grassy, cards) = (near(self.window, key), self.card_extents);
            // An edit waits on these: each chunk's slabs meshed on every
            // compute thread.
            let bands = pool.thread_num();
            tasks.push((key, pool.spawn(async move {
                span!("edit remesh");
                build_mesh(key, &gen, source, &cache, faces, grassy, &felled, cards, bands)
            })));
        }
        if !tasks.is_empty() {
            crate::dev::record::event("remesh", || format!("{} chunks started", tasks.len()));
            self.remeshes.push_back(EditBatch { window: self.window, tasks, started: std::time::Instant::now() });
        }
    }

    /// Puts finished edit remeshes in place, oldest batch first, each only
    /// once all of its meshes are built.
    pub fn finish_remeshes(&mut self, commands: &mut Commands, meshes: &mut Assets<Mesh>, handles: &Query<&Mesh3d>) {
        while self.remeshes.front().is_some_and(|b| b.tasks.iter().all(|(_, t)| t.is_finished())) {
            let batch = self.remeshes.pop_front().unwrap();
            crate::dev::record::event("remesh", || format!("{} chunks in place after {:.1} ms", batch.tasks.len(), batch.started.elapsed().as_secs_f64() * 1000.0));
            for (key, task) in batch.tasks {
                let built = block_on(task);
                // Retired meanwhile (the camera moved on): nothing to replace.
                if !self.is_resident(key) {
                    continue;
                }
                self.install(commands, meshes, handles, key, built);
                // The window moved meanwhile: its skirts are the old window's.
                // Or its grass: built for a window it was out of the ring of.
                if batch.window != self.window
                    && (batch.window.skirt_faces(key) != self.window.skirt_faces(key) || near(batch.window, key) != near(self.window, key))
                {
                    self.stale.insert(key);
                }
            }
        }
    }

    /// Drops a build in flight: its inputs changed.
    pub fn cancel(&mut self, key: NodeKey) {
        self.pending.remove(&key);
    }

    /// Puts a built node in place: a new node is spawned hidden (the swap
    /// shows it); a rebuilt one keeps its visibility.
    pub fn install(&mut self, commands: &mut Commands, meshes: &mut Assets<Mesh>, handles: &Query<&Mesh3d>, key: NodeKey, built: Built) {
        span!("install node");
        let Built { parts, cull, buried, trees_mesh, cards, trees } = built;
        self.stats.installed += 1;
        self.stats.installed_triangles += parts.iter().map(|p| p.4 as u32).sum::<u32>();
        self.stand_ins.remove(&key);
        if trees.is_empty() {
            self.trees.remove(&key);
        } else {
            self.trees.insert(key, trees);
        }
        self.cull.insert(key, cull);
        self.cull_dirty = true;
        self.stale.remove(&key);
        self.urgent.remove(&key);
        self.reshaped.remove(&key);
        self.touch_seams(key);
        let shown = self.resident.get(&key).is_some_and(|r| r.shown);
        let old = self.resident.get(&key).and_then(|r| r.entity);
        // The old parts go (a few frames later, so the new ones are drawn
        // by then); the new ones are spawned fresh (so each gets its mesh's
        // bounds) and drawn until the next culling pass says otherwise.
        for part in self.parts.remove(&key).unwrap_or_default() {
            self.culled.remove(&part.entity);
            self.dark.remove(&part.entity);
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
                let (closed, patched) = (self.closed(key), self.patched(key));
                let mut parts: Vec<Part> = parts
                    .into_iter()
                    .map(|(space, seam, mesh, aabb, triangles, blocks)| {
                        let seam_shown = seam != 0 && Seam::needed(seam, closed, patched);
                        let visibility = if seam == 0 || seam_shown { Visibility::Inherited } else { Visibility::Hidden };
                        let mut child = commands.spawn((Mesh3d(meshes.add(mesh)), aabb, MeshMaterial3d(self.material.clone()), Transform::IDENTITY, visibility, ChildOf(e)));
                        if no_shadow {
                            child.insert(NotShadowCaster);
                        }
                        Part { entity: child.id(), space, triangles, tree: false, blocks, seam, seam_shown }
                    })
                    .collect();
                // The trees: drawn whenever the node is (on its surface).
                if let Some((mesh, aabb, triangles)) = trees_mesh.filter(|_| !crate::dev::exp("notrees")) {
                    let mut child = commands.spawn((Mesh3d(meshes.add(mesh)), aabb, Transform::IDENTITY, Visibility::Inherited, ChildOf(e)));
                    if cards {
                        child.insert(MeshMaterial3d(self.card_material.clone()));
                    } else {
                        child.insert(MeshMaterial3d(self.tree_material.clone()));
                    }
                    if key.level >= TREE_SHADOW_LEVELS {
                        child.insert(NotShadowCaster);
                    }
                    parts.push(Part { entity: child.id(), space: NO_SPACE, triangles, tree: true, blocks: None, seam: 0, seam_shown: false });
                }
                self.parts.insert(key, parts);
                Some(e)
            }
        };
        self.resident.insert(key, Resident { entity, shown });
    }

    /// Starts building the whole selection around `camera` at once (not
    /// [`IN_FLIGHT`] at a time): the start-up build. [`stream_terrain`]
    /// installs the nodes as they land, so each mesh goes to the GPU and
    /// leaves main memory as soon as it is built; [`Self::start_progress`]
    /// says when all are in.
    pub fn start_all(&mut self, terrain: &Terrain, edits: &EditStore, camera: Vec3) {
        let selection = select(camera, self.window, &self.split);
        // The surface's row first, bottom-up, so the sky over a column and
        // the rock under it (the row below) find its bounds cached and are
        // known uniform without generating it again.
        let mut keys = selection.leaves.clone();
        keys.sort_by_key(|k| (k.index.y < 0, k.index.y));
        let pool = AsyncComputeTaskPool::get();
        for key in keys {
            let source = self.source(key, terrain, edits);
            let (gen, cache, faces, grassy) = (self.gen.clone(), self.bounds.clone(), self.window.skirt_faces(key), near(self.window, key));
            let (felled, cards) = (self.felled.clone(), self.card_extents);
            self.pending.insert(key, pool.spawn(async move { build_mesh(key, &gen, source, &cache, faces, grassy, &felled, cards, 1) }));
        }
        self.split = selection.split;
        self.wanted = selection.leaves.into_iter().collect();
    }

    /// Wanted nodes built, out of all wanted.
    /// Whether a wanted node can go unbuilt, a solid stand-in: level 0,
    /// outside the window and the ring round it, under all but deep caves,
    /// unedited, and not near where the cave walk reached.
    fn is_cold(&self, key: NodeKey, edits: &EditStore) -> bool {
        let lo = key.sample_origin();
        self.caves_on_demand
            && key.level == 0
            && !near(self.window, key)
            && !self.hot.contains_key(&key)
            && self.bounds.buried(key)
            && !edits.any_in(lo, lo + CHUNK as i32)
    }

    /// Puts a solid stand-in in place of a cold node.
    fn install_stand_in(&mut self, commands: &mut Commands, meshes: &mut Assets<Mesh>, handles: &Query<&Mesh3d>, key: NodeKey) {
        self.install(commands, meshes, handles, key, Built::uniform(true));
        self.stand_ins.insert(key);
    }

    /// Stand-ins resident, and nodes kept built for the cave walk.
    pub fn cave_counts(&self) -> (usize, usize) {
        (self.stand_ins.len(), self.hot.len())
    }

    pub fn start_progress(&self) -> (usize, usize) {
        (self.wanted.iter().filter(|k| self.resident.contains_key(*k)).count(), self.wanted.len())
    }
}

/// Gives entity `e` a new mesh together with its bounds (`Aabb`), which Bevy
/// computes only for entities without one: kept from the old mesh, they
/// cull the new one wherever it reaches past the old box.
pub fn replace_mesh(commands: &mut Commands, meshes: &mut Assets<Mesh>, e: Entity, mesh: Mesh) {
    use bevy::render::mesh::MeshAabb;
    let aabb = mesh.compute_aabb();
    let mut entity = commands.entity(e);
    entity.insert(Mesh3d(meshes.add(mesh)));
    match aabb {
        Some(aabb) => {
            entity.insert(aabb);
        }
        None => {
            entity.remove::<bevy::render::primitives::Aabb>();
        }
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
pub fn mesh_chunk_on_pool(buffer: &VoxelBuffer, bands: usize) -> Surface {
    let pool = ComputeTaskPool::get();
    flying_edges::mesh_parallel(buffer, &flying_edges::MeshOptions::chunk(buffer.size()), bands, |f, k| {
        pool.scope(|s| {
            for i in 0..k {
                s.spawn(async move { f(i) });
            }
        });
    })
}

/// Builds a node: buffer, mesh in `bands` slabs at once (1: on this thread
/// alone; streaming keeps every core busy with whole nodes and leaves the
/// compute pool to the frame's systems), seams (skirts and transition
/// patches on `faces`), culling data, foliage.
#[allow(clippy::too_many_arguments)]
fn build_mesh(key: NodeKey, gen: &WorldGen, mut source: Source, cache: &BoundsCache, faces: u8, grassy: bool, felled: &Felled, cards: Option<[Vec2; KINDS.len()]>, bands: usize) -> Built {
    // Each phase is a span (Tracy, the profile layer): `docs/perf-tooling.md`.
    span!("build node", level = key.level);
    // No buffer: all one side of the surface, which the bounds now know.
    let Some(buffer) = ({
        span!("node: buffer");
        build_buffer(key, gen, &mut source, cache)
    }) else {
        let solid = cache.known_uniform(key).unwrap_or(false);
        let mut built = Built::uniform(solid);
        // Known all rock (not a cold stand-in): rock for the occlusion.
        if solid && key.level == 0 {
            built.cull.rock = Some(Rock::full());
        }
        return built;
    };
    let mut surface = {
        span!("node: mesh");
        if bands > 1 { mesh_chunk_on_pool(&buffer, bands) } else { flying_edges::mesh_chunk(&buffer) }
    };
    let trees = {
        span!("node: trees");
        if surface.is_empty() { Vec::new() } else { place(gen, key, &buffer, felled) }
    };
    // Per triangle, its seam ([`Seam`]; 0: ground).
    let seams = {
        span!("node: seams");
        let mut seams = vec![0u8; surface.triangle_count()];
        seams.extend(add_skirts(&mut surface, &buffer, faces));
        if key.level + 1 < LEVELS && !crate::dev::exp("nopatches") {
            for face in (0..6).filter(|f| faces & 1 << f != 0) {
                let Some(coarse) = coarser_samples(key, face, gen, &source.edits, cache, &buffer) else {
                    continue;
                };
                let added = add_patch(&mut surface, &buffer, face, &coarse);
                seams.extend(std::iter::repeat_n(Seam::patch(face), added));
            }
        }
        seams
    };
    let (mut cull, spaces) = {
        span!("node: occlusion");
        CullData::labelled(key, &buffer, &surface)
    };
    // Grass and cave mushrooms only near the camera: the window and the
    // ring round it.
    let tufts = {
        span!("node: grass");
        if grassy && !surface.is_empty() { [grass(gen, key, &buffer), mushrooms(gen, key, &buffer)].concat() } else { Vec::new() }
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
    // The culling tests the node by its box: the trees' too.
    if let Some((_, aabb, _)) = &trees_mesh {
        let (o, step) = (key.sample_origin().as_vec3(), key.step() as f32);
        let (lo, hi) = (o + Vec3::from(aabb.min()) * step, o + Vec3::from(aabb.max()) * step);
        cull.bounds = Some(cull.bounds.map_or((lo, hi), |(a, b)| (a.min(lo), b.max(hi))));
    }
    // Sky light: a node wholly under its footprint's lowest ground has no
    // sky over its top face.
    let top = (key.sample_origin().y + (CHUNK as i32 - 1) * key.step()) as f32;
    let open_top = cache.lowest_ground(key).is_none_or(|ground| top > ground - 2.0);
    let light = {
        span!("node: sky light");
        sky_light(&buffer, open_top)
    };
    let buried = cull.bounds.zip(cache.lowest_ground(key)).is_some_and(|((_, hi), ground)| hi.y < ground - 4.0);
    span!("node: pack");
    let parts = split_by_space(surface, &spaces, &seams, key.level == 0)
        .into_iter()
        .filter_map(|(space, seam, s)| {
            let n = s.triangle_count();
            let lo = s.positions.iter().copied().reduce(Vec3::min)?;
            let hi = s.positions.iter().copied().reduce(Vec3::max)?;
            let blocks = Blocks::touched(&s.positions, &s.indices).map(Arc::new);
            Some((space, seam, terrain_mesh(s, |p| light_at(&light, &buffer, p)), Aabb::from_min_max(lo, hi), n, blocks))
        })
        .collect();
    let trees = if key.level == 0 { trees } else { Vec::new() };
    Built { parts, cull, buried, trees_mesh, cards: cards.is_some(), trees }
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

/// The surface's triangles in parts by open space (`spaces`, per
/// triangle): one per space with at least [`PART_MIN`] of them, the rest
/// together as [`NO_SPACE`] (last). With `by_octant` (level 0), each of
/// those split again by the octant of the node holding the triangle's
/// middle, pieces under [`PIECE_MIN`] kept together as the space's rest.
/// Seams (`seams`, per triangle: [`Seam`], 0 for ground) go apart, in
/// [`NO_SPACE`] parts: skirts by the first face they hang by, patches by
/// their face, so each face's can be shown alone; a skirt part's mask is
/// all its triangles' faces.
fn split_by_space(surface: Surface, spaces: &[u16], seams: &[u8], by_octant: bool) -> Vec<(u16, u8, Surface)> {
    if surface.is_empty() {
        return Vec::new();
    }
    let mut count: HashMap<u16, usize> = HashMap::default();
    for (&s, _) in spaces.iter().zip(seams).filter(|(_, m)| **m == 0) {
        *count.entry(s).or_default() += 1;
    }
    let part_of = |s: u16| if s != NO_SPACE && count[&s] >= PART_MIN { s } else { NO_SPACE };
    // Per triangle, its part: space, and piece of the node ([`PIECE`]
    // samples a side; `u8::MAX`: the space's rest).
    let per = CHUNK / PIECE;
    let tris = surface.indices.as_chunks::<3>().0;
    // Seams after the pieces: skirts (NO_SPACE, u8::MAX - 1 - first face),
    // patches (NO_SPACE, u8::MAX - 7 - face).
    let mut key: Vec<(u16, u8)> = tris
        .iter()
        .enumerate()
        .map(|(t, tri)| {
            if let Some(face) = Seam::patch_face(seams[t]) {
                return (NO_SPACE, u8::MAX - 7 - face as u8);
            }
            if seams[t] != 0 {
                return (NO_SPACE, u8::MAX - 1 - seams[t].trailing_zeros() as u8);
            }
            let octant = if by_octant {
                let m = (surface.positions[tri[0] as usize] + surface.positions[tri[1] as usize] + surface.positions[tri[2] as usize]) / 3.0;
                let c = (m / PIECE as f32).floor().as_uvec3().min(UVec3::splat(per as u32 - 1));
                (c.x + per as u32 * (c.y + per as u32 * c.z)) as u8
            } else {
                0
            };
            (part_of(spaces[t]), octant)
        })
        .collect();
    if by_octant {
        let mut pieces: HashMap<(u16, u8), usize> = HashMap::default();
        for k in &key {
            *pieces.entry(*k).or_default() += 1;
        }
        for (k, &m) in key.iter_mut().zip(seams) {
            if m == 0 && pieces[k] < PIECE_MIN {
                k.1 = u8::MAX;
            }
        }
    }
    let mut keys = key.clone();
    keys.sort_unstable();
    keys.dedup();
    // Per part, its seam (skirts: the faces they hang by).
    let mut masks = vec![0u8; keys.len()];
    if keys.len() == 1 {
        return vec![(keys[0].0, seams.iter().fold(0, |a, m| a | m), surface)];
    }
    // One pass over the triangles grouped by part, in their order: the same
    // parts as cutting each out of the whole, without a remap the size of
    // the node per part (with pieces, ~50 parts a node made that GBs a
    // flight).
    let index: HashMap<(u16, u8), usize> = keys.iter().enumerate().map(|(i, k)| (*k, i)).collect();
    let part_of_tri: Vec<u32> = key.iter().map(|k| index[k] as u32).collect();
    for (&p, &m) in part_of_tri.iter().zip(seams) {
        masks[p as usize] |= m;
    }
    let mut starts = vec![0usize; keys.len() + 1];
    for &p in &part_of_tri {
        starts[p as usize + 1] += 1;
    }
    for i in 0..keys.len() {
        starts[i + 1] += starts[i];
    }
    let mut parts: Vec<Surface> = (0..keys.len())
        .map(|p| {
            let n = starts[p + 1] - starts[p];
            Surface { indices: Vec::with_capacity(3 * n), ..Surface::default() }
        })
        .collect();
    let mut order = vec![0u32; tris.len()];
    let mut next = starts.clone();
    for (t, &p) in part_of_tri.iter().enumerate() {
        order[next[p as usize]] = t as u32;
        next[p as usize] += 1;
    }
    // Per vertex: the part it was last given to, and its index there.
    let mut remap = vec![(u32::MAX, 0u32); surface.positions.len()];
    for &t in &order {
        let p = part_of_tri[t as usize];
        let part = &mut parts[p as usize];
        for &v in &tris[t as usize] {
            let v = v as usize;
            if remap[v].0 != p {
                remap[v] = (p, part.positions.len() as u32);
                part.positions.push(surface.positions[v]);
                part.normals.push(surface.normals[v]);
                part.weights.push(surface.weights[v]);
            }
            part.indices.push(remap[v].1);
        }
    }
    keys.into_iter().zip(masks).zip(parts).map(|((k, mask), part)| (k.0, mask, part)).collect()
}

/// Each frame: select around the camera, collect finished builds, start new
/// ones nearest first, and swap.
#[allow(clippy::too_many_arguments)]
pub fn stream_terrain(
    mut commands: Commands,
    mut lod: ResMut<TerrainLod>,
    terrain: Res<Terrain>,
    edits: Res<EditStore>,
    camera: Query<&GlobalTransform, MainCamera>,
    mut meshes: ResMut<Assets<Mesh>>,
    handles: Query<&Mesh3d>,
    time: Res<Time>,
) {
    let Ok(camera) = camera.single() else { return };
    let eye = camera.translation();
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

    let selection = select(eye, lod.window, &lod.split);
    lod.split = selection.split;
    lod.wanted = selection.leaves.into_iter().collect();
    // Caves out of the walk's reach: stand-ins, nothing built.
    let now = std::time::Instant::now();
    let until = now + std::time::Duration::from_secs_f32(HOT_SECS);
    let TerrainLod { hot, frontier, .. } = &mut *lod;
    hot.extend(frontier.iter().map(|&k| (k, until)));
    lod.hot.retain(|_, until| *until > now);
    let cold: HashSet<NodeKey> = lod.wanted.iter().filter(|k| lod.is_cold(**k, &edits)).copied().collect();
    lod.cold = cold;
    let (wanted, cold) = (&lod.wanted, &lod.cold);
    lod.pending.retain(|k, _| wanted.contains(k) && !cold.contains(k));
    // Cold nodes (new, or built and gone cold) become stand-ins; stand-ins
    // grown hot get built.
    let to_stand_in: Vec<NodeKey> = lod.cold.iter().filter(|k| !lod.stand_ins.contains(*k)).copied().collect();
    for key in to_stand_in {
        lod.install_stand_in(&mut commands, &mut meshes, &handles, key);
    }
    let warmed: Vec<NodeKey> = lod.stand_ins.iter().filter(|k| !lod.cold.contains(*k)).copied().collect();
    lod.stale.extend(warmed);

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
        lod.install(&mut commands, &mut meshes, &handles, key, built);
    }
    lod.stats.install_ms += ms(started);

    let t_queue = std::time::Instant::now();
    if lod.pending.len() < IN_FLIGHT {
        let todo: Vec<NodeKey> = lod
            .wanted
            .iter()
            .filter(|k| (!lod.resident.contains_key(*k) || lod.stale.contains(*k)) && !lod.pending.contains_key(*k))
            .copied()
            .collect();
        lod.stats.queue = todo.len() as u32;
        // Known sky or bedrock needs no build.
        let (empty, mut todo): (Vec<NodeKey>, Vec<NodeKey>) =
            todo.into_iter().partition(|k| !lod.window.owns(*k) && lod.bounds.known_empty(*k) && edits_for(*k, &edits).is_empty());
        for key in empty {
            let solid = lod.bounds.known_uniform(key).unwrap_or(false);
            lod.install(&mut commands, &mut meshes, &handles, key, Built::uniform(solid));
        }
        // Nearest first; the rock row below the surface last, by when its
        // footprints' bounds are cached (it is mostly known solid).
        todo.sort_by(|a, b| {
            let urgent = |k: &NodeKey| !lod.urgent.contains(k);
            urgent(a).cmp(&urgent(b))
                .then((a.index.y < 0).cmp(&(b.index.y < 0))).then(a.distance(eye).total_cmp(&b.distance(eye))).then(a.index.y.cmp(&b.index.y))
        });
        let pool = AsyncComputeTaskPool::get();
        for key in todo.into_iter().take(IN_FLIGHT - lod.pending.len()) {
            let source = lod.source(key, &terrain, &edits);
            let (gen, cache) = (lod.gen.clone(), lod.bounds.clone());
            let faces = lod.window.skirt_faces(key);
            let grassy = near(lod.window, key);
            let (felled, cards) = (lod.felled.clone(), lod.card_extents);
            lod.pending.insert(key, pool.spawn(async move { build_mesh(key, &gen, source, &cache, faces, grassy, &felled, cards, 1) }));
        }
    }

    lod.stats.queue_ms += ms(t_queue);
    let t_swap = std::time::Instant::now();
    let (retire, shown) = swap(&lod.wanted, &lod.resident);
    lod.stats.retired += retire.len() as u32;
    for key in retire {
        lod.touch_seams(key);
        lod.reshaped.remove(&key);
        let was_shown = lod.resident.get(&key).is_some_and(|r| r.shown);
        // A shown node stays drawn a few frames (with its parts, which go
        // with it): what is shown in its place this frame is drawn only
        // from the next.
        let mut doomed_meshes = Vec::new();
        for part in lod.parts.remove(&key).unwrap_or_default() {
            lod.culled.remove(&part.entity);
            lod.dark.remove(&part.entity);
            if part.tree && was_shown {
                // Its trees stay a moment on their own, fading out while the
                // new node's fade in.
                commands.entity(part.entity).remove::<ChildOf>().insert((node_transform(key), fade_tag(&time, true)));
                // Still fading in (shown less than a fade ago): that entry
                // would end by tagging it opaque, mid fade-out.
                lod.fading.retain(|(f, ..)| *f != part.entity);
                lod.fading.push((part.entity, secs + lod.tree_fade, true));
            } else if was_shown {
                doomed_meshes.extend(handles.get(part.entity).map(|h| h.id()));
            } else {
                despawn(&mut commands, &mut meshes, &handles, part.entity);
            }
        }
        if let Some(Resident { entity: Some(e), .. }) = lod.resident.remove(&key) {
            if was_shown {
                lod.doomed.push((e, doomed_meshes, OVERLAP_FRAMES));
            } else {
                commands.entity(e).despawn();
            }
        }
        lod.trees.remove(&key);
        lod.stale.remove(&key);
        lod.urgent.remove(&key);
        lod.stand_ins.remove(&key);
        lod.cull.remove(&key);
        lod.cull_dirty = true;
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

/// Main-thread time a frame for putting finished builds in place.
const INSTALL_BUDGET: std::time::Duration = std::time::Duration::from_millis(3);

/// The node of `key`'s level across its `face` (`-x, +x, -y, +y, -z, +z`,
/// as skirts number them).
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
/// round it. Near nodes get grass and cave mushrooms.
fn near(window: Window, key: NodeKey) -> bool {
    let l = key.index - window.origin;
    key.level == 0 && l.cmpge(IVec3::NEG_ONE).all() && l.cmple(window.chunks.as_ivec3()).all()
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

/// Threads the occlusion by rock runs its tests on, within a culling pass.
const ROCK_THREADS: usize = 4;

/// Half-angle (radians) of the cone round the view whose parts the
/// occlusion by rock tests: the view's corners (38°) and 30° for turning.
const TEST_CONE: f32 = 68.0 * std::f32::consts::PI / 180.0;

/// A culling pass in flight: its inputs were copied, so it runs on the pool.
pub struct CullTask(Task<CullResult>);

struct CullResult {
    /// The eye it worked from, and how far from it its horizon answer holds.
    eye: Vec3,
    slack: f32,
    /// What the cave walk reached (`None`: the eye is in no node, so
    /// everything).
    reached: Option<Reached>,
    /// The level-0 nodes to keep built for the caves ([`cave_frontier`]).
    frontier: Option<HashSet<NodeKey>>,
    /// The spaces joined to the sky ([`sky_spaces`]): a hidden part of any
    /// other space casts no shadow worth drawing either.
    sky: HashSet<(NodeKey, u16)>,
    behind: HashSet<NodeKey>,
    /// The parts the occlusion by rock hides (`atlas_world::occluder`):
    /// right for an eye anywhere in `eye + moves`, while the rock it used
    /// (node, which `Rock`) stays.
    occluded: HashSet<Entity>,
    moves: (Vec3, Vec3),
    rocks: Vec<(NodeKey, usize)>,
    /// The rock test's cube memory, back for the next pass.
    cubes: Vec<CubeMemory>,
    /// The eye node's spaces per cell, if worked out anew.
    eye_cells: Option<(NodeKey, usize, Arc<EyeCells>)>,
    micros: u128,
}

impl CullResult {
    /// Whether its occlusion by rock still holds: the eye in its box, and
    /// the rock it used still that of the nodes drawn.
    fn occlusion_holds(&self, eye: Vec3, lod: &TerrainLod) -> bool {
        let d = eye - self.eye;
        d.cmpge(self.moves.0).all()
            && d.cmple(self.moves.1).all()
            && self.rocks.iter().all(|(k, rock)| lod.resident.get(k).is_some_and(|r| r.shown) && lod.cull.get(k).and_then(|c| c.rock.as_ref()).is_some_and(|r| Arc::as_ptr(r) as usize == *rock))
    }
}

/// After streaming: hides the drawn nodes the camera can't see
/// (`docs/culling.md`), by moving them to [`CULLED_LAYER`]. The pass runs on
/// the async pool from copies whenever the camera has moved or the nodes
/// changed, and is applied when it lands, to the nodes then drawn (one it
/// never saw stays drawn).
pub fn cull_terrain(mut commands: Commands, mut lod: ResMut<TerrainLod>, terrain: Res<Terrain>, camera: Query<&GlobalTransform, MainCamera>, time: Res<Time>) {
    let Ok(camera) = camera.single() else { return };
    let eye = camera.translation();
    let lod = &mut *lod;
    // The eye's speed: a pass takes a few frames to land, so its answer
    // must hold that far along (faster rises at once, slower eases off).
    let dt = time.delta_secs().max(1e-4);
    let (speed, velocity) = match lod.eye_motion {
        Some((last, v, vel)) => {
            let now = (eye.distance(last) / dt).min(2000.0);
            let now_vel = ((eye - last) / dt).clamp_length_max(2000.0);
            (if now > v { now } else { v + (now - v) * (dt * 2.0).min(1.0) }, vel + (now_vel - vel) * (dt * 8.0).min(1.0))
        }
        None => (0.0, Vec3::ZERO),
    };
    lod.eye_motion = Some((eye, speed, velocity));
    // The occlusion by rock applied holds only near where its pass allowed
    // for, and over the rock it used: otherwise, apply that pass again
    // without it.
    if lod.last_cull.as_ref().is_some_and(|r| !r.occluded.is_empty() && !r.occlusion_holds(eye, lod)) {
        let mut last = lod.last_cull.take().expect("checked");
        last.occluded.clear();
        apply_culling(&mut commands, lod, last);
    }
    if let Some(task) = lod.cull_task.take() {
        if !task.0.is_finished() {
            lod.cull_task = Some(task);
            return;
        }
        let mut result = block_on(task.0);
        lod.cubes = std::mem::take(&mut result.cubes);
        if let Some(cells) = result.eye_cells.take() {
            lod.eye_cells = Some(cells);
        }
        // The eye went further than the pass allowed for (sped up): its
        // horizon answer may hide what is in view now.
        if eye.distance(result.eye) > result.slack {
            result.behind.clear();
        }
        if !result.occlusion_holds(eye, lod) {
            result.occluded.clear();
        }
        apply_culling(&mut commands, lod, result);
    }
    let moved = lod.cull_eye.is_none_or(|e| e.distance(eye) > EYE_SLACK);
    if !moved && !lod.cull_dirty {
        return;
    }
    lod.cull_eye = Some(eye);
    lod.cull_dirty = false;
    // The walk runs with culling off too: it also says which caves to build.
    let (split, leaves, data) = (lod.split.clone(), lod.wanted.clone(), lod.cull.clone());
    // The eye's node's buffer, when the window holds it (it nearly always
    // does): the walk starts from the open space the eye is in.
    let cell = eye.floor().as_ivec3();
    // Its spaces per cell are kept while that node stays as built (its
    // culling data the same): the flood fill and the buffer copy only when
    // the eye enters a node or it is rebuilt.
    let start = Tree { split: &split, leaves: &leaves }.leaf_at(cell).filter(|k| lod.window.owns(*k)).map(|k| {
        let built = lod.cull.get(&k).map(|c| Arc::as_ptr(&c.occlusion.spaces) as *const Space as usize);
        let cells = match &lod.eye_cells {
            Some((key, ptr, cells)) if *key == k && built == Some(*ptr) => Ok(cells.clone()),
            _ => Err((terrain.chunk_buffer(lod.window.local(k)), built.map(|p| (k, p)))),
        };
        (cells, (cell - k.min()).as_uvec3())
    });
    // Enough for the pass and a few frames after it at this speed.
    let ahead = lod.cull_stats.micros as f32 * 1e-6 + 4.0 * dt;
    let slack = EYE_SLACK + speed * ahead;
    // The occlusion by rock allows for the eye going on as it goes, a
    // quarter further, and a little either side; turning drops it.
    let along = velocity * ahead * 1.25;
    let margin = EYE_SLACK + 0.15 * along.length();
    let moves = (along.min(Vec3::ZERO) - margin, along.max(Vec3::ZERO) + margin);
    // The rock of the level-0 nodes drawn (not stand-ins: they draw
    // nothing), and the parts to test.
    let shown = |k: &NodeKey| lod.wanted.contains(k) && lod.resident.get(k).is_some_and(|r| r.shown);
    let rocks: Vec<(NodeKey, Arc<Rock>)> = lod.cull.iter().filter(|(k, _)| k.level == 0 && shown(k) && !lod.stand_ins.contains(*k)).filter_map(|(k, c)| c.rock.clone().map(|r| (*k, r))).collect();
    // Only parts within a cone round the view (Bevy's 45° field, 16:10,
    // reaches 38° off centre; the rest allows for turning): those outside
    // are out of view, and an untested part is never hidden, so turning
    // further only draws more for a pass.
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
    let tests: Vec<(Entity, NodeKey, u16, Arc<Blocks>)> = lod
        .parts
        .iter()
        .filter(|(k, _)| rock_known != Some(false) && lod.culling && shown(k) && in_cone(k) && !crate::dev::exp("norock"))
        .flat_map(|(k, parts)| parts.iter().filter(|p| !p.tree).filter_map(move |p| p.blocks.clone().map(|b| (p.entity, *k, p.space, b))))
        .collect();
    let mut cubes = std::mem::take(&mut lod.cubes);
    lod.cull_task = Some(CullTask(AsyncComputeTaskPool::get().spawn(async move {
        span!("cull pass");
        let started = std::time::Instant::now();
        let tree = Tree { split: &split, leaves: &leaves };
        let (start, eye_cells) = match start {
            Some((Ok(cells), cell)) => (Some(cells.space_at(cell)), None),
            Some((Err((buffer, key)), cell)) => {
                let cells = Arc::new(EyeCells::of_buffer(&buffer));
                (Some(cells.space_at(cell)), key.map(|(k, p)| (k, p, cells)))
            }
            None => (None, None),
        };
        let space = start.flatten();
        // An eye that may be in rock sees the far walls of any cave, joined
        // or not: the walk and the horizon hide nothing then. (What to
        // build still follows the walk.)
        let eye_open = eye_known.unwrap_or_else(|| surely_open(&tree, &data, eye_box.0, eye_box.1));
        let reached = if eye_open { cave_walk(eye, &tree, &data, space) } else { None };
        let built = built_walk(eye, &tree, &data, space);
        let frontier = built.map(|b| cave_frontier(&b, &data));
        let sky = sky_spaces(&tree, &data);
        let behind = if eye_open { horizon_hidden(eye, &tree, &data, slack) } else { HashSet::default() };
        let occluded = {
            span!("cull: rock");
            let used = rocks.iter().map(|(k, r)| (*k, Arc::as_ptr(r) as usize)).collect();
            let map = RockMap::new(rocks);
            // On a few threads, each with its own cube, the parts split by
            // node (nearby parts share the cube's pixels).
            // Parts the walk or the horizon already hide need no test.
            let mut tests = tests;
            if !rock_known.unwrap_or_else(|| surely_open(&tree, &data, rock_box.0, rock_box.1)) {
                tests.clear();
            }
            tests.retain(|(_, k, space, _)| !behind.contains(k) && reached.as_ref().is_none_or(|r| r.sees(*k, *space)));
            tests.sort_by_key(|(_, k, _, _)| (k.level, k.index.x, k.index.z, k.index.y));
            let per = tests.len().div_ceil(ROCK_THREADS).max(1);
            let map = &map;
            // On the pool (a thread per pass cost a thread and an allocator
            // heap a frame), each in the memory of an earlier pass's cube.
            let jobs: Vec<_> = tests.chunks(per).zip(cubes.drain(..).chain(std::iter::repeat_with(CubeMemory::default))).collect();
            let done: Vec<(Vec<Entity>, CubeMemory)> = AsyncComputeTaskPool::get().scope(|scope| {
                for (chunk, memory) in jobs {
                    scope.spawn(async move {
                        let mut cube = DepthCube::reusing(eye, moves, map, memory);
                        let hidden = chunk.iter().filter(|(_, k, _, b)| cube.hides_part(*k, b)).map(|(e, ..)| *e).collect::<Vec<_>>();
                        (hidden, cube.memory())
                    });
                }
            });
            let mut hidden = HashSet::default();
            for (h, memory) in done {
                hidden.extend(h);
                cubes.push(memory);
            }
            (hidden, used)
        };
        CullResult { eye, slack, reached, frontier, sky, behind, occluded: occluded.0, moves, rocks: occluded.1, cubes, eye_cells, micros: started.elapsed().as_micros() }
    })));
}

fn apply_culling(commands: &mut Commands, lod: &mut TerrainLod, result: CullResult) {
    // The caves the walk reached, and round them, stay or get built.
    if let Some(frontier) = result.frontier.clone() {
        let until = std::time::Instant::now() + std::time::Duration::from_secs_f32(HOT_SECS);
        for &key in &frontier {
            lod.hot.insert(key, until);
        }
        lod.frontier = frontier;
    }
    let (mut hidden, mut dark, mut by_caves, mut by_horizon, mut by_rock) = (HashSet::default(), HashSet::default(), 0, 0, 0);
    let (mut triangles, mut hidden_triangles) = (0, 0);
    for (&key, r) in &lod.resident {
        if r.entity.is_none() || !r.shown {
            continue;
        }
        let behind = lod.culling && lod.wanted.contains(&key) && result.behind.contains(&key);
        for part in lod.parts.get(&key).into_iter().flatten() {
            triangles += part.triangles;
            if !lod.culling || !lod.wanted.contains(&key) {
                continue;
            }
            let cave = result.reached.as_ref().is_some_and(|r| !r.sees(key, part.space));
            let rock = result.occluded.contains(&part.entity);
            by_caves += cave as usize;
            by_horizon += behind as usize;
            by_rock += rock as usize;
            if cave || behind || rock {
                hidden.insert(part.entity);
                hidden_triangles += part.triangles;
                // Closed in rock: no shadow either.
                if part.space != NO_SPACE && !result.sky.contains(&(key, part.space)) {
                    dark.insert(part.entity);
                }
            }
        }
    }
    lod.stats.cull_changes += (hidden.symmetric_difference(&lod.culled).count() + dark.symmetric_difference(&lod.dark).count()) as u32;
    for &e in hidden.difference(&lod.culled) {
        commands.entity(e).try_insert(RenderLayers::layer(CULLED_LAYER));
    }
    for &e in lod.culled.difference(&hidden) {
        commands.entity(e).try_remove::<RenderLayers>();
    }
    for &e in dark.difference(&lod.dark) {
        commands.entity(e).try_insert(Visibility::Hidden);
    }
    for &e in lod.dark.difference(&dark) {
        commands.entity(e).try_insert(Visibility::Inherited);
    }
    lod.dark = dark;
    lod.cull_stats = CullStats { hidden: hidden.len(), by_caves, by_horizon, by_rock, triangles, hidden_triangles, micros: result.micros };
    lod.culled = hidden;
    lod.last_cull = Some(result);
}

#[cfg(test)]
mod tests {
    use super::*;
    use atlas_world::occlusion::CullData;

    /// The old way: each part cut out of the whole on its own.
    fn split_reference(surface: &Surface, key: &[(u16, u8)], keys: &[(u16, u8)]) -> Vec<Surface> {
        let tris = surface.indices.as_chunks::<3>().0;
        keys.iter()
            .map(|k| {
                let mut part = Surface::default();
                let mut remap = vec![u32::MAX; surface.positions.len()];
                for (t, tri) in tris.iter().enumerate() {
                    if key[t] != *k {
                        continue;
                    }
                    for &v in tri {
                        let v = v as usize;
                        if remap[v] == u32::MAX {
                            remap[v] = part.positions.len() as u32;
                            part.positions.push(surface.positions[v]);
                            part.normals.push(surface.normals[v]);
                            part.weights.push(surface.weights[v]);
                        }
                        part.indices.push(remap[v]);
                    }
                }
                part
            })
            .collect()
    }

    #[test]
    fn splitting_by_space_and_piece_keeps_every_triangle_as_it_was() {
        // A node with caves under a slope: many spaces and pieces.
        let gen = WorldGen::default();
        let key = NodeKey { level: 0, index: IVec3::new(-13, 0, -4) };
        let buffer = node_buffer(key, &gen, &Overlay::default(), &BoundsCache::default()).expect("a node with a surface");
        let surface = flying_edges::mesh_chunk(&buffer);
        let (_, spaces) = CullData::labelled(key, &buffer, &surface);
        let parts = split_by_space(surface.clone(), &spaces, &vec![0; spaces.len()], true);
        assert!(parts.len() > 10, "{} parts", parts.len());
        assert!(parts.iter().all(|(_, mask, _)| *mask == 0));
        assert_eq!(parts.iter().map(|(_, _, p)| p.indices.len()).sum::<usize>(), surface.indices.len());
        // Against cutting each part out alone, with the same keys.
        let tris = surface.indices.as_chunks::<3>().0;
        let mut count: HashMap<u16, usize> = HashMap::default();
        for &s in &spaces {
            *count.entry(s).or_default() += 1;
        }
        let part_of = |s: u16| if s != NO_SPACE && count[&s] >= PART_MIN { s } else { NO_SPACE };
        let per = CHUNK / PIECE;
        let mut keys_of: Vec<(u16, u8)> = tris
            .iter()
            .enumerate()
            .map(|(t, tri)| {
                let m = (surface.positions[tri[0] as usize] + surface.positions[tri[1] as usize] + surface.positions[tri[2] as usize]) / 3.0;
                let c = (m / PIECE as f32).floor().as_uvec3().min(UVec3::splat(per as u32 - 1));
                (part_of(spaces[t]), (c.x + per as u32 * (c.y + per as u32 * c.z)) as u8)
            })
            .collect();
        let mut pieces: HashMap<(u16, u8), usize> = HashMap::default();
        for k in &keys_of {
            *pieces.entry(*k).or_default() += 1;
        }
        for k in &mut keys_of {
            if pieces[k] < PIECE_MIN {
                k.1 = u8::MAX;
            }
        }
        let mut keys: Vec<(u16, u8)> = keys_of.iter().copied().collect::<HashSet<_>>().into_iter().collect();
        keys.sort();
        let reference = split_reference(&surface, &keys_of, &keys);
        assert_eq!(parts.len(), reference.len());
        for ((space, _, part), (k, want)) in parts.iter().zip(keys.iter().zip(&reference)) {
            assert_eq!(*space, k.0);
            assert_eq!(part.indices, want.indices);
            assert_eq!(part.positions, want.positions);
            assert_eq!(part.normals, want.normals);
            assert_eq!(part.weights, want.weights);
        }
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
    fn patches_go_apart_by_face() {
        let gen = WorldGen::default();
        let key = NodeKey { level: 0, index: IVec3::new(-13, 0, -4) };
        let (edits, cache) = (Overlay::default(), BoundsCache::default());
        let buffer = node_buffer(key, &gen, &edits, &cache).expect("a node with a surface");
        let mut surface = flying_edges::mesh_chunk(&buffer);
        let mut seams = vec![0u8; surface.triangle_count()];
        let mut per_face = [0; 6];
        for face in 0..6 {
            let coarse = coarser_samples(key, face, &gen, &edits, &cache, &buffer).expect("no bounds known");
            per_face[face] = add_patch(&mut surface, &buffer, face, &coarse);
            seams.extend(std::iter::repeat_n(Seam::patch(face), per_face[face]));
        }
        assert!(per_face.iter().any(|&n| n > 0), "the coarser samples cut the faces somewhere");
        let (_, spaces) = CullData::labelled(key, &buffer, &surface);
        let parts = split_by_space(surface, &spaces, &seams, true);
        for face in 0..6 {
            let mine: Vec<_> = parts.iter().filter(|(_, seam, _)| Seam::patch_face(*seam) == Some(face)).collect();
            assert_eq!(mine.len(), (per_face[face] > 0) as usize, "face {face}");
            assert!(mine.iter().all(|(space, seam, p)| *space == NO_SPACE && *seam == Seam::patch(face) && p.triangle_count() == per_face[face]));
        }
        // Patches show only toward a drawn coarser node; skirts only where
        // no face is closed.
        assert!(Seam::needed(Seam::patch(3), 0, 1 << 3) && !Seam::needed(Seam::patch(3), 0xff, 1 << 2));
        assert!(Seam::needed(0b101, 0b001, 0) && !Seam::needed(0b101, 0b101, 0));
    }

    #[test]
    fn skirts_go_apart_by_face_and_leave_the_ground_as_it_was() {
        let gen = WorldGen::default();
        let key = NodeKey { level: 0, index: IVec3::new(-13, 0, -4) };
        let buffer = node_buffer(key, &gen, &Overlay::default(), &BoundsCache::default()).expect("a node with a surface");
        let ground = flying_edges::mesh_chunk(&buffer);
        let mut skirted = ground.clone();
        let hung_by = add_skirts(&mut skirted, &buffer, atlas_mesh::skirt::ALL_FACES);
        assert!(!hung_by.is_empty());
        let (_, spaces) = CullData::labelled(key, &buffer, &skirted);
        let mut skirts = vec![0u8; ground.triangle_count()];
        skirts.extend(&hung_by);
        let parts = split_by_space(skirted.clone(), &spaces, &skirts, true);
        assert_eq!(parts.iter().map(|(_, _, p)| p.indices.len()).sum::<usize>(), skirted.indices.len());
        // Skirt parts: no space, at most one per face, each hanging by its
        // first face (and maybe others, by the node's edges).
        let skirt_parts: Vec<_> = parts.iter().filter(|(_, mask, _)| *mask != 0).collect();
        assert!(!skirt_parts.is_empty() && skirt_parts.len() <= 6);
        let mut firsts: Vec<u32> = skirt_parts.iter().map(|(_, mask, _)| mask.trailing_zeros()).collect();
        firsts.dedup();
        assert_eq!(firsts.len(), skirt_parts.len());
        assert!(skirt_parts.iter().all(|(space, _, _)| *space == NO_SPACE));
        assert_eq!(skirt_parts.iter().map(|(_, _, p)| p.triangle_count()).sum::<usize>(), hung_by.len());
        // The ground parts are those of the ground alone.
        let ground_spaces = &spaces[..ground.triangle_count()];
        let alone = split_by_space(ground.clone(), ground_spaces, &vec![0; ground_spaces.len()], true);
        let with: Vec<_> = parts.iter().filter(|(_, mask, _)| *mask == 0).collect();
        assert_eq!(with.len(), alone.len());
        for ((s1, _, a), (s2, _, b)) in with.iter().copied().zip(&alone) {
            assert_eq!(s1, s2);
            assert_eq!(a.indices, b.indices);
            assert_eq!(a.positions, b.positions);
        }
    }
}
