//! A chunk's mesh straight in the graphics card's format: what the game builds.
//!
//! The same mesh as [`mesh_chunk`](crate::flying_edges::mesh_chunk) packed by
//! [`Packed::of_surface`], triangle for triangle and bit for bit in every corner
//! (`chunk/tests.rs`). Only the vertices are numbered another way. That one is the plain way, to
//! read and to check against; this one is fast (`docs/research/mesh-speed.md`):
//!
//! 1. [`count`]: how many edges the surface cuts, and in which rows. Every cut edge is a vertex.
//! 2. [`walk`]: a layer at a time, the cut edges get their numbers and the cut cells their
//!    triangles. Both from bits alone ([`Masks`]): no sample is read.
//! 3. [`vertices`]: place, material and normal of each, from the samples.
//! 4. [`shading`]: which vertices are flat, as `of_surface` decides it. Where rock meets
//!    something else a vertex may be needed twice.
//! 5. [`light`]: sky light only for vertices that aren't in the same as all others, less ambient
//!    occlusion where rock is next to one; then how much sun reaches each ([`Sun`]).
//!
//! What is done to each of many is done to eight at a time where the processor can (AVX2):
//! the `eight` files, each held to its plain twin by the tests.

mod count;
mod light;
mod shading;
#[cfg(test)]
mod tests;
mod vertices;
mod walk;

use std::{cell::RefCell, ops::Range};

use bevy_math::Vec3;

use atlas_voxel::{VoxelBuffer, APRON};

use crate::{packed::Indexes, sky::{Sky, FULL}, sun::Sun, Masks, Packed};

/// Samples a side of the chunks this meshes.
const N: usize = 64;
/// The first and the last sample plane a chunk's own cells touch.
const FIRST: usize = APRON;
const LAST: usize = N - APRON;

/// A vertex's number: 16 bits where all fit, else 32.
trait Index: Copy + Default {
    fn of(v: usize) -> Self;
    fn at(self) -> usize;
}

impl Index for u16 {
    fn of(v: usize) -> u16 {
        v as u16
    }

    fn at(self) -> usize {
        self as usize
    }
}

impl Index for u32 {
    fn of(v: usize) -> u32 {
        v as u32
    }

    fn at(self) -> usize {
        self as usize
    }
}

/// What a mesh needs while it is made, kept by each thread.
#[derive(Default)]
struct Scratch {
    /// The numbers of the vertices on edges of one layer of cells ([`walk`]).
    ids: Vec<u16>,
    /// The cut cells of a layer, and the triangles of those with corners of two kinds ([`walk`]).
    cells: Vec<u32>,
    borders: Vec<u32>,
    vertices: Vertices,
    /// Triangles with a corner that isn't flat-shaded: where each starts in the indexes.
    own: Vec<u32>,
    /// Of these, those with a corner that is.
    mixed: Vec<u32>,
    /// Vertices whose cell has a sample in less than full light.
    dim: Vec<u32>,
    /// Per vertex there twice, the second one.
    second: Vec<u32>,
}

/// What is known of each vertex but isn't in the mesh. Plane by plane, those on edges along x,
/// then y, then z that start there.
struct Vertices {
    total: usize,
    /// Per plane and axis, the number after the last.
    ends: [[usize; 3]; N],
    /// The first sample of its edge (`x + 64 y + 4096 z`).
    edges: Vec<u32>,
    /// [`FACE`] and the others.
    uses: Vec<u8>,
    /// Its own normal, exact (x, y, z, 0); made only where it has [`OWN`].
    normals: Vec<[f32; 4]>,
}

impl Default for Vertices {
    fn default() -> Self {
        Vertices { total: 0, ends: [[0; 3]; N], edges: Vec::new(), uses: Vec::new(), normals: Vec::new() }
    }
}

impl Vertices {
    /// The vertices on edges along each axis that start in plane `z`.
    fn runs(&self, z: usize) -> [Range<usize>; 3] {
        let [x, y, z_] = self.ends[z];
        [if z == FIRST { 0 } else { self.ends[z - 1][2] }..x, x..y, y..z_]
    }
}

/// A triangle has the vertex with the normal of its face: all three corners are flat-shaded.
const FACE: u8 = 1;
/// A triangle has it with its own normal.
const OWN: u8 = 2;
/// The normal of such a triangle isn't the vertex's own.
const ROUND: u8 = 4;
/// Its material is flat-shaded.
const SHARP: u8 = 8;

thread_local!(static SCRATCH: RefCell<Scratch> = RefCell::default());

/// Meshes the cells a chunk of 64³ samples owns; `None` if the surface cuts none of them.
///
/// # Panics
/// If the buffer isn't 64 a side.
pub fn mesh(buffer: &VoxelBuffer, masks: &Masks, sky: &Sky, sun: &Sun) -> Option<Packed> {
    mesh_by(buffer, masks, sky, sun, able(), &mut || {})
}

/// [`mesh`], calling `lap` as each step ends: count, walk, vertices, shading, light, twice.
pub fn mesh_timed(buffer: &VoxelBuffer, masks: &Masks, sky: &Sky, sun: &Sun, lap: &mut impl FnMut()) -> Option<Packed> {
    mesh_by(buffer, masks, sky, sun, able(), lap)
}

/// Whether this processor can do eight at a time.
fn able() -> bool {
    #[cfg(target_arch = "x86_64")]
    return is_x86_feature_detected!("avx2") && is_x86_feature_detected!("popcnt") && is_x86_feature_detected!("bmi1") && is_x86_feature_detected!("bmi2");
    #[cfg(not(target_arch = "x86_64"))]
    false
}

/// `eight`: eight at a time, which the processor must be [`able`] to.
fn mesh_by(buffer: &VoxelBuffer, masks: &Masks, sky: &Sky, sun: &Sun, eight: bool, lap: &mut impl FnMut()) -> Option<Packed> {
    assert_eq!(buffer.size(), N, "chunks are {N} samples a side");
    let counts = count::count(masks, eight);
    lap();
    if counts.edges == 0 {
        return None;
    }
    SCRATCH.with_borrow_mut(|s| {
        // A vertex may be there twice.
        if 2 * counts.edges <= u16::MAX as usize {
            let (vertices, indexes) = build::<u16>(buffer, masks, sky, sun, &counts, s, eight, lap);
            return Some(vertices.with(Indexes::U16(indexes)));
        }
        let (vertices, indexes) = build::<u32>(buffer, masks, sky, sun, &counts, s, eight, lap);
        let few = vertices.positions.len() <= u16::MAX as usize + 1;
        Some(vertices.with(if few { Indexes::U16(indexes.iter().map(|&i| i as u16).collect()) } else { Indexes::U32(indexes) }))
    })
}

#[allow(clippy::too_many_arguments)]
fn build<I: Index>(buffer: &VoxelBuffer, masks: &Masks, sky: &Sky, sun: &Sun, counts: &count::Counts, s: &mut Scratch, eight: bool, lap: &mut impl FnMut()) -> (vertices::Out, Vec<I>) {
    let mut indexes = walk::walk(masks, counts, s, eight);
    lap();
    let mut out = vertices::vertices(buffer, sky.even().unwrap_or(FULL), &mut s.vertices, eight);
    lap();
    shading::shade(&mut out, &indexes, s, eight);
    lap();
    light::dim(&mut out, masks, sky, s, eight);
    light::occlude(&mut out, masks, sky);
    light::shine(&mut out, masks, sun, s);
    lap();
    shading::twice(&mut out, &mut indexes, s);
    lap();
    (out, indexes)
}

impl vertices::Out {
    fn with(self, indexes: Indexes) -> Packed {
        let vertices::Out { positions, normals, weights, bounds } = self;
        Packed { positions, normals, weights, indexes, bounds: (Vec3::from(bounds.0), Vec3::from(bounds.1)) }
    }
}
