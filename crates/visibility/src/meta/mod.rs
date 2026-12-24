//! One small metadata a chunk, for caves and horizon alike
//! (`docs/research/culling-metadata.md`).
//!
//! [`fan`] sends lines out from the eye and says which chunks are in sight; it asks
//! each chunk's metadata ([`Meta`]) what a line does in it. The metadata is made from
//! the chunk's own solid samples once, and outlives them and the mesh.

pub mod bricks;
pub mod canopy;
pub mod crests;
pub mod cube;
pub mod fan;
pub mod fine;
pub mod grid;
pub mod words;

use atlas_mesh::Masks;
use bevy_math::Vec3;

/// Owned cells a side of a chunk.
pub const CELLS: usize = atlas_world::terrain::STRIDE;

/// What a line does in a chunk.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pass {
    /// It meets some of the chunk's surface.
    pub meets: bool,
    /// It goes no further.
    pub stops: bool,
    /// It stopped where it came in: what stopped it is the chunk before's surface.
    pub at_once: bool,
    /// How far along it stopped, in cells, where the metadata can say.
    pub at: f32,
}

/// What a chunk with a surface keeps.
pub trait Meta: Send + Sync {
    fn of(masks: &Masks) -> Self;
    fn bytes(&self) -> usize;
    /// A line from `a` along `d` (a unit long), `length` to where it leaves the
    /// chunk, all in owned cells (`0..CELLS`). `inside`: it starts here, at the eye.
    fn pass(&self, a: Vec3, d: Vec3, length: f32, inside: bool) -> Pass;

    /// Whether the chunk is, or may be, solid at `p` (owned cells) or a cell beside it.
    fn solid_by(&self, p: Vec3, masks: Option<&Masks>) -> bool {
        let c = (p + atlas_voxel::APRON as f32).floor().as_ivec3().clamp(bevy_math::IVec3::ZERO, bevy_math::IVec3::splat(62)).as_uvec3();
        masks.is_some_and(|m| m.quad(c.y as usize, c.z as usize).iter().any(|r| r >> c.x & 3 != 0))
    }

    /// Whether the surface passes the cell holding `p` (owned cells); `None` if only the
    /// samples can say.
    fn cut_by(&self, p: Vec3, masks: Option<&Masks>) -> Option<bool> {
        let c = (p + atlas_voxel::APRON as f32).floor().as_ivec3().clamp(bevy_math::IVec3::ZERO, bevy_math::IVec3::splat(62)).as_uvec3();
        masks.map(|m| m.cut(c.y as usize, c.z as usize) >> c.x & 1 != 0)
    }

    /// Puts out the lines of `cube` that meet the chunk, `lo` its first owned sample from the
    /// eye and `cell` its cells' size: whether any did. `None`: this metadata can't.
    fn shade(&self, _cube: &mut cube::Cube, _lo: Vec3, _cell: f32) -> Option<bool> {
        None
    }

    /// The solid samples of the chunk's buffer, a row a word (`y + 64 z`), if it holds them.
    fn rows(&self) -> Option<Box<[u64]>> {
        None
    }

    /// A place in the chunk (owned cells) where it has surface, by chance.
    fn pick(&self, _random: [f32; 4]) -> Option<Vec3> {
        None
    }

    /// [`Meta::pass`] with the chunk's samples at hand ([`fine`]), and whether they were needed.
    fn pass_fine(&self, _masks: &Masks, a: Vec3, d: Vec3, length: f32, inside: bool, _meets: f32) -> (Pass, bool) {
        let p = self.pass(a, d, length, inside);
        (p, p.meets)
    }
}

/// Whether the box of samples `lo..=hi` (owned cells' corners, `0..=CELLS`) is all solid.
pub(crate) fn all_solid(masks: &Masks, lo: [usize; 3], hi: [usize; 3]) -> bool {
    let a = atlas_voxel::APRON;
    let bits = (u64::MAX >> (63 - (hi[0] - lo[0]))) << (lo[0] + a);
    (lo[2]..=hi[2]).all(|z| (lo[1]..=hi[1]).all(|y| masks.row(y + a, z + a) & bits == bits))
}

/// Whether the surface passes through one of the cells `lo..hi`.
pub(crate) fn any_cut(masks: &Masks, lo: [usize; 3], hi: [usize; 3]) -> bool {
    let a = atlas_voxel::APRON;
    let bits = (u64::MAX >> (64 - (hi[0] - lo[0]))) << (lo[0] + a);
    (lo[2]..hi[2]).any(|z| (lo[1]..hi[1]).any(|y| masks.cut(y + a, z + a) & bits != 0))
}
