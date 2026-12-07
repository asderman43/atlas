//! Marching cubes, walked the flying-edges way.
//!
//! After Schroeder, Maynard & Geveci, *Flying Edges* (2015): the field is
//! read one x-row at a time, and only the cells a surface can be in are
//! visited. Here a row is one `u64` of solid bits (a buffer is at most
//! [`MAX_SIZE`] samples a side), so a row of cells is four rows' bits: a
//! cell is cut unless its eight corner bits agree, and the cut cells of a row
//! are the set bits of one mask, walked with `trailing_zeros`. That is the
//! paper's trim (skip to the first and past the last crossing) taken to
//! every gap in the row.
//!
//! # Triangles
//!
//! Each cut cell emits [`TRIANGLE_TABLE`]'s triangles for its case (bit `i`
//! set when corner `i` is empty). The table keeps empty corners apart, so
//! solid joins diagonally (`docs/transvoxel-face-ambiguity.md`), as in
//! [`dual`](super::dual); the mesh is closed and wound toward the empty
//! side.
//!
//! # Vertices
//!
//! One vertex per cut grid edge, shared by the cells around it (a welded
//! mesh). It sits where the density crosses [`CROSSING`](super::CROSSING)
//! on the edge, linearly ([`crossing_t`]), and its normal is the density
//! gradient (central differences at the two ends, interpolated). Its
//! material is the solid end's, as a one-hot blend weight.
//!
//! Flat-shaded materials ([`Material::flat_shaded`](super::Material::flat_shaded):
//! stone) are emitted per triangle with its face normal where all three
//! corners are flat, so rock reads as facets and grass stays smooth. A
//! vertex only ever moves along its edge, so where it lies is a pure
//! function of the edge's two samples: the water mesh relies on that to
//! meet the terrain exactly.
//!
//! # Chunks
//!
//! [`MeshOptions::owned`] is the range of cell bases meshed. Chunk buffers
//! of `size` samples laid out at a stride of [`chunk_stride`] each own the
//! cells based at
//! `APRON..size-APRON` and tile space exactly. A vertex reads only its
//! edge's two samples and their direct neighbours (the normal), all inside
//! the buffer, so a vertex two chunks share along their seam is computed
//! from the same samples in both.

use std::ops::Range;

use bevy::prelude::*;

use super::{
    tables::{EDGE_VERTEX_INDICES, TRIANGLE_TABLE},
    Sample, Surface, VoxelBuffer, Weights, CHANNELS, CROSSING, ISO,
};

/// Samples a chunk buffer carries beyond the cells it owns, on each side:
/// one for the far corner of its last cell, one more for the central
/// differences there.
pub const APRON: usize = 2;

/// The sample stride between chunk buffers of `size` samples, so that their
/// owned cells tile space exactly.
pub const fn chunk_stride(size: usize) -> usize {
    size - 2 * APRON
}

/// How to mesh a buffer.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MeshOptions {
    /// Buffer-local base-sample range, per axis, of the cells that are
    /// meshed. `None`: every cell.
    pub owned: Option<[Range<usize>; 3]>,
}

impl MeshOptions {
    /// The ownership for a chunk buffer in a grid laid out at
    /// [`chunk_stride`]: cells based at `APRON..size-APRON` along every axis.
    pub fn chunk(size: usize) -> Self {
        let r = APRON..size - APRON;
        MeshOptions { owned: Some([r.clone(), r.clone(), r]) }
    }
}

/// Where the surface crosses an edge between densities `from` and `to`, as a
/// fraction of the way from `from`. Only meaningful when exactly one side is
/// solid; then it is strictly inside (0, 1).
///
/// Linear, to [`CROSSING`].
pub fn crossing_t(from: u8, to: u8) -> f32 {
    (CROSSING - from as f32) / (to as f32 - from as f32)
}

/// The density gradient at a sample: central differences inside the buffer,
/// one-sided on its faces.
pub fn sample_gradient(buffer: &VoxelBuffer, x: usize, y: usize, z: usize) -> Vec3 {
    let n = buffer.size();
    let d = |x: usize, y: usize, z: usize| buffer.get(x, y, z).density() as f32;
    let along = |c: usize, at: &dyn Fn(usize) -> f32| {
        let (lo, hi) = (c.saturating_sub(1), (c + 1).min(n - 1));
        (at(hi) - at(lo)) / (hi - lo).max(1) as f32
    };
    Vec3::new(along(x, &|i| d(i, y, z)), along(y, &|i| d(x, i, z)), along(z, &|i| d(x, y, i)))
}

/// The case index of a cell: bit `i` set when corner `i` is empty.
pub fn case_index(corners: &[Sample; 8]) -> usize {
    let mut case = 0;
    for (i, c) in corners.iter().enumerate() {
        if c.density() <= ISO {
            case |= 1 << i;
        }
    }
    case
}

/// Meshes a chunk buffer: the cells it owns ([`MeshOptions::chunk`]).
pub fn mesh_chunk(buffer: &VoxelBuffer) -> Surface {
    mesh(buffer, &MeshOptions::chunk(buffer.size()))
}

/// The largest buffer [`mesh`] takes: a row of solid bits is one `u64`.
pub const MAX_SIZE: usize = 64;

/// Per table edge: its axis and the offset of its low corner in the cell.
const EDGES: [(usize, [usize; 3]); 12] = {
    let mut out = [(0, [0; 3]); 12];
    let mut e = 0;
    while e < 12 {
        let (a, b) = EDGE_VERTEX_INDICES[e];
        let lo = if a < b { a } else { b };
        let bit = a ^ b;
        let axis = if bit == 1 {
            0
        } else if bit == 2 {
            1
        } else {
            2
        };
        out[e] = (axis, [lo & 1, lo >> 1 & 1, lo >> 2 & 1]);
        e += 1;
    }
    out
};

/// A welded vertex, before emission.
#[derive(Clone, Copy)]
struct Vertex {
    position: Vec3,
    normal: Vec3,
    weights: Weights,
    sharp: bool,
    /// Its index in the output, once a smooth triangle has used it.
    emitted: u32,
}

/// Vertex ids of the edges of one slab of cells (`z..z+1`), by base sample:
/// x- and y-edges in the slab's lower and upper planes, and z-edges between.
struct Slab {
    n: usize,
    planes: [[Vec<u32>; 2]; 2],
    z_edges: Vec<u32>,
}

impl Slab {
    fn new(n: usize) -> Self {
        let plane = || vec![u32::MAX; n * n];
        Slab { n, planes: [[plane(), plane()], [plane(), plane()]], z_edges: plane() }
    }

    /// Moves up a slab: the upper plane becomes the lower one.
    fn advance(&mut self) {
        self.planes.swap(0, 1);
        for v in self.planes[1].iter_mut().chain([&mut self.z_edges]) {
            v.fill(u32::MAX);
        }
    }

    /// The id slot of `axis`'s edge at base (x, y) in plane `dz` (z-edges:
    /// the slab's own).
    fn slot(&mut self, axis: usize, x: usize, y: usize, dz: usize) -> &mut u32 {
        let i = x + self.n * y;
        if axis == 2 {
            &mut self.z_edges[i]
        } else {
            &mut self.planes[dz][axis][i]
        }
    }
}

/// Meshes `buffer`.
///
/// # Panics
/// If `buffer.size()` exceeds [`MAX_SIZE`].
pub fn mesh(buffer: &VoxelBuffer, options: &MeshOptions) -> Surface {
    let n = buffer.size();
    assert!(n <= MAX_SIZE, "buffer of {n} samples: at most {MAX_SIZE}");
    if n < 2 {
        return Surface::default();
    }
    let cells = n - 1;
    let owned = options.owned.clone().unwrap_or([0..cells, 0..cells, 0..cells]);
    let range = |a: usize| owned[a].start.min(cells)..owned[a].end.min(cells);
    let (rx, ry, rz) = (range(0), range(1), range(2));
    if rx.is_empty() || ry.is_empty() || rz.is_empty() {
        return Surface::default();
    }

    // Solid bits, one u64 per row (y, z) the cells read.
    let row = |y: usize, z: usize| y + n * z;
    let mut rows = vec![0u64; n * n];
    for z in rz.start..=rz.end {
        for y in ry.start..=ry.end {
            let mut bits = 0u64;
            for x in rx.start..=rx.end {
                bits |= (buffer.get(x, y, z).is_solid() as u64) << x;
            }
            rows[row(y, z)] = bits;
        }
    }
    let x_cells = (u64::MAX >> (64 - rx.len())) << rx.start;

    let mut verts: Vec<Vertex> = Vec::new();
    let mut slab = Slab::new(n);
    let mut surface = Surface::default();
    for z in rz.clone() {
        if z != rz.start {
            slab.advance();
        }
        for y in ry.clone() {
            let r = [rows[row(y, z)], rows[row(y + 1, z)], rows[row(y, z + 1)], rows[row(y + 1, z + 1)]];
            let (all, any) = (r[0] & r[1] & r[2] & r[3], r[0] | r[1] | r[2] | r[3]);
            // A cell is uncut when all eight corners are solid, or all empty.
            let full = all & (all >> 1);
            let none = !any & !(any >> 1);
            let mut cut = !(full | none) & x_cells;
            while cut != 0 {
                let x = cut.trailing_zeros() as usize;
                cut &= cut - 1;
                let mut case = 0;
                for i in 0..8 {
                    let bits = r[(i >> 1 & 1) | (i >> 2 & 1) << 1];
                    if bits >> (x + (i & 1)) & 1 == 0 {
                        case |= 1 << i;
                    }
                }
                let table = &TRIANGLE_TABLE[case];
                for t in table.as_chunks::<3>().0.iter().take_while(|t| t[0] >= 0) {
                    let ids = [0, 1, 2].map(|k| {
                        let (axis, o) = EDGES[t[k] as usize];
                        let slot = slab.slot(axis, x + o[0], y + o[1], o[2]);
                        if *slot == u32::MAX {
                            *slot = verts.len() as u32;
                            verts.push(edge_vertex(buffer, axis, [x + o[0], y + o[1], z + o[2]]));
                        }
                        *slot
                    });
                    emit(&mut surface, &mut verts, ids);
                }
            }
        }
    }
    surface
}

/// The vertex on `axis`'s edge from sample `base`.
fn edge_vertex(buffer: &VoxelBuffer, axis: usize, base: [usize; 3]) -> Vertex {
    let mut far = base;
    far[axis] += 1;
    let (a, b) = (buffer.get(base[0], base[1], base[2]), buffer.get(far[0], far[1], far[2]));
    let t = crossing_t(a.density(), b.density());
    let mut position = Vec3::new(base[0] as f32, base[1] as f32, base[2] as f32);
    position[axis] += t;
    let ga = sample_gradient(buffer, base[0], base[1], base[2]);
    let gb = sample_gradient(buffer, far[0], far[1], far[2]);
    // Density rises into the solid, so the outward normal is −∇.
    let mut toward_empty = Vec3::ZERO;
    toward_empty[axis] = if a.is_solid() { 1.0 } else { -1.0 };
    let normal = (-ga.lerp(gb, t)).try_normalize().unwrap_or(toward_empty);
    let material = if a.is_solid() { a.material() } else { b.material() };
    let mut weights = [0.0; CHANNELS];
    if let Some(ch) = material.channel() {
        weights[ch] = 1.0;
    }
    Vertex { position, normal, weights, sharp: material.flat_shaded(), emitted: u32::MAX }
}

/// Emits a triangle of welded vertices `ids`: shared, or per triangle with
/// its face normal when all three are sharp.
fn emit(surface: &mut Surface, verts: &mut [Vertex], ids: [u32; 3]) {
    let [a, b, c] = ids.map(|i| verts[i as usize]);
    if a.sharp && b.sharp && c.sharp {
        let face = (b.position - a.position).cross(c.position - a.position).try_normalize().unwrap_or(a.normal);
        for v in [a, b, c] {
            let index = push_vertex(surface, v.position, face, v.weights);
            surface.indices.push(index);
        }
        return;
    }
    for i in ids {
        let v = &mut verts[i as usize];
        if v.emitted == u32::MAX {
            v.emitted = push_vertex(surface, v.position, v.normal, v.weights);
        }
        surface.indices.push(v.emitted);
    }
}

fn push_vertex(surface: &mut Surface, position: Vec3, normal: Vec3, weights: Weights) -> u32 {
    let index = surface.positions.len() as u32;
    surface.positions.push(position);
    surface.normals.push(normal);
    surface.weights.push(weights);
    index
}
