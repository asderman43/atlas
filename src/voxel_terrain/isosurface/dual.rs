//! Dual marching cubes with per-material sharpness and grid snapping.
//!
//! # Topology
//!
//! Each cell's marching cubes case splits its cut edges into one or more
//! **patches**: the separate surface sheets the triangulation would draw
//! through the cell ([`PATCHES`]). Each patch gets one vertex. Every cut grid
//! edge is surrounded by four cells, and in each of them it belongs to exactly
//! one patch; joining those four patch vertices gives the edge's quad. This is
//! Nielson's dual marching cubes. Where a cell has one patch it is the same as
//! dual contouring or surface nets; where it has two (ambiguous cases) it
//! keeps the sheets apart, so the mesh stays manifold and matches the triangle
//! table's ambiguity rule.
//!
//! # Placement
//!
//! A patch's vertex starts from its edge crossings, each linearly interpolated
//! to [`CROSSING`](super::CROSSING), with the density gradient at the edge's
//! **empty** sample (central differences) as its normal. Outside a solid the
//! field is the cleanest -- inside, where a box SDF is a `max`, the
//! gradient at a corner points diagonally and blurs every crossing near it. (The
//! cell's own trilinear gradient is cheaper and needs no apron, but it cannot
//! see a corner whose cell holds only one solid sample: every crossing then
//! reports the same diagonal normal and the QEF has nothing to intersect.) Then, by material ([`Material::sharpness_bias`]):
//!
//! - **smooth** (grass, dirt, sand): the mass point of the crossings;
//! - **sharp** (stone): the [`Qef`] minimiser, which sits on the ridge or
//!   corner the crossings' tangent planes meet at.
//!
//! The vertex is clamped into its cell, and then, if [`MeshOptions::snap`] is
//! non-zero, **snapped** to the centre of one of `snap`³ slots inside it. The
//! slots form one uniform lattice of pitch `1 / snap`, offset half a pitch
//! from the cell faces, so a vertex never
//! lands on a cell face and two cells can never produce the same position.
//! That gives the faceted low-resolution look, and bit-identical vertices for
//! the same cell in any chunk.
//!
//! # Shading
//!
//! Smooth vertices are welded and carry the average crossing normal. Sharp
//! vertices are emitted once per triangle with its face normal, so rock reads
//! as flat facets. Every vertex carries the blend weights of its crossings'
//! materials in the colour attribute (one channel per
//! [`Material::channel`]), which the terrain shader turns into textures.
//!
//! # Chunks
//!
//! [`MeshOptions::owned`] restricts which grid edges produce quads. A chunk
//! that owns edges with base `APRON..size-APRON` along every axis, laid out at
//! a stride of [`chunk_stride`] samples, meshes seamlessly against its
//! neighbours: each edge is meshed once, and the boundary vertices both chunks
//! compute are bit-identical, because placement reads only the cell's corners
//! and their direct neighbours (the apron), in cell-local coordinates.

use std::ops::Range;

use bevy::prelude::*;

use super::{
    material::{SHARP_BELOW, SMOOTH_BIAS},
    qef::Qef,
    tables::{EDGE_FROM_CORNER, EDGE_VERTEX_INDICES, NO_PATCH, PATCHES, VERTEX_POSITIONS},
    Sample, Surface, VoxelBuffer, Weights, CHANNELS, CROSSING, ISO,
};

/// The default snap: slots per cell per axis. See [`MeshOptions::snap`].
pub const SNAP: u32 = 4;

/// Samples a chunk buffer carries beyond the edges it owns, on each side:
/// one for the cells around a boundary edge, one more for the central
/// differences at their corners.
pub const APRON: usize = 2;

/// The sample stride between chunk buffers of `size` samples, so that their
/// owned edges tile space exactly.
pub const fn chunk_stride(size: usize) -> usize {
    size - 2 * APRON
}

/// How to mesh a buffer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MeshOptions {
    /// Snap slots per cell per axis; 0 turns snapping off. 4 (the default,
    /// [`SNAP`]) gives quarter-cell facets; 2 is chunkier, 8 subtler.
    pub snap: u32,
    /// Buffer-local base-sample range, per axis, of the grid edges that
    /// produce quads. `None`: every edge that has all four cells around it.
    pub owned: Option<[Range<usize>; 3]>,
}

impl Default for MeshOptions {
    fn default() -> Self {
        MeshOptions { snap: SNAP, owned: None }
    }
}

impl MeshOptions {
    /// The ownership for a chunk buffer in a grid laid out at
    /// [`chunk_stride`]: edges based at `APRON..size-APRON` along every axis.
    pub fn chunk(size: usize, snap: u32) -> Self {
        let r = APRON..size - APRON;
        MeshOptions {
            snap,
            owned: Some([r.clone(), r.clone(), r]),
        }
    }
}

/// One patch's vertex, before emission.
#[derive(Clone, Copy, Debug)]
struct PatchVertex {
    position: Vec3,
    normal: Vec3,
    weights: Weights,
    sharp: bool,
    /// Index of the welded output vertex, once emitted (smooth vertices only).
    emitted: u32,
}

/// Where the surface crosses an edge between densities `from` and `to`, as a
/// fraction of the way from `from`. Only meaningful when exactly one side is
/// solid; then it is strictly inside (0, 1).
///
/// Linear, to [`CROSSING`]. The water simulation reads terrain floors through
/// this too, so the two can never disagree about where the ground is.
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
    Vec3::new(
        along(x, &|i| d(i, y, z)),
        along(y, &|i| d(x, i, z)),
        along(z, &|i| d(x, y, i)),
    )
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

/// Snaps a cell-local coordinate in `[0, 1]` to the centre of its slot, with
/// `slots` slots per cell.
pub fn snap_local(v: f32, slots: u32) -> f32 {
    let s = slots as f32;
    ((v * s).floor().clamp(0.0, s - 1.0) + 0.5) / s
}

/// Places the vertices of one cell's patches, appending them to `out`.
/// Returns how many it appended (the case's patch count).
fn place_cell(
    buffer: &VoxelBuffer,
    (x, y, z): (usize, usize, usize),
    snap: u32,
    out: &mut Vec<PatchVertex>,
) -> usize {
    let corners = &buffer.cell_corners(x, y, z);
    let case = case_index(corners);
    let patches = PATCHES[case];
    let count = patches.count as usize;
    if count == 0 {
        return 0;
    }
    let cell = Vec3::new(x as f32, y as f32, z as f32);
    let mut gradients = [None::<Vec3>; 8];
    let mut gradient = |i: usize| {
        *gradients[i].get_or_insert_with(|| {
            sample_gradient(buffer, x + (i & 1), y + (i >> 1 & 1), z + (i >> 2 & 1))
        })
    };
    let mut qefs = [Qef::default(); 4];
    let mut normals = [Vec3::ZERO; 4];
    let mut weights = [[0.0f32; CHANNELS]; 4];
    let mut log_bias = [0.0f32; 4];

    for (e, &(a, b)) in EDGE_VERTEX_INDICES.iter().enumerate() {
        let p = patches.edge_patch[e];
        if p == NO_PATCH {
            continue;
        }
        let p = p as usize;
        let t = crossing_t(corners[a].density(), corners[b].density());
        let (pa, pb) = (VERTEX_POSITIONS[a], VERTEX_POSITIONS[b]);
        let point = pa + t * (pb - pa);

        // Density rises into the solid, so the outward normal is −∇.
        let solid_end = if corners[a].is_solid() { a } else { b };
        let empty_end = a + b - solid_end;
        let fallback = VERTEX_POSITIONS[empty_end] - VERTEX_POSITIONS[solid_end];
        let normal = (-gradient(empty_end))
            .try_normalize()
            .unwrap_or(fallback);

        let material = corners[solid_end].material();
        qefs[p].add(point, normal);
        normals[p] += normal;
        if let Some(ch) = material.channel() {
            weights[p][ch] += 1.0;
        }
        log_bias[p] += material.sharpness_bias().ln();
    }

    for p in 0..count {
        let qef = &qefs[p];
        let k = qef.count() as f32;
        let bias = (log_bias[p] / k).exp();
        let mass = qef.mass_point();

        let mut local = if bias >= SMOOTH_BIAS * 0.999 {
            mass
        } else {
            let x = qef.solve(bias).clamp(Vec3::ZERO, Vec3::ONE);
            if qef.error(x) <= qef.error(mass) {
                x
            } else {
                mass
            }
        };
        if snap > 0 {
            local = Vec3::new(snap_local(local.x, snap), snap_local(local.y, snap), snap_local(local.z, snap));
        }

        let total: f32 = weights[p].iter().sum();
        out.push(PatchVertex {
            position: cell + local,
            normal: normals[p].try_normalize().unwrap_or(Vec3::Y),
            weights: weights[p].map(|w| w / total.max(1.0)),
            sharp: bias < SHARP_BELOW,
            emitted: u32::MAX,
        });
    }
    count
}

/// Meshes `buffer`.
pub fn mesh(buffer: &VoxelBuffer, options: &MeshOptions) -> Surface {
    let n = buffer.size();
    if n < 2 {
        return Surface::default();
    }
    let cells = n - 1;

    let owned: [Range<usize>; 3] = options
        .owned
        .clone()
        .unwrap_or([0..n, 0..n, 0..n]);

    // Cells any owned edge can touch: [lo - 1, hi) on every axis.
    let cell_range = |axis: usize| owned[axis].start.saturating_sub(1)..owned[axis].end.min(cells);
    let (cx, cy, cz) = (cell_range(0), cell_range(1), cell_range(2));

    // Pass 1: place every patch vertex in range.
    let mut cell_first = vec![u32::MAX; cells * cells * cells];
    let mut verts: Vec<PatchVertex> = Vec::new();
    let cell_index = |x: usize, y: usize, z: usize| x + cells * (y + cells * z);

    for z in cz.clone() {
        for y in cy.clone() {
            for x in cx.clone() {
                let first = verts.len() as u32;
                let placed = place_cell(buffer, (x, y, z), options.snap, &mut verts);
                if placed > 0 {
                    cell_first[cell_index(x, y, z)] = first;
                }
            }
        }
    }

    // Pass 2: one quad per owned cut edge.
    let mut surface = Surface::default();
    let axes = [UVec3::X, UVec3::Y, UVec3::Z];

    for a in 0..3 {
        let (b, c) = ((a + 1) % 3, (a + 2) % 3);
        // Valid bases: along `a`, the edge's end must exist; across, both
        // cells on each side must exist.
        let range = |axis: usize| {
            let (lo, hi) = if axis == a { (0, n - 1) } else { (1, n - 1) };
            owned[axis].start.max(lo)..owned[axis].end.min(hi)
        };
        let (rx, ry, rz) = (range(0), range(1), range(2));

        for z in rz.clone() {
            for y in ry.clone() {
                for x in rx.clone() {
                    let q = UVec3::new(x as u32, y as u32, z as u32);
                    let e = q + axes[a];
                    let s0 = buffer.get(x, y, z);
                    let s1 = buffer.get(e.x as usize, e.y as usize, e.z as usize);
                    if s0.is_solid() == s1.is_solid() {
                        continue;
                    }

                    // The four cells around the edge, counter-clockwise seen
                    // from +a: offsets (−,−), (+,−), (+,+), (−,+) in (b, c).
                    let mut quad = [0u32; 4];
                    let mut ok = true;
                    for (slot, (db, dc)) in [(1u32, 1u32), (0, 1), (0, 0), (1, 0)].into_iter().enumerate() {
                        let cell = q - axes[b] * db - axes[c] * dc;
                        let ci = cell_index(cell.x as usize, cell.y as usize, cell.z as usize);
                        let first = cell_first[ci];
                        let corners = buffer.cell_corners(cell.x as usize, cell.y as usize, cell.z as usize);
                        let local_corner = (db as usize) << b | (dc as usize) << c;
                        let edge = EDGE_FROM_CORNER[local_corner][a] as usize;
                        let patch = PATCHES[case_index(&corners)].edge_patch[edge];
                        if first == u32::MAX || patch == NO_PATCH {
                            ok = false;
                            break;
                        }
                        quad[slot] = first + patch as u32;
                    }
                    debug_assert!(ok, "cut edge without a patch in a neighbouring cell");
                    if !ok {
                        continue;
                    }

                    // The quad's own normal is +a; it must face the empty side.
                    let mut dir = axes[a].as_vec3();
                    if !s0.is_solid() {
                        quad.reverse();
                        dir = -dir;
                    }
                    emit_quad(&mut surface, &mut verts, quad, dir);
                }
            }
        }
    }

    surface
}

/// Splits a quad into two triangles, choosing the diagonal, and emits them.
fn emit_quad(surface: &mut Surface, verts: &mut [PatchVertex], quad: [u32; 4], dir: Vec3) {
    let p = quad.map(|v| verts[v as usize].position);
    let splits = [[[0, 1, 2], [0, 2, 3]], [[0, 1, 3], [1, 2, 3]]];

    // Per split: (valid, score, min facing).
    let evaluate = |split: &[[usize; 3]; 2]| {
        let normals = split.map(|[i, j, k]| (p[j] - p[i]).cross(p[k] - p[i]).try_normalize());
        let facing: Vec<f32> = normals.iter().flatten().map(|n| n.dot(dir)).collect();
        let valid = facing.iter().all(|&f| f > 0.0);
        let min_facing = facing.iter().copied().fold(1.0f32, f32::min);
        let score = match normals {
            [Some(a), Some(b)] => a.dot(b),
            _ => 1.0,
        };
        (valid, score, min_facing)
    };
    let (va, sa, fa) = evaluate(&splits[0]);
    let (vb, sb, fb) = evaluate(&splits[1]);
    let pick = match (va, vb) {
        (true, true) => if sb > sa { 1 } else { 0 },
        (true, false) => 0,
        (false, true) => 1,
        (false, false) => if fb > fa { 1 } else { 0 },
    };

    for [i, j, k] in splits[pick] {
        // Two corners snapped onto one point: the triangle's other two edges
        // cancel, so dropping it leaves no hole. A sliver whose three distinct
        // corners merely snapped collinear must stay, or its edges open up.
        if p[i] == p[j] || p[j] == p[k] || p[k] == p[i] {
            continue;
        }
        let face = (p[j] - p[i]).cross(p[k] - p[i]).try_normalize().unwrap_or(dir);
        for corner in [i, j, k] {
            let v = &mut verts[quad[corner] as usize];
            let index = if v.sharp {
                push_vertex(surface, v.position, face, v.weights)
            } else {
                if v.emitted == u32::MAX {
                    v.emitted = push_vertex(surface, v.position, v.normal, v.weights);
                }
                v.emitted
            };
            surface.indices.push(index);
        }
    }
}

fn push_vertex(surface: &mut Surface, position: Vec3, normal: Vec3, weights: Weights) -> u32 {
    let index = surface.positions.len() as u32;
    surface.positions.push(position);
    surface.normals.push(normal);
    surface.weights.push(weights);
    index
}
