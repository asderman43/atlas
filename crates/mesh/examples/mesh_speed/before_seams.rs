//! The transition patches as they were at `c7250e7`: see `before.rs`.

use bevy_math::{Vec2, Vec3};

use atlas_voxel::{crossing_t, Sample, VoxelBuffer, Weights, APRON, CHANNELS};

use atlas_mesh::{transition::Sheet, Surface};

/// Polygons smaller than this (in fine cells²) are dropped: slivers where
/// the two contours nearly meet.
const MIN_AREA: f32 = 1e-6;

/// The samples of a node's buffer on its face `face` (`-x, +x, -y, +y,
/// -z, +z`) over its owned cells: `size − 2·APRON + 1` a side.
fn of_face(buffer: &VoxelBuffer, face: usize) -> Sheet {
    let size = buffer.size();
    let (axis, [u, v]) = (face / 2, plane_axes(face / 2));
    let plane = face_plane(face, size);
    let n = size - 2 * APRON + 1;
    let mut samples = Vec::with_capacity(n * n);
    for j in 0..n {
        for i in 0..n {
            let mut p = [0usize; 3];
            p[axis] = plane;
            p[u] = APRON + i;
            p[v] = APRON + j;
            samples.push(buffer.get(p[0], p[1], p[2]));
        }
    }
    Sheet { n, samples }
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
    pub corners: Vec<Vec2>,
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
    assert_eq!(coarse.n * 2 - 1, fine.n, "coarse samples sit on every other fine one");
    let mut pieces = Vec::new();
    for j in 0..coarse.n - 1 {
        for i in 0..coarse.n - 1 {
            coarse_cell(fine, coarse, i, j, &mut pieces);
        }
    }
    pieces
}

/// The patch's pieces in coarse cell `(i, j)`: its four fine cells.
fn coarse_cell(fine: &Sheet, coarse: &Sheet, i: usize, j: usize, out: &mut Vec<Piece>) {
    let (u0, v0) = (2 * i, 2 * j);
    // Nothing to do where all nine fine samples and the four coarse ones
    // are on one side.
    let first = fine.get(u0, v0).is_solid();
    let all_fine = (0..3).all(|b| (0..3).all(|a| fine.get(u0 + a, v0 + b).is_solid() == first));
    let all_coarse = [(0, 0), (1, 0), (1, 1), (0, 1)].iter().all(|&(a, b)| coarse.get(i + a, j + b).is_solid() == first);
    if all_fine && all_coarse {
        return;
    }
    let coarse_poly = cell_polygon(corners(coarse, i, j), Vec2::new(u0 as f32, v0 as f32), 2.0);
    let fine_polys: Vec<(Vec<Vec2>, Sample)> = [(0, 0), (1, 0), (0, 1), (1, 1)]
        .into_iter()
        .filter_map(|(a, b)| {
            let c = corners(fine, u0 + a, v0 + b);
            let poly = cell_polygon(c, Vec2::new((u0 + a) as f32, (v0 + b) as f32), 1.0)?;
            Some((poly, solid_corner(c)))
        })
        .collect();
    // Fine solid, coarse not.
    for (poly, solid) in &fine_polys {
        let parts = match &coarse_poly {
            Some(c) => subtract(poly.clone(), c),
            None => vec![poly.clone()],
        };
        out.extend(parts.into_iter().map(|corners| Piece { corners, solid: *solid, fine_solid: true }));
    }
    // Coarse solid, fine not.
    if let Some(c) = coarse_poly {
        let solid = solid_corner(corners(coarse, i, j));
        let mut parts = vec![c];
        for (poly, _) in &fine_polys {
            parts = parts.into_iter().flat_map(|p| subtract(p, poly)).collect();
        }
        out.extend(parts.into_iter().map(|corners| Piece { corners, solid, fine_solid: false }));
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
/// between them, walking round it. `None` if it has none.
fn cell_polygon(c: [Sample; 4], origin: Vec2, scale: f32) -> Option<Vec<Vec2>> {
    const AT: [Vec2; 4] = [Vec2::new(0.0, 0.0), Vec2::new(1.0, 0.0), Vec2::new(1.0, 1.0), Vec2::new(0.0, 1.0)];
    let mut poly = Vec::with_capacity(8);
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
    (poly.len() >= 3).then_some(poly)
}

/// Convex polygon `piece` minus convex polygon `cutter` (both
/// counter-clockwise), as convex polygons: what lies outside each of the
/// cutter's edges in turn, the rest going on to the next edge.
fn subtract(piece: Vec<Vec2>, cutter: &[Vec2]) -> Vec<Vec<Vec2>> {
    let mut out = Vec::new();
    let mut rest = piece;
    for k in 0..cutter.len() {
        let (a, b) = (cutter[k], cutter[(k + 1) % cutter.len()]);
        let outside = clip(&rest, a, b, false);
        if area(&outside) > MIN_AREA {
            out.push(outside);
        }
        rest = clip(&rest, a, b, true);
        if area(&rest) <= MIN_AREA {
            return out;
        }
    }
    // `rest` is inside the cutter: gone.
    out
}

/// The part of convex `poly` left of the line `a → b` (`left`), or right
/// of it (Sutherland–Hodgman, one edge).
fn clip(poly: &[Vec2], a: Vec2, b: Vec2, left: bool) -> Vec<Vec2> {
    let side = |p: Vec2| {
        let s = (b - a).perp_dot(p - a);
        if left { s } else { -s }
    };
    let mut out = Vec::with_capacity(poly.len() + 2);
    for k in 0..poly.len() {
        let (p, q) = (poly[k], poly[(k + 1) % poly.len()]);
        let (sp, sq) = (side(p), side(q));
        if sp >= 0.0 {
            out.push(p);
        }
        if (sp >= 0.0) != (sq >= 0.0) {
            out.push(p + (q - p) * (sp / (sp - sq)));
        }
    }
    out
}

/// A polygon's area (counter-clockwise: positive).
fn area(poly: &[Vec2]) -> f32 {
    if poly.len() < 3 {
        return 0.0;
    }
    (0..poly.len()).map(|k| poly[k].perp_dot(poly[(k + 1) % poly.len()])).sum::<f32>() * 0.5
}

/// Adds the patch on face `face` of `buffer`'s node (`-x, +x, -y, +y, -z,
/// +z`) against `coarse`, the coarser neighbour's samples on that plane, to
/// `surface` in buffer-local cells. Its triangles are flat (each corner its
/// own vertex, with the face's normal) and one-hot in the solid side's
/// material. Returns how many were added.
pub fn add_patch(surface: &mut Surface, buffer: &VoxelBuffer, face: usize, coarse: &Sheet) -> usize {
    let fine = of_face(buffer, face);
    let (axis, [u, v]) = (face / 2, plane_axes(face / 2));
    let plane = face_plane(face, buffer.size()) as f32;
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
    let before = surface.triangle_count();
    for piece in patch(&fine, coarse) {
        let normal = if piece.fine_solid { outward } else { -outward };
        let mut weights: Weights = [0.0; CHANNELS];
        if let Some(ch) = piece.solid.material().channel() {
            weights[ch] = 1.0;
        }
        let corners: Vec<Vec3> = piece.corners.iter().map(|&p| place(p)).collect();
        for k in 1..corners.len() - 1 {
            let mut tri = [corners[0], corners[k], corners[k + 1]];
            // Wound to face `normal`, the empty side (as the mesher winds).
            if (tri[1] - tri[0]).cross(tri[2] - tri[0]).dot(normal) < 0.0 {
                tri.swap(1, 2);
            }
            for p in tri {
                surface.indices.push(surface.positions.len() as u32);
                surface.positions.push(p);
                surface.normals.push(normal);
                surface.weights.push(weights);
            }
        }
    }
    surface.triangle_count() - before
}

