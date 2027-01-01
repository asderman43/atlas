//! Transition patches: closing the seam between a node and its neighbour
//! one level coarser across a face. This is Transvoxel's transition cell
//! (Lengyel 2010) at zero width: the cells are flattened into the face
//! plane, so neither mesh moves and no vertex data is added.
//!
//! **Why there is a gap.** Every mesh ends exactly on its node's faces
//! (`MeshOptions::chunk`). On a face plane shared by a fine node and a
//! coarse one, the fine mesh ends along the contour of the fine samples in
//! that plane; the coarse mesh along the contour of the coarse samples,
//! which sit on every other fine sample: what is thinner than their spacing
//! can lie between them. (Caves are carved at every step; none is left out.)
//! Between the two contours lies a gap, all of it in the plane.
//!
//! **The patch** is that gap, filled: the part of the plane where exactly
//! one side is solid. Where only the fine side is solid, rock ends at the
//! plane facing the coarse node's air, so the patch faces out of the fine
//! node; where only the coarse side is, it faces in. Its boundary is
//! exactly the two contours, so the fine mesh, the patch and the coarse
//! mesh together are closed, whatever the samples (no sign agreement is
//! needed, unlike Lengyel's tables).
//!
//! **How.** Per sheet cell, the solid part is one convex polygon: walking
//! round the cell, the solid corners and the contour crossings between
//! them (marching squares). Two solid corners on a diagonal join, which is
//! the mesher's rule too (`docs/design/transvoxel-face-ambiguity.md`: empty
//! corners are kept apart). Per coarse cell, the fine cells' polygons
//! minus the coarse one, and the coarse one minus the fine ones, are the
//! patch; the difference of convex polygons is cut out edge by edge
//! (`subtract`).
//!
//! The fine node builds the patches, one per face, for the game to show
//! only while the node across that face is one level coarser: it has its
//! fine samples, and the coarse samples on a face are few (a quarter as many, generated
//! at the coarse step by the world crate).

mod packed;
mod polygon;

pub use packed::packed_patch;
pub use polygon::Polygon;

use bevy_math::{Vec2, Vec3};

use atlas_voxel::{crossing_t, Sample, VoxelBuffer, Weights, APRON, CHANNELS};

use crate::Surface;

#[cfg(test)]
use polygon::area;
use polygon::subtract;

/// The six faces of a chunk, as bits of a mask: `-x, +x, -y, +y, -z, +z`.
pub const ALL_FACES: u8 = 0b11_1111;

/// A square grid of samples in a face plane, `u + n·v`: the plane's first
/// in-plane axis is `u`, its second `v` ([`plane_axes`]).
#[derive(Clone, Debug)]
pub struct Sheet {
    pub n: usize,
    pub samples: Vec<Sample>,
}

impl Sheet {
    pub fn get(&self, u: usize, v: usize) -> Sample {
        self.samples[u + self.n * v]
    }

    /// The samples of a node's buffer on its face `face` (`-x, +x, -y, +y,
    /// -z, +z`) over its owned cells: `size − 2·APRON + 1` a side.
    pub fn of_face(buffer: &VoxelBuffer, face: usize) -> Sheet {
        let size = buffer.size();
        let (axis, [u, v]) = (face / 2, plane_axes(face / 2));
        let plane = face_plane(face, size);
        let n = size - 2 * APRON + 1;
        let step = [1, size, size * size];
        let first = plane * step[axis] + APRON * (step[u] + step[v]);
        let mut samples = Vec::with_capacity(n * n);
        for j in 0..n {
            samples.extend(buffer.samples()[first + j * step[v]..].iter().step_by(step[u]).take(n));
        }
        Sheet { n, samples }
    }

    /// Its solid samples, a bit per `u` in a row per `v`. (At most 64 a side.)
    fn rows(&self) -> Vec<u64> {
        self.samples.chunks_exact(self.n).map(|row| row.iter().enumerate().fold(0, |b, (u, s)| b | (s.is_solid() as u64) << u)).collect()
    }
}

/// A face's in-plane axes, `u` then `v`, for the face across `axis`.
pub fn plane_axes(axis: usize) -> [usize; 2] {
    [(axis + 1) % 3, (axis + 2) % 3]
}

/// The buffer index of face `face`'s plane, in a buffer of `size`.
fn face_plane(face: usize, size: usize) -> usize {
    if face % 2 == 0 { APRON } else { size - APRON }
}

/// A convex polygon of the patch, counter-clockwise in `(u, v)`, in fine
/// cells from the sheet's first sample.
#[derive(Clone, Debug)]
pub struct Piece {
    pub corners: Polygon,
    /// The solid side's sample (for its material).
    pub solid: Sample,
    /// Solid on the fine side (it faces the coarse node), else on the
    /// coarse side (it faces the fine node).
    pub fine_solid: bool,
}

/// The patch between a fine sheet (`n` a side) and the coarse sheet on the
/// same plane (`(n + 1) / 2` a side, its sample `(i, j)` on fine `(2i,
/// 2j)`).
pub fn patch(fine: &Sheet, coarse: &Sheet) -> Vec<Piece> {
    let mut pieces = Vec::new();
    each_piece(fine, coarse, |corners, solid, fine_solid| pieces.push(Piece { corners: *corners, solid, fine_solid }));
    pieces
}

/// [`patch`], a piece at a time: its corners, solid sample, and whether that is on the fine side.
fn each_piece(fine: &Sheet, coarse: &Sheet, mut out: impl FnMut(&Polygon, Sample, bool)) {
    assert_eq!(coarse.n * 2 - 1, fine.n, "coarse samples sit on every other fine one");
    let (fine_rows, coarse_rows) = (fine.rows(), coarse.rows());
    let cells = u64::MAX >> (64 - 2 * (coarse.n - 1)) & EVEN;
    for j in 0..coarse.n - 1 {
        // Nothing to do where all nine fine samples and the four coarse ones are on one side.
        let f = &fine_rows[2 * j..][..3];
        let c = [apart(coarse_rows[j]), apart(coarse_rows[j + 1])];
        let (all, some) = (f[0] & f[1] & f[2], f[0] | f[1] | f[2]);
        let (all, some) = (all & all >> 1 & all >> 2, some | some >> 1 | some >> 2);
        let (all_c, some_c) = (c[0] & c[1], c[0] | c[1]);
        let (all_c, some_c) = (all_c & all_c >> 2, some_c | some_c >> 2);
        let mut left = cells & !(all & all_c) & (some | some_c);
        while left != 0 {
            coarse_cell(fine, coarse, left.trailing_zeros() as usize / 2, j, &mut out);
            left &= left - 1;
        }
    }
}

const EVEN: u64 = 0x5555_5555_5555_5555;

/// The lower 32 bits, bit `i` at `2 i`.
fn apart(bits: u64) -> u64 {
    let mut b = bits & 0xffff_ffff;
    for (shift, mask) in [(16, 0x0000_ffff_0000_ffff), (8, 0x00ff_00ff_00ff_00ff), (4, 0x0f0f_0f0f_0f0f_0f0f), (2, 0x3333_3333_3333_3333), (1, EVEN)] {
        b = (b | b << shift) & mask;
    }
    b
}

/// The patch's pieces in coarse cell `(i, j)`: its four fine cells.
fn coarse_cell(fine: &Sheet, coarse: &Sheet, i: usize, j: usize, out: &mut impl FnMut(&Polygon, Sample, bool)) {
    let (u0, v0) = (2 * i, 2 * j);
    let coarse_corners = corners(coarse, i, j);
    let mut coarse_poly = Polygon::NONE;
    fill_polygon(coarse_corners, Vec2::new(u0 as f32, v0 as f32), 2.0, &mut coarse_poly);
    let mut fine_polys = [(Polygon::NONE, Sample::AIR); 4];
    for ((poly, solid), (a, b)) in fine_polys.iter_mut().zip([(0, 0), (1, 0), (0, 1), (1, 1)]) {
        let c = corners(fine, u0 + a, v0 + b);
        fill_polygon(c, Vec2::new((u0 + a) as f32, (v0 + b) as f32), 1.0, poly);
        if !poly.is_empty() {
            *solid = solid_corner(c);
        }
    }
    // Fine solid, coarse not.
    for (poly, solid) in fine_polys.iter().filter(|(p, _)| !p.is_empty()) {
        let mut out = |corners: &Polygon| out(corners, *solid, true);
        if coarse_poly.is_empty() {
            out(poly);
        } else {
            subtract(poly, &coarse_poly, out);
        }
    }
    // Coarse solid, fine not.
    if !coarse_poly.is_empty() {
        let solid = solid_corner(coarse_corners);
        without(&coarse_poly, &fine_polys, &mut |corners| out(corners, solid, false));
    }
}

/// What the polygons leave of `poly`, taken off one after another.
fn without(poly: &Polygon, off: &[(Polygon, Sample)], out: &mut dyn FnMut(&Polygon)) {
    match off {
        [] => out(poly),
        [(cutter, _), rest @ ..] if cutter.is_empty() => without(poly, rest, out),
        [(cutter, _), rest @ ..] => subtract(poly, cutter, |part| without(part, rest, out)),
    }
}

/// A cell's samples, counter-clockwise from `(u, v)`: `(0,0) (1,0) (1,1)
/// (0,1)`.
fn corners(sheet: &Sheet, u: usize, v: usize) -> [Sample; 4] {
    [sheet.get(u, v), sheet.get(u + 1, v), sheet.get(u + 1, v + 1), sheet.get(u, v + 1)]
}

/// A solid corner of a cell with one.
fn solid_corner(c: [Sample; 4]) -> Sample {
    *c.iter().find(|s| s.is_solid()).expect("a cell with a solid part")
}

/// The solid part of a cell (corners counter-clockwise, at `origin`,
/// `scale` fine cells a side): its solid corners and the contour crossings
/// between them, walking round it. Nothing if it has none.
fn fill_polygon(c: [Sample; 4], origin: Vec2, scale: f32, poly: &mut Polygon) {
    const AT: [Vec2; 4] = [Vec2::new(0.0, 0.0), Vec2::new(1.0, 0.0), Vec2::new(1.0, 1.0), Vec2::new(0.0, 1.0)];
    poly.clear();
    for k in 0..4 {
        let next = (k + 1) % 4;
        if c[k].is_solid() {
            poly.push(origin + AT[k] * scale);
        }
        if c[k].is_solid() != c[next].is_solid() {
            // Measured from the edge's lower sample, as the mesher does
            // (`flying_edges::edge_vertex`), so the points are its vertices.
            let (lo, hi) = if k < 2 { (k, next) } else { (next, k) };
            let t = crossing_t(c[lo].density(), c[hi].density());
            poly.push(origin + (AT[lo] + (AT[hi] - AT[lo]) * t) * scale);
        }
    }
}

/// [`fill_polygon`]'s, or `None`.
#[cfg(test)]
fn cell_polygon(c: [Sample; 4], origin: Vec2, scale: f32) -> Option<Polygon> {
    let mut poly = Polygon::NONE;
    fill_polygon(c, origin, scale, &mut poly);
    (poly.len() >= 3).then_some(poly)
}

/// Adds the patch on face `face` of `buffer`'s node (`-x, +x, -y, +y, -z,
/// +z`) against `coarse`, the coarser neighbour's samples on that plane, to
/// `surface` in buffer-local cells. Its triangles are flat (each corner its
/// own vertex, with the face's normal) and one-hot in the solid side's
/// material. Returns how many were added.
pub fn add_patch(surface: &mut Surface, buffer: &VoxelBuffer, face: usize, coarse: &Sheet) -> usize {
    let before = surface.triangle_count();
    each_triangle(&Sheet::of_face(buffer, face), coarse, buffer.size(), face, |tri, normal, solid| {
        let mut weights: Weights = [0.0; CHANNELS];
        if let Some(ch) = solid.material().channel() {
            weights[ch] = 1.0;
        }
        for p in tri {
            surface.indices.push(surface.positions.len() as u32);
            surface.positions.push(p);
            surface.normals.push(normal);
            surface.gradients.push(normal);
            surface.weights.push(weights);
        }
    });
    surface.triangle_count() - before
}

/// The triangles of the patch on face `face` of a node of `size` samples a side, in buffer-local
/// cells, each with its normal and a sample of the rock it bounds.
fn each_triangle(fine: &Sheet, coarse: &Sheet, size: usize, face: usize, mut out: impl FnMut([Vec3; 3], Vec3, Sample)) {
    let (axis, [u, v]) = (face / 2, plane_axes(face / 2));
    let plane = face_plane(face, size) as f32;
    // Out of the node, across the face.
    let mut outward = Vec3::ZERO;
    outward[axis] = if face % 2 == 0 { -1.0 } else { 1.0 };
    let place = |p: Vec2| {
        let mut q = Vec3::ZERO;
        q[axis] = plane;
        q[u] = APRON as f32 + p.x;
        q[v] = APRON as f32 + p.y;
        q
    };
    each_piece(fine, coarse, |corners, solid, fine_solid| {
        let normal = if fine_solid { outward } else { -outward };
        for k in 1..corners.len() - 1 {
            let mut tri = [place(corners[0]), place(corners[k]), place(corners[k + 1])];
            // Wound to face `normal`, the empty side (as the mesher winds).
            if (tri[1] - tri[0]).cross(tri[2] - tri[0]).dot(normal) < 0.0 {
                tri.swap(1, 2);
            }
            out(tri, normal, solid);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::flying_edges;
    use atlas_voxel::{density_from_distance, Material, CHUNK};
    use bevy_math::IVec3;
    use bevy_platform::collections::HashMap;

    /// The chunks the game has, and the coarser ones.
    const SIZES: [usize; 2] = [CHUNK, 34];

    /// A wavy ground with a tunnel through the seam plane (`x = size − 2`), as a
    /// density at world `p` sampled `step` apart, over nodes of `size` samples a side.
    fn field(p: Vec3, step: f32, size: usize) -> Sample {
        // The shapes are given for 64.
        let (p, step) = (p * (64.0 / size as f32), step * (64.0 / size as f32));
        let ground = 30.0 + 7.0 * (p.x / 9.0).sin() + 5.0 * (p.z / 6.0).cos() - p.y;
        let tunnel = ((p.y - 22.0).powi(2) + (p.z - 31.0).powi(2)).sqrt() - 4.5;
        // Solid under the ground and outside the tunnel.
        let d = ground.min(tunnel);
        let material = if p.y > 26.0 { Material::Grass } else { Material::Stone };
        Sample::new(density_from_distance(d / step), material)
    }

    /// A node's buffer: sample `i` at world `origin + i·step`.
    fn buffer(size: usize, origin: IVec3, step: i32, f: impl Fn(Vec3, f32, usize) -> Sample) -> VoxelBuffer {
        let mut samples = Vec::with_capacity(size * size * size);
        for z in 0..size {
            for y in 0..size {
                for x in 0..size {
                    let p = origin + IVec3::new(x as i32, y as i32, z as i32) * step;
                    samples.push(f(p.as_vec3(), step as f32, size));
                }
            }
        }
        VoxelBuffer::from_samples(samples, size)
    }

    /// The first sample of the coarse node across the fine node's `+x` face: it owns world `x` from
    /// `size − 2` on, its lattice on every other fine sample of the face.
    fn coarse_origin(size: usize) -> IVec3 {
        IVec3::new(size as i32 - 6, -2, -2)
    }

    fn coarse_sheet(coarse: &VoxelBuffer) -> Sheet {
        // Its samples on the plane over the fine face: buffer x = 2, y and z from 2
        // to half the fine face on.
        let n = (coarse.size() - 2 * APRON) / 2 + 1;
        let mut samples = Vec::with_capacity(n * n);
        for j in 0..n {
            for i in 0..n {
                // u = y, v = z for faces across x.
                samples.push(coarse.get(APRON, APRON + i, APRON + j));
            }
        }
        Sheet { n, samples }
    }

    /// Quantised world position.
    fn key(p: Vec3) -> IVec3 {
        (p * 1024.0).round().as_ivec3()
    }

    /// Every triangle of the three meshes with a side in the seam plane
    /// over the fine face's inside, as directed edges between quantised
    /// points, edges split at any point of another lying on them (the
    /// patch's pieces meet with T-junctions): each must have its reverse.
    fn assert_closed(size: usize, fine: &Surface, coarse: &Surface, patch: &Surface) {
        let mut edges: Vec<(IVec3, IVec3)> = Vec::new();
        let far = Vec3::splat((size - APRON) as f32);
        let plane = key(far).x;
        let (lo, hi) = (key(Vec3::splat(APRON as f32)).y, key(far).y);
        let mut add = |s: &Surface, to_world: &dyn Fn(Vec3) -> Vec3| {
            for t in s.indices.as_chunks::<3>().0 {
                let p = t.map(|i| key(to_world(s.positions[i as usize])));
                for k in 0..3 {
                    let (a, b) = (p[k], p[(k + 1) % 3]);
                    let on = |q: IVec3| q.x == plane && q.y >= lo && q.y <= hi && q.z >= lo && q.z <= hi;
                    // Along the face's border the neighbours aren't here.
                    let border = [lo, hi].iter().any(|&w| (a.y == w && b.y == w) || (a.z == w && b.z == w));
                    if a != b && on(a) && on(b) && !border {
                        edges.push((a, b));
                    }
                }
            }
        };
        add(fine, &|p| p);
        add(coarse, &|p| coarse_origin(size).as_vec3() + p * 2.0);
        add(patch, &|p| p);
        // Split each edge at the points lying on it.
        let points: Vec<IVec3> = edges.iter().flat_map(|&(a, b)| [a, b]).collect::<bevy_platform::collections::HashSet<_>>().into_iter().collect();
        let mut count: HashMap<(IVec3, IVec3), i32> = HashMap::default();
        for &(a, b) in &edges {
            let (af, d) = (a.as_vec3(), (b - a).as_vec3());
            let mut on: Vec<(f32, IVec3)> = points
                .iter()
                .filter(|&&q| q != a && q != b)
                .filter_map(|&q| {
                    let t = (q.as_vec3() - af).dot(d) / d.length_squared();
                    let off = (af + d * t - q.as_vec3()).length();
                    (t > 0.0 && t < 1.0 && off < 2.0).then_some((t, q))
                })
                .collect();
            on.sort_by(|x, y| x.0.total_cmp(&y.0));
            let chain: Vec<IVec3> = std::iter::once(a).chain(on.into_iter().map(|(_, q)| q)).chain(std::iter::once(b)).collect();
            for w in chain.windows(2) {
                *count.entry((w[0], w[1])).or_default() += 1;
            }
        }
        let open: Vec<_> = count.iter().filter(|(&(a, b), &n)| count.get(&(b, a)).copied().unwrap_or(0) != n).map(|(e, _)| *e).take(5).collect();
        assert!(open.is_empty(), "{} directed edges unmatched in the seam plane, e.g. {:?}", count.iter().filter(|(&(a, b), &n)| count.get(&(b, a)).copied().unwrap_or(0) != n).count(), open);
    }

    fn fine_and_coarse(size: usize, coarse_field: impl Fn(Vec3, f32, usize) -> Sample) -> (VoxelBuffer, VoxelBuffer) {
        (buffer(size, IVec3::ZERO, 1, field), buffer(size, coarse_origin(size), 2, coarse_field))
    }

    #[test]
    fn the_patch_closes_the_seam_to_a_coarser_node() {
        for size in SIZES {
            let (fine, coarse) = fine_and_coarse(size, field);
            let fine_mesh = flying_edges::mesh_chunk(&fine);
            let coarse_mesh = flying_edges::mesh_chunk(&coarse);
            let mut patch = Surface::default();
            let n = add_patch(&mut patch, &fine, 1, &coarse_sheet(&coarse));
            assert!(n > 0, "{size} a side: the contours differ, so there is a gap to fill");
            assert_closed(size, &fine_mesh, &coarse_mesh, &patch);
        }
    }

    #[test]
    fn the_patch_closes_the_seam_whatever_the_coarse_samples() {
        // Coarse samples unrelated to the fine ones: noise, so signs
        // disagree everywhere, as caves only the fine level has do.
        for size in SIZES {
            let (fine, coarse) = fine_and_coarse(size, |p, _, _| {
                let h = (p.x as i32).wrapping_mul(73_856_093) ^ (p.y as i32).wrapping_mul(19_349_663) ^ (p.z as i32).wrapping_mul(83_492_791);
                Sample::new((h as u32 >> 8) as u8, Material::Stone)
            });
            let mut patch = Surface::default();
            add_patch(&mut patch, &fine, 1, &coarse_sheet(&coarse));
            assert_closed(size, &flying_edges::mesh_chunk(&fine), &flying_edges::mesh_chunk(&coarse), &patch);
        }
    }

    #[test]
    fn no_patch_where_both_sides_agree_everywhere() {
        for size in SIZES {
            let sheet = |n: usize, solid: bool| Sheet { n, samples: vec![Sample::new(if solid { 255 } else { 0 }, Material::Stone); n * n] };
            let cells = size - 2 * APRON;
            let all = |solid| sheet(cells + 1, solid);
            let coarse = |solid| sheet(cells / 2 + 1, solid);
            assert!(patch(&all(true), &coarse(true)).is_empty());
            assert!(patch(&all(false), &coarse(false)).is_empty());
            // One side solid, the other not: the whole face, facing the air.
            let whole = patch(&all(true), &coarse(false));
            assert!((whole.iter().map(|p| area(&p.corners)).sum::<f32>() - (cells * cells) as f32).abs() < 1e-2, "{size} a side");
            assert!(whole.iter().all(|p| p.fine_solid));
        }
    }

    #[test]
    fn diagonal_solid_corners_join_as_the_mesher_joins_them() {
        // Solid on one diagonal: one hexagon (the solid joins), not two
        // triangles.
        let s = |solid: bool| Sample::new(if solid { 200 } else { 50 }, Material::Stone);
        let poly = cell_polygon([s(true), s(false), s(true), s(false)], Vec2::ZERO, 1.0).unwrap();
        assert_eq!(poly.len(), 6);
        assert!(area(&poly) > 0.5);
    }
}
