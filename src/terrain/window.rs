//! The editable window following the camera, and remeshing what edits touch.

use crate::render::MainCamera;
use std::collections::HashSet;

use bevy::prelude::*;
use bevy::tasks::{block_on, futures_lite::future::poll_once, AsyncComputeTaskPool, Task};

use std::sync::Arc;

use atlas_world::{edits::EditStore, generator::WorldGen, lod::{NodeKey, Window as LodWindow}, regions::{encode_jobs, Blob, ChunkJob, ChunkSaves, ChunkSource}, terrain::Terrain};
use crate::terrain::stream::TerrainLod;

/// Chunks in the dense window: editable, always full detail.
pub const WORLD_CHUNKS: UVec3 = atlas_world::generator::WINDOW_CHUNKS;

/// Level-0 nodes an edit touched.
#[derive(Resource, Default)]
pub(crate) struct DirtyChunks(pub(crate) HashSet<NodeKey>);

/// The window at world chunk `origin`: the generator, and the edits over it.
pub fn build_window(gen: &WorldGen, edits: &EditStore, origin: IVec3, threads: Option<usize>) -> Terrain {
    crate::dev::span!("window build");
    let mut terrain = Terrain::new_at(WORLD_CHUNKS, origin);
    match threads {
        Some(n) => gen.generate_on(&mut terrain, n),
        None => gen.generate(&mut terrain),
    }
    edits.apply(&mut terrain);
    terrain
}

/// The window moved to world chunk `origin` from where `old` is, on a few threads: what both hold
/// is copied.
fn move_window(gen: &WorldGen, edits: &EditStore, old: &Terrain, origin: IVec3) -> Terrain {
    crate::dev::span!("window move");
    let mut terrain = Terrain::new_at(WORLD_CHUNKS, origin);
    gen.generate_moved(&mut terrain, old, MOVE_THREADS);
    edits.apply(&mut terrain);
    terrain
}

/// Threads a window move generates on, while playing: the async pool's
/// node builds hold most cores already.
const MOVE_THREADS: usize = 3;

/// A window being built in the background.
pub(crate) struct PendingMove {
    pub(crate) window: LodWindow,
    pub(crate) task: Task<Terrain>,
    /// Edit boxes (world samples) made in the old window meanwhile: the new
    /// one was generated before them.
    pub(crate) edited: Vec<(IVec3, IVec3)>,
    /// A loaded save's window ([`load_on_key`]): every terrain node rebuilds.
    pub(crate) load: bool,
}

/// The window move in flight, if any: one at a time.
#[derive(Resource, Default)]
pub(crate) struct WindowMove(pub(crate) Option<PendingMove>);

/// Chunks the window left, being compressed for the next save
/// (`regions::ChunkSaves::keep_ready`): each with the world and edit stamp
/// it was taken at.
#[derive(Resource, Default)]
pub(crate) struct LeftChunks(Vec<Task<(u64, u64, Vec<(IVec3, Arc<Blob>)>)>>);

/// Compresses the chunks the old window held and the new one doesn't, on
/// the async pool, from the old window itself (as Minecraft writes chunks
/// out as they unload): a save then has only to write them. Skips loaded
/// chunks not edited since (the save writes their loaded blob), chunks a
/// slot holds as they are, and chunks compressed ahead already.
fn compress_left(old: Terrain, new: LodWindow, gen: &WorldGen, edits: &EditStore, saves: &ChunkSaves, left: &mut LeftChunks) {
    let o = old.origin_chunk();
    let session = edits.chunks();
    let mut jobs = Vec::new();
    let n = old.chunks();
    for local in (0..n.z).flat_map(|z| (0..n.y).flat_map(move |y| (0..n.x).map(move |x| UVec3::new(x, y, z)))) {
        let c = o + local.as_ivec3();
        if new.owns(NodeKey { level: 0, index: c }) {
            continue;
        }
        let unedited = !session.contains(&c);
        // A slot holding it as it is now won't write it again.
        let saved = !edits.changed(c) && saves.synced.iter().flatten().any(|s| s.contains(&c));
        if saved || (unedited && edits.saved().get(c).is_some()) || saves.ready(c, edits).is_some() {
            continue;
        }
        jobs.push((c, local, !unedited || edits.saved().edited(c)));
    }
    if jobs.is_empty() {
        return;
    }
    let (world, stamp) = (saves.world, edits.stamp());
    // The edit masks need the store only for edited chunks.
    let edits = jobs.iter().any(|j| j.2).then(|| edits.clone()).unwrap_or_default();
    let gen = gen.clone();
    left.0.push(AsyncComputeTaskPool::get().spawn(async move {
        crate::dev::span!("compress left chunks");
        let jobs = jobs.into_iter().map(|(chunk, local, edited)| ChunkJob { chunk, source: ChunkSource::Window(local), edited }).collect();
        (world, stamp, encode_jobs(&gen, &edits, Some(&old), jobs, 1))
    }));
}

/// Keeps the chunks [`compress_left`] has compressed.
pub(crate) fn keep_left_chunks(mut left: ResMut<LeftChunks>, mut saves: ResMut<ChunkSaves>) {
    left.0.retain_mut(|task| match block_on(poll_once(task)) {
        Some((world, stamp, blobs)) => {
            saves.keep_ready(world, stamp, blobs);
            false
        }
        None => true,
    });
}

/// Moves the window when the camera's focus strays from it
/// ([`LodWindow::follow`]). The new window (generator and edits) is built
/// on the async pool from a copy of the edits; meanwhile the old window
/// keeps taking edits, laid over the new one at the swap. Terrain chunks
/// are drawn the same either way (window or not, they are the generator
/// plus the edits), and stay as built ([TerrainLod::set_window]).
pub(crate) fn follow_camera_with_window(
    mut pending: ResMut<WindowMove>,
    camera: Query<&Transform, MainCamera>,
    mut lod: ResMut<TerrainLod>,
    edits: Res<EditStore>,
    mut terrain: ResMut<Terrain>,
    saves: Res<ChunkSaves>,
    mut left: ResMut<LeftChunks>,
    culling: Res<crate::visibility::Culling>,
) {
    let Some(mut job) = pending.0.take() else {
        let Ok(transform) = camera.single() else { return };
        // The noclip camera flies high: the window keeps to the ground under
        // it (it holds what can be edited), and follows
        // the eye down only underground.
        let eye = culling.eye_for(transform.translation);
        let shape = lod.gen.shape(eye.x, eye.z);
        let focus = Vec3::new(eye.x, eye.y.min(shape.height + 8.0), eye.z);
        let Some(window) = lod.window.follow(focus, Some(shape.height)) else { return };
        // (A clone shares the samples until one of the two is written.)
        let (gen, edits, old) = (lod.gen.clone(), edits.clone(), terrain.clone());
        let task = AsyncComputeTaskPool::get().spawn(async move { move_window(&gen, &edits, &old, window.origin) });
        crate::dev::record::event("window", || format!("move to chunk {} started", window.origin));
        pending.0 = Some(PendingMove { window, task, edited: Vec::new(), load: false });
        return;
    };
    let Some(mut build) = block_on(poll_once(&mut job.task)) else {
        pending.0 = Some(job);
        return;
    };
    let t = std::time::Instant::now();
    // The edits made since it was generated.
    if !job.edited.is_empty() {
        edits.apply(&mut build);
    }
    lod.set_window(job.window);
    if job.load {
        lod.rebuild_all();
    }
    let old = std::mem::replace(&mut *terrain, build);
    // A load's old window is another world's.
    if !job.load {
        compress_left(old, job.window, &lod.gen, &edits, &saves, &mut left);
    }
    lod.stats.window_ms += t.elapsed().as_secs_f32() * 1000.0;
    info!("window moved to chunk {} (swap {:?})", job.window.origin, t.elapsed());
    crate::dev::record::event("window", || format!("swapped to chunk {} in {:.2} ms{}", job.window.origin, t.elapsed().as_secs_f64() * 1000.0, if job.load { " (load)" } else { "" }));
}

/// Puts finished edit remeshes in place, then starts the dirty chunks'
/// once none are in flight: while digging, each remesh takes everything
/// dug since the last one started, and the frame never waits for a mesh.
#[allow(clippy::too_many_arguments)]
pub(crate) fn remesh_dirty_chunks(
    mut commands: Commands,
    mut dirty: ResMut<DirtyChunks>,
    mut lod: ResMut<TerrainLod>,
    mut culling: ResMut<crate::visibility::Culling>,
    terrain: Res<Terrain>,
    edits: Res<EditStore>,
    mut meshes: ResMut<Assets<Mesh>>,
    handles: Query<&Mesh3d>,
) {
    lod.finish_remeshes(&mut commands, &mut meshes, &handles, &mut culling);
    lod.note_remeshes(dirty.0.iter().copied());
    if dirty.0.is_empty() || lod.remeshing() {
        return;
    }
    lod.remesh(&terrain, &edits, dirty.0.drain());
}
