//! Isosurface extraction: turns a buffer of voxel samples into a mesh.
//!
//! # Samples
//!
//! A [`Sample`] is a `u16`: density `0..=`[`S_MAX`] in the low byte, a
//! [`Material`] in the high byte. Density `<= ISO` is **empty**, `> ISO` is
//! **solid**. Writers should give the surface a ramp a few samples wide
//! (an SDF-like field), not a hard 0/255 step: the mesher reads sub-cell
//! position and normals from the slope.
//!
//! # Meshing
//!
//! Two meshers, picked by [`Mesher`]:
//! - [`flying_edges::mesh`] (the default) is marching cubes walked the
//!   flying-edges way: one vertex per cut grid edge, triangles from the
//!   case table. See [`flying_edges`].
//! - [`dual::mesh`] is dual marching cubes. Each cell places one vertex per
//!   surface patch: at the mass point of the edge crossings for smooth
//!   materials, at the QEF minimiser for sharp ones. Vertices are then
//!   snapped to a quarter-cell lattice. See [`dual`].
//!
//! # Using it
//!
//! Call [`extract`] directly, or push an [`ExtractionJob`] onto
//! [`IsosurfaceQueue`] and collect [`ExtractionResult`]s from
//! [`IsosurfaceResults`] after [`ExtractSet`]. Nothing here touches
//! `Assets<Mesh>` or spawns entities.

use bevy::{
    asset::RenderAssetUsages,
    prelude::*,
    render::mesh::{Indices, PrimitiveTopology},
};

pub mod buffer;
pub mod dual;
pub mod flying_edges;
pub mod gpu;
pub mod material;
pub mod qef;
pub mod skirt;
pub mod tables;
pub mod test_maps;

#[cfg(test)]
mod tests;

pub use buffer::{Sample, VoxelBuffer};
pub use dual::MeshOptions;
pub use material::{Material, CHANNELS};

/// Which mesher turns terrain buffers into surfaces.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mesher {
    /// Marching cubes, flying edges ([`flying_edges`]): vertices on grid
    /// edges, no snapping.
    #[default]
    FlyingEdges,
    /// Dual marching cubes ([`dual`]), vertices snapped to `snap` slots per
    /// cell per axis (0: off).
    Dual { snap: u32 },
}

impl Mesher {
    /// Meshes `buffer` with `options` (their `snap` replaced by this
    /// mesher's).
    pub fn mesh(self, buffer: &VoxelBuffer, options: &MeshOptions) -> Surface {
        match self {
            Mesher::FlyingEdges => flying_edges::mesh(buffer, options),
            Mesher::Dual { snap } => dual::mesh(buffer, &MeshOptions { snap, ..options.clone() }),
        }
    }

    /// Meshes a chunk buffer: the cells it owns ([`MeshOptions::chunk`]).
    pub fn mesh_chunk(self, buffer: &VoxelBuffer) -> Surface {
        self.mesh(buffer, &MeshOptions::chunk(buffer.size(), 0))
    }
}

/// Per-material blend weights, one per [`Material::channel`].
pub type Weights = [f32; CHANNELS];

/// The largest density: fully solid.
pub const S_MAX: u8 = 255;

/// The isolevel: a sample is solid when its density is `> ISO`.
///
/// Crossings are interpolated to `ISO + 0.5` ([`CROSSING`]), halfway between
/// the highest empty value and the lowest solid one, so every crossing lands
/// strictly inside its edge.
pub const ISO: u8 = 127;

/// The density crossings are interpolated to. See [`ISO`].
pub const CROSSING: f32 = ISO as f32 + 0.5;

/// Density change per sample of a well-formed surface ramp: crossing to full
/// over two samples. Generators and edit brushes use this.
pub const RAMP: f32 = 64.0;

/// A signed distance (in samples, positive inside the solid) as a density.
pub fn density_from_distance(d: f32) -> u8 {
    (CROSSING + d * RAMP).round().clamp(0.0, S_MAX as f32) as u8
}

/// One unit of work for the extractor.
#[derive(Clone, Debug)]
pub struct ExtractionJob {
    pub buffer: VoxelBuffer,
    pub options: MeshOptions,
    pub mesher: Mesher,
}

/// Identifies a queued job. Handed out by [`IsosurfaceQueue::push`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct JobId(pub u64);

/// Buffers waiting to be extracted.
#[derive(Resource, Default, Debug)]
pub struct IsosurfaceQueue {
    pending: Vec<(JobId, ExtractionJob)>,
    next_id: u64,
}

impl IsosurfaceQueue {
    pub fn push(&mut self, job: ExtractionJob) -> JobId {
        let id = JobId(self.next_id);
        self.next_id += 1;
        self.pending.push((id, job));
        id
    }

    pub fn len(&self) -> usize {
        self.pending.len()
    }

    pub fn is_empty(&self) -> bool {
        self.pending.is_empty()
    }

    pub fn take(&mut self) -> Vec<(JobId, ExtractionJob)> {
        std::mem::take(&mut self.pending)
    }
}

/// A finished extraction.
#[derive(Clone, Debug)]
pub struct ExtractionResult {
    pub id: JobId,
    pub surface: Surface,
}

/// Extracted surfaces nobody has collected yet.
#[derive(Resource, Default, Debug)]
pub struct IsosurfaceResults {
    finished: Vec<ExtractionResult>,
}

impl IsosurfaceResults {
    pub fn drain(&mut self) -> std::vec::IntoIter<ExtractionResult> {
        std::mem::take(&mut self.finished).into_iter()
    }

    pub fn len(&self) -> usize {
        self.finished.len()
    }

    pub fn is_empty(&self) -> bool {
        self.finished.is_empty()
    }
}

/// An extracted surface as raw mesh data.
///
/// `normals` and `weights` run parallel to `positions`. `weights` are the
/// per-material blend weights, one channel per [`Material::channel`], summing
/// to 1 (`terrain_mesh` packs them into two attributes).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Surface {
    pub positions: Vec<Vec3>,
    pub normals: Vec<Vec3>,
    pub weights: Vec<Weights>,
    pub indices: Vec<u32>,
}

impl Surface {
    pub fn is_empty(&self) -> bool {
        self.indices.is_empty()
    }

    pub fn triangle_count(&self) -> usize {
        self.indices.len() / 3
    }

    pub fn vertex_count(&self) -> usize {
        self.positions.len()
    }

    /// The three corners of each triangle.
    pub fn triangles(&self) -> impl Iterator<Item = [Vec3; 3]> + '_ {
        self.indices
            .as_chunks::<3>()
            .0
            .iter()
            .map(|t| t.map(|i| self.positions[i as usize]))
    }

    pub fn into_mesh(self) -> Mesh {
        self.into_mesh_for(RenderAssetUsages::MAIN_WORLD | RenderAssetUsages::RENDER_WORLD)
    }

    fn into_mesh_for(self, usage: RenderAssetUsages) -> Mesh {
        Mesh::new(PrimitiveTopology::TriangleList, usage)
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, self.positions)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, self.normals)
        .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, self.weights.iter().map(|w| [w[0], w[1], w[2], w[3]]).collect::<Vec<_>>())
        .with_inserted_indices(Indices::U32(self.indices))
    }
}

/// Meshes a job. Pure: no ECS, no globals.
pub fn extract(job: &ExtractionJob) -> Surface {
    job.mesher.mesh(&job.buffer, &job.options)
}

/// The extraction step, so consumers can order collection after it.
#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ExtractSet;

/// Extracts everything on the [`IsosurfaceQueue`] into [`IsosurfaceResults`].
pub fn drain_extraction_queue(mut queue: ResMut<IsosurfaceQueue>, mut results: ResMut<IsosurfaceResults>) {
    for (id, job) in queue.take() {
        let surface = extract(&job);
        results.finished.push(ExtractionResult { id, surface });
    }
}

/// The extraction subsystem: a queue in, finished surfaces out.
pub struct IsosurfacePlugin;

impl Plugin for IsosurfacePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<IsosurfaceQueue>()
            .init_resource::<IsosurfaceResults>()
            .add_systems(Update, drain_extraction_queue.in_set(ExtractSet));
    }
}
