//! Isosurface extraction: turns a buffer of voxel samples into a mesh.
//!
//! [`flying_edges::mesh`] is marching cubes walked the flying-edges way:
//! one vertex per cut grid edge, triangles from the case table. See
//! [`flying_edges`]. The game builds with [`chunk::mesh`]: the same mesh, faster, as the graphics
//! card takes it. Pure: no ECS, no globals. The samples and their rules
//! live in `atlas_voxel`.

use bevy_math::Vec3;

use atlas_voxel::Weights;

pub mod caps;
pub mod chunk;
pub mod flying_edges;
pub mod masks;
mod occlusion;
pub mod packed;
pub mod sky;
pub mod sun;
pub mod tables;
pub mod test_maps;
pub mod transition;
pub mod transvoxel;

#[cfg(test)]
mod tests;

pub use flying_edges::MeshOptions;
pub use masks::Masks;
pub use packed::Packed;

/// An extracted surface as raw mesh data.
///
/// `normals` and `weights` run parallel to `positions`. `weights` are the
/// per-material blend weights, one channel per [`Material::channel`](atlas_voxel::Material::channel), summing
/// to 1 ([`Packed`] has them in bytes). `gradients` are the smooth
/// normals, the density's slope, also where `normals` are a flat face's: a function of
/// the position alone, so what is blended by them has no step between triangles.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Surface {
    pub positions: Vec<Vec3>,
    pub normals: Vec<Vec3>,
    pub gradients: Vec<Vec3>,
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
}
