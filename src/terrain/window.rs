//! The editable window following the camera, and remeshing what edits touch.

use crate::render::MainCamera;
use std::collections::HashSet;

use bevy::prelude::*;
use bevy::tasks::{block_on, futures_lite::future::poll_once, AsyncComputeTaskPool, Task};

use atlas_world::{edits::EditStore, generator::WorldGen, lod::{NodeKey, Window as LodWindow}, terrain::Terrain};
use crate::terrain::stream::TerrainLod;

/// Chunks in the dense window: editable, always full detail.
pub const WORLD_CHUNKS: UVec3 = atlas_world::generator::WINDOW_CHUNKS;

/// Level-0 nodes an edit touched.
#[derive(Resource, Default)]
pub(crate) struct DirtyChunks(pub(crate) HashSet<NodeKey>);

/// The window at world chunk `origin`: the generator, and the edits over it.
pub fn build_window(gen: &WorldGen, edits: &EditStore, origin: IVec3, threads: Option<usize>) -> Terrain {
    let mut terrain = Terrain::new_at(WORLD_CHUNKS, origin);
    match threads {
        Some(n) => gen.generate_on(&mut terrain, n),
        None => gen.generate(&mut terrain),
    }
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

/// Moves the window when the camera's focus strays from it
/// ([`LodWindow::follow`]). The new window (generator and edits) is built
/// on the async pool from a copy of the edits; meanwhile the old window
/// keeps taking edits, laid over the new one at the swap. Terrain chunks
/// are drawn the same either way (window or not, they are the generator
/// plus the edits); only their skirts change, in the background.
pub(crate) fn follow_camera_with_window(
    mut pending: ResMut<WindowMove>,
    camera: Query<&Transform, MainCamera>,
    mut lod: ResMut<TerrainLod>,
    edits: Res<EditStore>,
    mut terrain: ResMut<Terrain>,
) {
    let Some(mut job) = pending.0.take() else {
        let Ok(transform) = camera.single() else { return };
        // The noclip camera flies high: the window keeps to the ground under
        // it (it holds what can be edited), and follows
        // the eye down only underground.
        let eye = transform.translation;
        let shape = lod.gen.shape(eye.x, eye.z);
        let focus = Vec3::new(eye.x, eye.y.min(shape.height + 8.0), eye.z);
        let Some(window) = lod.window.follow(focus, Some(shape.height)) else { return };
        let (gen, edits) = (lod.gen.clone(), edits.clone());
        let task = AsyncComputeTaskPool::get().spawn(async move {
            build_window(&gen, &edits, window.origin, Some(MOVE_THREADS))
        });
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
    *terrain = build;
    lod.stats.window_ms += t.elapsed().as_secs_f32() * 1000.0;
    info!("window moved to chunk {} (swap {:?})", job.window.origin, t.elapsed());
}

/// Puts finished edit remeshes in place, then starts the dirty chunks'
/// once none are in flight: while digging, each remesh takes everything
/// dug since the last one started, and the frame never waits for a mesh.
#[allow(clippy::too_many_arguments)]
pub(crate) fn remesh_dirty_chunks(
    mut commands: Commands,
    mut dirty: ResMut<DirtyChunks>,
    mut lod: ResMut<TerrainLod>,
    terrain: Res<Terrain>,
    edits: Res<EditStore>,
    mut meshes: ResMut<Assets<Mesh>>,
    handles: Query<&Mesh3d>,
) {
    lod.finish_remeshes(&mut commands, &mut meshes, &handles);
    if dirty.0.is_empty() || lod.remeshing() {
        return;
    }
    lod.remesh(&terrain, &edits, dirty.0.drain());
}
