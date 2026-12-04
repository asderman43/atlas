//! Streams terrain LOD nodes around the camera (`world/lod.rs` picks them):
//! builds wanted nodes on the async pool, nearest first, and swaps them in
//! without holes. The window's own chunks are built at startup and remeshed
//! on edits; everything else comes and goes as the camera moves.

use bevy::{
    pbr::NotShadowCaster,
    platform::collections::{HashMap, HashSet},
    prelude::*,
    tasks::{block_on, AsyncComputeTaskPool, ComputeTaskPool, Task},
};

use super::{
    isosurface::{gpu::GpuMesher, MeshOptions, Surface, VoxelBuffer},
    render::terrain_material::TerrainMaterial,
    world::{
        generator::WorldGen,
        edits::{EditStore, Overlay},
        lod::{node_buffer, node_surface, select, swap, BoundsCache, NodeKey, Resident, Window},
        terrain::{Terrain, CHUNK},
    },
};

/// Nodes being built at once.
const IN_FLIGHT: usize = 16;

/// Nodes at this level and coarser cast no shadow: they're past the
/// shadow cascades anyway.
const SHADOW_LEVELS: u8 = 3;

/// The node a terrain mesh entity draws.
#[derive(Component, Clone, Copy, Debug)]
pub struct Chunk(pub NodeKey);

/// What a node's build needs from the main thread.
enum Source {
    /// The window's own chunk: its buffer, copied out.
    Window(VoxelBuffer),
    /// Anywhere else: the generator, and the edits in reach (level 0).
    Generated(Overlay),
}

/// The terrain's LOD state.
#[derive(Resource)]
pub struct TerrainLod {
    pub gen: WorldGen,
    pub window: Window,
    pub material: Handle<TerrainMaterial>,
    split: HashSet<NodeKey>,
    wanted: HashSet<NodeKey>,
    resident: HashMap<NodeKey, Resident>,
    pending: HashMap<NodeKey, Task<Option<Mesh>>>,
    bounds: BoundsCache,
    /// Built with old settings (the snap): rebuilt, then replaced in place.
    stale: HashSet<NodeKey>,
}

impl TerrainLod {
    pub fn new(gen: WorldGen, window: Window, material: Handle<TerrainMaterial>) -> Self {
        TerrainLod {
            gen,
            window,
            material,
            split: HashSet::default(),
            wanted: HashSet::default(),
            resident: HashMap::default(),
            pending: HashMap::default(),
            bounds: BoundsCache::default(),
            stale: HashSet::default(),
        }
    }

    /// Nodes drawn (with a mesh), and being built.
    pub fn counts(&self) -> (usize, usize) {
        (self.resident.values().filter(|r| r.entity.is_some() && r.shown).count(), self.pending.len())
    }

    pub fn is_resident(&self, key: NodeKey) -> bool {
        self.resident.contains_key(&key)
    }

    fn source(&self, key: NodeKey, terrain: &Terrain, edits: &EditStore) -> Source {
        if self.window.owns(key) {
            Source::Window(terrain.chunk_buffer(self.window.local(key)))
        } else {
            Source::Generated(edits_for(key, edits))
        }
    }

    /// The node's buffer, on this thread; `None` if it is all one side.
    pub fn buffer(&self, key: NodeKey, terrain: &Terrain, edits: &EditStore) -> Option<VoxelBuffer> {
        build_buffer(key, &self.gen, self.source(key, terrain, edits), &self.bounds)
    }

    /// Moves the window. The chunks it owned and now owns have the same
    /// samples either way (the window is the generator plus the edits), so
    /// they stay drawn; only their skirts change, so they rebuild in the
    /// background.
    pub fn set_window(&mut self, window: Window) {
        let (old, new) = (self.window, window);
        self.window = window;
        let keys: Vec<NodeKey> = self.resident.keys().filter(|k| old.owns(**k) || new.owns(**k)).copied().collect();
        self.stale.extend(keys);
    }

    /// Marks the coarse nodes whose buffers read the world samples
    /// `min..=max` for a rebuild in the background (level 0 remeshes at
    /// once: [`remesh_now`]).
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
        self.stale.extend(keys);
    }

    /// Finishes a node's mesh: skirts, then the Bevy mesh.
    pub fn finish(&self, key: NodeKey, buffer: &VoxelBuffer, surface: Surface) -> Option<Mesh> {
        let mut surface = surface;
        crate::voxel_terrain::isosurface::skirt::add_skirts(&mut surface, buffer, self.window.skirt_faces(key));
        (!surface.is_empty()).then(|| surface.into_mesh())
    }

    /// Marks every resident node for a rebuild, and drops the builds in
    /// flight: the edits changed everywhere (a save was loaded).
    pub fn rebuild_all(&mut self) {
        self.pending.clear();
        let keys: Vec<NodeKey> = self.resident.keys().copied().collect();
        self.stale.extend(keys);
    }

    /// Marks every resident node but the window's for a rebuild.
    pub fn rebuild_generated(&mut self) {
        let keys: Vec<NodeKey> = self.resident.keys().filter(|k| !self.window.owns(**k)).copied().collect();
        self.stale.extend(keys);
    }

    /// Drops a build in flight: its inputs changed.
    pub fn cancel(&mut self, key: NodeKey) {
        self.pending.remove(&key);
    }

    /// Puts a built node in place: a new node is spawned hidden (the swap
    /// shows it); a rebuilt one keeps its visibility.
    pub fn install(&mut self, commands: &mut Commands, meshes: &mut Assets<Mesh>, handles: &Query<&Mesh3d>, key: NodeKey, mesh: Option<Mesh>) {
        self.stale.remove(&key);
        let shown = self.resident.get(&key).is_some_and(|r| r.shown);
        let old = self.resident.get(&key).and_then(|r| r.entity);
        let entity = match (old, mesh) {
            (Some(e), Some(mesh)) => {
                if let Ok(Mesh3d(h)) = handles.get(e) {
                    meshes.remove(h.id());
                }
                commands.entity(e).insert(Mesh3d(meshes.add(mesh)));
                Some(e)
            }
            (Some(e), None) => {
                despawn(commands, meshes, handles, e);
                None
            }
            (None, Some(mesh)) => {
                let mut e = commands.spawn((
                    Name::new(format!("Terrain L{} {}", key.level, key.index)),
                    Chunk(key),
                    Mesh3d(meshes.add(mesh)),
                    MeshMaterial3d(self.material.clone()),
                    key.transform(),
                    if shown { Visibility::Inherited } else { Visibility::Hidden },
                ));
                if key.level >= SHADOW_LEVELS {
                    e.insert(NotShadowCaster);
                }
                Some(e.id())
            }
            (None, None) => None,
        };
        self.resident.insert(key, Resident { entity, shown });
    }

    /// Builds the selection around `camera` at once, on every core: the
    /// first frame shows the whole world.
    #[allow(clippy::too_many_arguments)]
    pub fn build_now(
        &mut self,
        commands: &mut Commands,
        meshes: &mut Assets<Mesh>,
        handles: &Query<&Mesh3d>,
        terrain: &Terrain,
        edits: &EditStore,
        camera: Vec3,
        snap: u32,
    ) {
        let selection = select(camera, self.window, &self.split);
        // Bottom-up, so the sky over a column finds its bounds cached.
        let mut keys = selection.leaves.clone();
        keys.sort_by_key(|k| k.index.y);
        let jobs: Vec<(NodeKey, Source)> = keys.iter().map(|&k| (k, self.source(k, terrain, edits))).collect();
        let (gen, cache, window) = (&self.gen, &self.bounds, self.window);
        let built = ComputeTaskPool::get().scope(|scope| {
            for (key, source) in jobs {
                scope.spawn(async move { (key, build_mesh(key, gen, source, cache, window.skirt_faces(key), snap)) });
            }
        });
        for (key, mesh) in built {
            self.install(commands, meshes, handles, key, mesh);
        }
        self.split = selection.split;
        self.wanted = selection.leaves.into_iter().collect();
        for r in self.resident.values_mut() {
            r.shown = true;
        }
        for r in self.resident.values() {
            if let Some(e) = r.entity {
                commands.entity(e).insert(Visibility::Inherited);
            }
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

fn build_buffer(key: NodeKey, gen: &WorldGen, source: Source, cache: &BoundsCache) -> Option<VoxelBuffer> {
    match source {
        Source::Window(buffer) => Some(buffer),
        Source::Generated(edits) => node_buffer(key, gen, &edits, cache),
    }
}

fn build_mesh(key: NodeKey, gen: &WorldGen, source: Source, cache: &BoundsCache, faces: u8, snap: u32) -> Option<Mesh> {
    let buffer = build_buffer(key, gen, source, cache)?;
    node_surface(&buffer, faces, snap).map(Surface::into_mesh)
}

/// Each frame: select around the camera, collect finished builds, start new
/// ones nearest first, and swap.
#[allow(clippy::too_many_arguments)]
pub fn stream_terrain(
    mut commands: Commands,
    mut lod: ResMut<TerrainLod>,
    terrain: Res<Terrain>,
    edits: Res<EditStore>,
    settings: Res<crate::voxel_terrain::demo::TerrainSettings>,
    camera: Query<&GlobalTransform, With<Camera3d>>,
    mut meshes: ResMut<Assets<Mesh>>,
    handles: Query<&Mesh3d>,
) {
    let Ok(camera) = camera.single() else { return };
    let eye = camera.translation();
    let lod = &mut *lod;

    let selection = select(eye, lod.window, &lod.split);
    lod.split = selection.split;
    lod.wanted = selection.leaves.into_iter().collect();
    let wanted = &lod.wanted;
    lod.pending.retain(|k, _| wanted.contains(k));

    let done: Vec<NodeKey> = lod.pending.iter().filter(|(_, t)| t.is_finished()).map(|(k, _)| *k).collect();
    for key in done {
        let task = lod.pending.remove(&key).unwrap();
        let mesh = block_on(task);
        lod.install(&mut commands, &mut meshes, &handles, key, mesh);
    }

    if lod.pending.len() < IN_FLIGHT {
        let todo: Vec<NodeKey> = lod
            .wanted
            .iter()
            .filter(|k| (!lod.resident.contains_key(*k) || lod.stale.contains(*k)) && !lod.pending.contains_key(*k))
            .copied()
            .collect();
        // Known sky or bedrock needs no build.
        let (empty, mut todo): (Vec<NodeKey>, Vec<NodeKey>) =
            todo.into_iter().partition(|k| !lod.window.owns(*k) && lod.bounds.known_empty(*k) && edits_for(*k, &edits).is_empty());
        for key in empty {
            lod.install(&mut commands, &mut meshes, &handles, key, None);
        }
        todo.sort_by(|a, b| a.distance(eye).total_cmp(&b.distance(eye)).then(a.index.y.cmp(&b.index.y)));
        let pool = AsyncComputeTaskPool::get();
        for key in todo.into_iter().take(IN_FLIGHT - lod.pending.len()) {
            let source = lod.source(key, &terrain, &edits);
            let (gen, cache) = (lod.gen.clone(), lod.bounds.clone());
            let faces = lod.window.skirt_faces(key);
            let snap = settings.snap;
            lod.pending.insert(key, pool.spawn(async move { build_mesh(key, &gen, source, &cache, faces, snap) }));
        }
    }

    let (retire, shown) = swap(&lod.wanted, &lod.resident);
    for key in retire {
        if let Some(Resident { entity: Some(e), .. }) = lod.resident.remove(&key) {
            despawn(&mut commands, &mut meshes, &handles, e);
        }
        lod.stale.remove(&key);
    }
    for (key, show) in shown {
        let r = lod.resident.get_mut(&key).unwrap();
        if r.shown != show {
            r.shown = show;
            if let Some(e) = r.entity {
                commands.entity(e).insert(if show { Visibility::Inherited } else { Visibility::Hidden });
            }
        }
    }
}

/// Remeshes level-0 nodes after an edit, on this thread: the GPU mesher for
/// a few, the CPU's threads for many.
#[allow(clippy::too_many_arguments)]
pub fn remesh_now(
    lod: &mut TerrainLod,
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    handles: &Query<&Mesh3d>,
    terrain: &Terrain,
    edits: &EditStore,
    keys: Vec<NodeKey>,
    snap: u32,
    gpu: Option<&GpuMesher>,
) {
    let keys: Vec<NodeKey> = keys
        .into_iter()
        .filter(|k| {
            lod.cancel(*k);
            lod.is_resident(*k)
        })
        .collect();
    let options = MeshOptions::chunk(CHUNK, snap);
    let built: Vec<(NodeKey, Option<Mesh>)> = match gpu {
        Some(gpu) => keys
            .iter()
            .map(|&k| (k, lod.buffer(k, terrain, edits).and_then(|b| lod.finish(k, &b, gpu.mesh_or_cpu(&b, &options)))))
            .collect(),
        None => {
            let jobs: Vec<(NodeKey, Source)> = keys.iter().map(|&k| (k, lod.source(k, terrain, edits))).collect();
            let (gen, cache, window) = (&lod.gen, &lod.bounds, lod.window);
            ComputeTaskPool::get().scope(|scope| {
                for (key, source) in jobs {
                    scope.spawn(async move { (key, build_mesh(key, gen, source, cache, window.skirt_faces(key), snap)) });
                }
            })
        }
    };
    for (key, mesh) in built {
        lod.install(commands, meshes, handles, key, mesh);
    }
}

