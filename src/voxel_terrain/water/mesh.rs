//! The water mesh: per wet cell a surface (flat on settled water, tilted
//! where it flows) and vertical curtains toward dry cells (falls, the ends
//! of streams), each clipped to the cell's empty space *by the terrain
//! mesh's own triangles*.
//!
//! Flying edges puts one vertex on each cut grid edge at `crossing_t`, so
//! the terrain inside a cell is known exactly from its eight samples: this
//! module recomputes those vertices the same way and cuts the water against
//! the same triangles. Where water meets the shore its vertices lie on the
//! terrain triangles' edges, so the water ends exactly on the ground.
//!
//! # Surface
//!
//! The water surface over cell `c` is the bilinear `H(u, v)` of its four
//! corner heights (Minecraft's: the average of the cells round the corner,
//! sources and falls weighing ten times, dry open cells pulling it down,
//! full under water). `f(p) = p.y − H(p)`; a terrain vertex is *above* when
//! `f ≥ 0` (the surface taken a hair below a tie). Every terrain triangle
//! with vertices on both sides is cut by a segment between the crossings
//! on its two cut edges, oriented by which side its lone vertex is on (the
//! empty side on the left). The segments chain by the triangle edges they
//! share into paths from cell face to cell face; walking the cell's
//! perimeter between them, through the empty corners, closes the empty
//! parts of the cell into polygons, ear-clipped. Closed loops inside the
//! cell (a diagonal solid tube through the surface) bound solid and are
//! dropped.
//!
//! A crossing on a triangle edge lying in a cell face depends only on that
//! face's samples and corner heights, computed in a canonical order, so the
//! two cells sharing a face put it at the same point: water meshes of
//! neighbouring cells (and chunks) meet exactly.
//!
//! # Curtains
//!
//! On each side face toward an open dry cell, a vertical quad from the
//! cell's floor to the surface (to the cell's top under water: a fall),
//! intersected with the face's empty pieces (marching squares on its four
//! corners with the terrain's cut points; empty corners kept apart, as the
//! triangle table does), each convex.

use bevy::math::{IVec3, Vec2, Vec3};

use super::sim::{Ground, Water, WaterSim};
use crate::voxel_terrain::isosurface::{
    flying_edges::crossing_t,
    tables::{EDGE_VERTEX_INDICES, TRIANGLE_TABLE},
    ISO,
};

/// Lowest a surface corner sits above its cell's floor, so the surface
/// stays inside its cell.
const FLOOR: f32 = 1.0 / 64.0;

/// A water mesh, in the ground's sample coordinates.
#[derive(Clone, Debug, Default)]
pub struct WaterMesh {
    pub positions: Vec<Vec3>,
    pub normals: Vec<Vec3>,
    /// Where the water moves (units/s direction): along the surface for
    /// surfaces, straight down for falls; zero on settled water.
    pub flow: Vec<Vec3>,
    pub indices: Vec<u32>,
}

impl WaterMesh {
    pub fn triangles(&self) -> usize {
        self.indices.len() / 3
    }

    /// Bytes of its vertex and index data.
    pub fn memory(&self) -> usize {
        self.positions.len() * 36 + self.indices.len() * 4
    }

    fn polygon(&mut self, points: &[Vec3], flow: Vec3, up: Option<Vec3>) {
        if points.len() < 3 {
            return;
        }
        let base = self.positions.len() as u32;
        // Ear clipping in the plane the polygon is drawn in.
        let normal = newell(points);
        let Some(normal) = normal.try_normalize() else { return };
        let (a, b) = normal.any_orthonormal_pair();
        let flat: Vec<Vec2> = points.iter().map(|p| Vec2::new(p.dot(a), p.dot(b))).collect();
        let tris = ear_clip(&flat);
        for p in points {
            self.positions.push(*p);
            self.normals.push(normal);
            self.flow.push(flow);
        }
        let want = up.unwrap_or(normal);
        for [i, j, k] in tris {
            let (pi, pj, pk) = (points[i], points[j], points[k]);
            let n = (pj - pi).cross(pk - pi);
            if n.dot(want) >= 0.0 {
                self.indices.extend([base + i as u32, base + j as u32, base + k as u32]);
            } else {
                self.indices.extend([base + i as u32, base + k as u32, base + j as u32]);
            }
        }
        if up.is_some_and(|u| normal.dot(u) < 0.0) {
            for n in &mut self.normals[base as usize..] {
                *n = -*n;
            }
        }
    }
}

/// Newell's normal of a polygon (any winding, any shape).
fn newell(points: &[Vec3]) -> Vec3 {
    let mut n = Vec3::ZERO;
    for i in 0..points.len() {
        let (p, q) = (points[i], points[(i + 1) % points.len()]);
        n += Vec3::new((p.y - q.y) * (p.z + q.z), (p.z - q.z) * (p.x + q.x), (p.x - q.x) * (p.y + q.y));
    }
    n
}

fn cross2(a: Vec2, b: Vec2) -> f32 {
    a.x * b.y - a.y * b.x
}

/// Triangulates a simple polygon (either winding) by ear clipping.
fn ear_clip(points: &[Vec2]) -> Vec<[usize; 3]> {
    let n = points.len();
    let area: f32 = (0..n).map(|i| cross2(points[i], points[(i + 1) % n])).sum();
    let sign = if area >= 0.0 { 1.0 } else { -1.0 };
    let mut left: Vec<usize> = (0..n).collect();
    let mut out = Vec::with_capacity(n - 2);
    let mut guard = 0;
    while left.len() > 3 && guard < n * n {
        guard += 1;
        let m = left.len();
        let mut clipped = false;
        for k in 0..m {
            let (i, j, l) = (left[(k + m - 1) % m], left[k], left[(k + 1) % m]);
            let (a, b, c) = (points[i], points[j], points[l]);
            if sign * cross2(b - a, c - b) <= 0.0 {
                continue;
            }
            let inside = left.iter().any(|&o| {
                if o == i || o == j || o == l {
                    return false;
                }
                let p = points[o];
                if p == a || p == b || p == c {
                    return false;
                }
                sign * cross2(b - a, p - a) > 0.0 && sign * cross2(c - b, p - b) > 0.0 && sign * cross2(a - c, p - c) > 0.0
            });
            if !inside {
                out.push([i, j, l]);
                left.remove(k);
                clipped = true;
                break;
            }
        }
        if !clipped {
            // Degenerate (collinear runs): fan what is left.
            break;
        }
    }
    for k in 1..left.len().saturating_sub(1) {
        out.push([left[0], left[k], left[k + 1]]);
    }
    out
}

/// A terrain vertex's grid edge, world-unique: axis and low sample.
type EdgeKey = ([i32; 3], u8);

/// The cell's corner `i` (x bit 0, y bit 1, z bit 2).
fn corner(i: usize) -> IVec3 {
    IVec3::new(i as i32 & 1, i as i32 >> 1 & 1, i as i32 >> 2 & 1)
}

/// Local edge `e`: its axis and low corner.
fn edge(e: usize) -> (usize, IVec3) {
    let (a, b) = EDGE_VERTEX_INDICES[e];
    let axis = (a ^ b).trailing_zeros() as usize;
    (axis, corner(a.min(b)))
}

/// The side face (0: z low, 1: x high, 2: z high, 3: x low, counter-clockwise
/// seen from above as the perimeter runs) both local edges lie in, if any.
fn shared_side(e1: usize, e2: usize) -> Option<usize> {
    let on = |e: usize, axis: usize, side: i32| {
        let (a, b) = EDGE_VERTEX_INDICES[e];
        corner(a)[axis] == side && corner(b)[axis] == side
    };
    [(2, 0), (0, 1), (2, 1), (0, 0)].iter().position(|&(axis, side)| on(e1, axis, side) && on(e2, axis, side))
}

/// Where along side `side`'s perimeter run cell-local `(x, z)` is.
fn perimeter(side: usize, x: f32, z: f32) -> f32 {
    [x, z, 1.0 - x, 1.0 - z][side]
}

/// Perimeter corners `(x, z)`: corner `k` starts side `k`.
const PERIMETER: [(i32, i32); 4] = [(0, 0), (1, 0), (1, 1), (0, 1)];

/// One cell, its samples and terrain vertices read.
struct Cell {
    base: IVec3,
    density: [u8; 8],
    case: usize,
    /// Per local edge: the terrain vertex, if the edge is cut.
    verts: [Option<(Vec3, EdgeKey)>; 12],
}

impl Cell {
    fn read(ground: &impl Ground, base: IVec3) -> Cell {
        let at = |p: IVec3| ground.density(p.x as u32, p.y as u32, p.z as u32);
        let density = std::array::from_fn(|i| at(base + corner(i)));
        let case = (0..8).filter(|&i| density[i] <= ISO).fold(0, |c, i| c | 1 << i);
        let verts = std::array::from_fn(|e| {
            let (axis, lo) = edge(e);
            let p = base + lo;
            let mut far = p;
            far[axis] += 1;
            let (a, b) = (at(p), at(far));
            ((a > ISO) != (b > ISO)).then(|| {
                // Exactly as `flying_edges::edge_vertex` places it.
                let mut position = p.as_vec3();
                position[axis] += crossing_t(a, b);
                (position, (p.to_array(), axis as u8))
            })
        });
        Cell { base, density, case, verts }
    }

    fn solid(&self, i: usize) -> bool {
        self.density[i] > ISO
    }

    fn triangles(&self) -> impl Iterator<Item = [usize; 3]> + '_ {
        TRIANGLE_TABLE[self.case]
            .as_chunks::<3>()
            .0
            .iter()
            .take_while(|t| t[0] >= 0)
            .map(|t| t.map(|e| e as usize))
    }
}

/// The water surface over a cell: absolute heights at its corners
/// `(x, z)` = (0,0), (1,0), (0,1), (1,1).
#[derive(Clone, Copy, Debug)]
pub struct Heights(pub [f32; 4]);

impl Heights {
    fn at(&self, base: IVec3, p: Vec3) -> f32 {
        let (u, v) = (p.x - base.x as f32, p.z - base.z as f32);
        let [h00, h10, h01, h11] = self.0;
        let (lo, hi) = (h00 * (1.0 - u) + h10 * u, h01 * (1.0 - u) + h11 * u);
        lo * (1.0 - v) + hi * v
    }

    fn corner(&self, x: i32, z: i32) -> f32 {
        self.0[(x + 2 * z) as usize]
    }
}

/// Where segment `p → q` (in canonical order: callers sort by key) meets
/// the surface: `f` is quadratic along it (the bilinear surface).
fn crossing(cell: &Cell, h: &Heights, p: Vec3, q: Vec3) -> Vec3 {
    let f = |s: f32| {
        let x = p + (q - p) * s;
        x.y - h.at(cell.base, x)
    };
    let (f0, f1) = (f(0.0), f(1.0));
    if f0 == 0.0 {
        return p;
    }
    if f1 == 0.0 {
        return q;
    }
    // f(s) = a s² + b s + c, with H = A + B u + C v + D u v.
    let [h00, h10, h01, h11] = h.0;
    let (bb, cc, dd) = (h10 - h00, h01 - h00, h11 - h10 - h01 + h00);
    let (u0, v0) = (p.x - cell.base.x as f32, p.z - cell.base.z as f32);
    let d = q - p;
    let a = -dd * d.x * d.z;
    let b = d.y - bb * d.x - cc * d.z - dd * (u0 * d.z + v0 * d.x);
    let c = f0;
    let linear = f0 / (f0 - f1);
    let mut s = if a.abs() < 1e-7 {
        if b.abs() > 1e-12 { -c / b } else { linear }
    } else {
        let disc = (b * b - 4.0 * a * c).max(0.0).sqrt();
        // The stable pair of roots.
        let qq = -0.5 * (b + b.signum() * disc);
        let roots = [qq / a, if qq != 0.0 { c / qq } else { linear }];
        roots.into_iter().filter(|s| (-1e-4..=1.0 + 1e-4).contains(s)).min_by(|x, y| (x - linear).abs().total_cmp(&(y - linear).abs())).unwrap_or(linear)
    };
    // One Newton step on the real f, to polish.
    let slope = 2.0 * a * s + b;
    if slope.abs() > 1e-6 {
        s -= f(s) / slope;
    }
    // On the terrain's edge exactly (its y a hair off the surface at most).
    p + (q - p) * s.clamp(0.0, 1.0)
}

/// Whether the column at perimeter corner `(x, z)` is empty at the
/// surface's height there.
fn corner_empty(cell: &Cell, h: &Heights, x: i32, z: i32) -> bool {
    let (lo, hi) = ((x + 4 * z) as usize, (x + 4 * z + 2) as usize);
    let (a, b) = (cell.density[lo], cell.density[hi]);
    let (sa, sb) = (a > ISO, b > ISO);
    if sa == sb {
        return !sa;
    }
    let yc = cell.base.y as f32 + crossing_t(a, b);
    if h.corner(x, z) <= yc { !sa } else { !sb }
}

/// A segment of the surface's cut: from and to the triangle edges (local
/// edge pairs, sorted) it crosses.
struct Segment {
    from: (usize, usize),
    to: (usize, usize),
    a: Vec3,
    b: Vec3,
}

/// The empty parts of a cell at the surface, as polygons (3D points on the
/// surface). `None` if the cut didn't close up (it shouldn't happen).
fn surface_polygons(cell: &Cell, h: &Heights) -> Option<Vec<Vec<Vec3>>> {
    let above = |e: usize| {
        let (p, _) = cell.verts[e].unwrap();
        p.y >= h.at(cell.base, p)
    };
    let cut = |e1: usize, e2: usize| {
        let ((p, kp), (q, kq)) = (cell.verts[e1].unwrap(), cell.verts[e2].unwrap());
        if kp <= kq { crossing(cell, h, p, q) } else { crossing(cell, h, q, p) }
    };
    let key = |a: usize, b: usize| (a.min(b), a.max(b));
    let mut segments = Vec::new();
    for t in cell.triangles() {
        let ab = t.map(above);
        if ab.iter().all(|&x| x) || ab.iter().all(|&x| !x) {
            continue;
        }
        let lone = (0..3).find(|&i| ab[i] != ab[(i + 1) % 3] && ab[i] != ab[(i + 2) % 3]).unwrap();
        let (l, next, prev) = (t[lone], t[(lone + 1) % 3], t[(lone + 2) % 3]);
        let (a, b) = (cut(l, next), cut(prev, l));
        let (ka, kb) = (key(l, next), key(prev, l));
        segments.push(if ab[lone] { Segment { from: ka, to: kb, a, b } } else { Segment { from: kb, to: ka, a: b, b: a } });
    }
    let local = |p: Vec3| (p.x - cell.base.x as f32, p.z - cell.base.z as f32);
    if segments.is_empty() {
        return Some(if corner_empty(cell, h, 0, 0) { vec![square(cell, h)] } else { vec![] });
    }
    // Chains: from a segment no other ends at.
    let mut chains: Vec<Vec<usize>> = Vec::new();
    for (i, s) in segments.iter().enumerate() {
        if segments.iter().any(|o| o.to == s.from) {
            continue;
        }
        let mut chain = vec![i];
        while let Some(next) = segments.iter().position(|o| o.from == segments[*chain.last().unwrap()].to) {
            if chain.len() > segments.len() {
                return None;
            }
            chain.push(next);
        }
        chains.push(chain);
    }
    if chains.is_empty() {
        // Only closed loops: solid islands in water, or the reverse.
        return Some(if corner_empty(cell, h, 0, 0) { vec![square(cell, h)] } else { vec![] });
    }
    // Chain ends on the perimeter: (side, run, is_start, chain).
    let mut ends = Vec::new();
    for (ci, chain) in chains.iter().enumerate() {
        let (first, last) = (&segments[chain[0]], &segments[*chain.last().unwrap()]);
        for (k, p, start) in [(first.from, first.a, true), (last.to, last.b, false)] {
            let side = shared_side(k.0, k.1)?;
            let (x, z) = local(p);
            ends.push((side, perimeter(side, x, z), start, ci));
        }
    }
    ends.sort_by(|a, b| (a.0, a.1).partial_cmp(&(b.0, b.1)).unwrap());
    let mut done = vec![false; chains.len()];
    let mut polygons = Vec::new();
    for c0 in 0..chains.len() {
        if done[c0] {
            continue;
        }
        let mut poly = Vec::new();
        let mut cur = c0;
        while !done[cur] {
            done[cur] = true;
            for &s in &chains[cur] {
                push_distinct(&mut poly, segments[s].a);
            }
            push_distinct(&mut poly, segments[*chains[cur].last().unwrap()].b);
            let j = ends.iter().position(|e| !e.2 && e.3 == cur)?;
            let next = ends[(j + 1) % ends.len()];
            if !next.2 {
                return None;
            }
            let (s0, u0) = (ends[j].0, ends[j].1);
            let (s1, u1) = (next.0, next.1);
            let mut n = (s1 + 4 - s0) % 4;
            if n == 0 && u1 < u0 {
                n = 4;
            }
            for k in s0 + 1..=s0 + n {
                let (x, z) = PERIMETER[k % 4];
                if !corner_empty(cell, h, x, z) {
                    return None;
                }
                push_distinct(&mut poly, corner_point(cell, h, x, z));
            }
            cur = next.3;
        }
        if poly.len() > 1 && poly[0] == *poly.last().unwrap() {
            poly.pop();
        }
        polygons.push(poly);
    }
    Some(polygons)
}

fn push_distinct(poly: &mut Vec<Vec3>, p: Vec3) {
    if poly.last() != Some(&p) {
        poly.push(p);
    }
}

fn corner_point(cell: &Cell, h: &Heights, x: i32, z: i32) -> Vec3 {
    let b = cell.base.as_vec3();
    Vec3::new(b.x + x as f32, h.corner(x, z), b.z + z as f32)
}

fn square(cell: &Cell, h: &Heights) -> Vec<Vec3> {
    PERIMETER.iter().map(|&(x, z)| corner_point(cell, h, x, z)).collect()
}

/// The empty pieces of side face `side` (as in [`shared_side`]), each
/// convex, as 2D points (run along the face, y).
fn face_pieces(cell: &Cell, side: usize) -> Vec<Vec<Vec2>> {
    // The face's corners in order round it: (along, up).
    let (axis, at) = [(2, 0), (0, 1), (2, 1), (0, 0)][side];
    let along = if axis == 2 { 0 } else { 2 };
    let corner_of = |u: i32, v: i32| {
        let mut c = IVec3::ZERO;
        c[axis] = at;
        c[along] = u;
        c.y = v;
        (c.x + 2 * c.y + 4 * c.z) as usize
    };
    let ring = [(0, 0), (1, 0), (1, 1), (0, 1)];
    let ids = ring.map(|(u, v)| corner_of(u, v));
    let empty = ids.map(|i| !cell.solid(i));
    let point = |u: i32, v: i32| Vec2::new(u as f32, v as f32 + cell.base.y as f32);
    // The terrain's cut point between ring corners k and k+1.
    let cut = |k: usize| {
        let (i, j) = (ids[k], ids[(k + 1) % 4]);
        let e = EDGE_VERTEX_INDICES.iter().position(|&(a, b)| (a, b) == (i, j) || (a, b) == (j, i)).unwrap();
        let (p, _) = cell.verts[e].unwrap();
        Vec2::new(p[along] - cell.base[along] as f32, p.y)
    };
    let cuts = (0..4).filter(|&k| empty[k] != empty[(k + 1) % 4]).count();
    if cuts == 4 {
        // Ambiguous: each empty corner apart.
        return (0..4)
            .filter(|&k| empty[k])
            .map(|k| vec![cut((k + 3) % 4), point(ring[k].0, ring[k].1), cut(k)])
            .collect();
    }
    let mut piece = Vec::new();
    for k in 0..4 {
        if empty[k] {
            piece.push(point(ring[k].0, ring[k].1));
        }
        if empty[k] != empty[(k + 1) % 4] {
            piece.push(cut(k));
        }
    }
    if piece.len() >= 3 { vec![piece] } else { vec![] }
}

/// Sutherland–Hodgman: `subject` clipped to convex `clip` (either winding).
fn clip_convex(subject: &[Vec2], clip: &[Vec2]) -> Vec<Vec2> {
    let n = clip.len();
    let area: f32 = (0..n).map(|i| cross2(clip[i], clip[(i + 1) % n])).sum();
    let sign = area.signum();
    let mut out = subject.to_vec();
    for i in 0..n {
        let (a, b) = (clip[i], clip[(i + 1) % n]);
        let side = |p: Vec2| sign * cross2(b - a, p - a);
        let input = std::mem::take(&mut out);
        for j in 0..input.len() {
            let (p, q) = (input[j], input[(j + 1) % input.len()]);
            let (sp, sq) = (side(p), side(q));
            if sp >= 0.0 {
                out.push(p);
            }
            if (sp >= 0.0) != (sq >= 0.0) {
                out.push(p + (q - p) * (sp / (sp - sq)));
            }
        }
        if out.is_empty() {
            break;
        }
    }
    out.dedup();
    out
}

/// Thinnest water over the ground: flowing water at a low level over
/// ground high in its cell would otherwise sink under it.
pub const MIN_DEPTH: f32 = 0.12;

/// Where the ground is in column `(x, z)` within layer `y`, as a share of
/// the cell: its crossing on that vertical edge; 0 over open ground below,
/// 1 when buried.
fn ground_at(ground: &impl Ground, x: i32, y: i32, z: i32) -> f32 {
    let (a, b) = (ground.density(x as u32, y as u32, z as u32), ground.density(x as u32, y as u32 + 1, z as u32));
    match (a > ISO, b > ISO) {
        (false, _) => 0.0,
        (true, true) => 1.0,
        (true, false) => crossing_t(a, b),
    }
}

/// The corner heights of cell `c`'s surface (absolute y), Minecraft's way:
/// each corner averages the cells round it, sources and falls weighing ten
/// times, dry open cells pulling it down to the ground, full under water.
/// Over the ground a wet cell's water is at least [`MIN_DEPTH`] deep.
pub fn heights(sim: &WaterSim, ground: &impl Ground, c: IVec3) -> Heights {
    let floor = c.y as f32;
    let corner = |x: i32, z: i32| {
        let g = ground_at(ground, c.x + x, c.y, c.z + z);
        let wet = |w: Water| sim.fill(w).max(g + MIN_DEPTH);
        let mut sum = 0.0;
        let mut weight = 0.0;
        for dz in -1..=0 {
            for dx in -1..=0 {
                let n = c + IVec3::new(x + dx, 0, z + dz);
                if sim.get(n + IVec3::Y).is_wet() {
                    return 1.0;
                }
                match sim.get(n) {
                    Water::None => {
                        if sim.open(ground, n) {
                            sum += g;
                            weight += 1.0;
                        }
                    }
                    w @ (Water::Source | Water::Falling) => {
                        sum += 10.0 * wet(w);
                        weight += 10.0;
                    }
                    w => {
                        sum += wet(w);
                        weight += 1.0;
                    }
                }
            }
        }
        if weight == 0.0 { 1.0 } else { sum / weight }
    };
    Heights([corner(0, 0), corner(1, 0), corner(0, 1), corner(1, 1)].map(|h: f32| floor + h.clamp(FLOOR, 1.0)))
}

const SIDES: [IVec3; 4] = [IVec3::NEG_Z, IVec3::X, IVec3::Z, IVec3::NEG_X];

/// Meshes the water of every wet cell in `min..max` (cells).
pub fn mesh(sim: &WaterSim, ground: &impl Ground, min: IVec3, max: IVec3) -> WaterMesh {
    let mut out = WaterMesh::default();
    let mut cells: Vec<IVec3> = sim.wet().map(|(c, _)| c).filter(|c| c.cmpge(min).all() && c.cmplt(max).all()).collect();
    cells.sort_unstable_by_key(|c| (c.y, c.z, c.x));
    for c in cells {
        mesh_cell(sim, ground, c, &mut out);
    }
    out
}

/// Just the surface of cell `c` at corner heights `h` (absolute), clipped
/// by the terrain: for looking at one cell. False if the cut didn't close.
pub fn cell_surface(ground: &impl Ground, c: IVec3, h: Heights, flow: Vec3, out: &mut WaterMesh) -> bool {
    let Some(polys) = surface_polygons(&Cell::read(ground, c), &h) else { return false };
    for p in polys {
        out.polygon(&p, flow, Some(Vec3::Y));
    }
    true
}

/// Meshes wet cell `c` into `out`: its surface (unless water covers it) and
/// curtains toward dry open cells. False if the surface's cut didn't close.
pub fn mesh_cell(sim: &WaterSim, ground: &impl Ground, c: IVec3, out: &mut WaterMesh) -> bool {
    let cell = Cell::read(ground, c);
    let covered = sim.get(c + IVec3::Y).is_wet();
    let h = if covered { Heights([c.y as f32 + 1.0; 4]) } else { heights(sim, ground, c) };
    let mut ok = true;
    if !covered {
        let flow = sim.flow(ground, c);
        match surface_polygons(&cell, &h) {
            Some(polys) => {
                for p in polys {
                    out.polygon(&p, flow, Some(Vec3::Y));
                }
            }
            None => ok = false,
        }
    }
    let falling = sim.get(c) == Water::Falling;
    for (side, d) in SIDES.into_iter().enumerate() {
        let n = c + d;
        if sim.get(n).is_wet() || !sim.open(ground, n) {
            continue;
        }
        // The face's quad, (along, y): top from the surface at its corners.
        let (axis, at) = [(2, 0), (0, 1), (2, 1), (0, 0)][side];
        let along = if axis == 2 { 0 } else { 2 };
        let top = |u: i32| {
            let (x, z) = if axis == 2 { (u, at) } else { (at, u) };
            h.corner(x, z)
        };
        let quad = [Vec2::new(0.0, c.y as f32), Vec2::new(1.0, c.y as f32), Vec2::new(1.0, top(1)), Vec2::new(0.0, top(0))];
        let outward = d.as_vec3();
        let flow = if falling || covered { Vec3::NEG_Y } else { sim.flow(ground, c) };
        for piece in face_pieces(&cell, side) {
            let clipped = clip_convex(&quad, &piece);
            if clipped.len() < 3 {
                continue;
            }
            let points: Vec<Vec3> = clipped
                .iter()
                .map(|q| {
                    let mut p = Vec3::ZERO;
                    p[axis] = (c[axis] + at) as f32;
                    p[along] = c[along] as f32 + q.x;
                    p.y = q.y;
                    p
                })
                .collect();
            out.polygon(&points, flow, Some(outward));
        }
    }
    ok
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::voxel_terrain::isosurface::{density_from_distance, flying_edges, Material, Sample, VoxelBuffer};
    use bevy::platform::collections::HashMap;

    fn area(poly: &[Vec3]) -> f32 {
        newell(poly).length() * 0.5
    }

    /// A 2-sample cell's buffer: corners `d` at `(0..2)³`, plus nothing.
    fn one_cell(d: [u8; 8]) -> VoxelBuffer {
        VoxelBuffer::from_fn(2, |x, y, z| Sample::new(d[x + 2 * y + 4 * z], Material::Stone))
    }

    fn hash(i: u32) -> u32 {
        let mut x = i.wrapping_mul(0x9E37_79B9) ^ 0x5bd1e995;
        x ^= x >> 15;
        x = x.wrapping_mul(0x2c1b_3c6d);
        x ^= x >> 12;
        x
    }

    /// Möller–Trumbore: does segment `p → q` cross triangle `t`?
    fn crosses(p: Vec3, q: Vec3, t: [Vec3; 3]) -> bool {
        let (e1, e2, d) = (t[1] - t[0], t[2] - t[0], q - p);
        let hv = d.cross(e2);
        let a = e1.dot(hv);
        if a.abs() < 1e-9 {
            return false;
        }
        let s = p - t[0];
        let u = s.dot(hv) / a;
        let qv = s.cross(e1);
        let v = d.dot(qv) / a;
        let w = e2.dot(qv) / a;
        (0.0..=1.0).contains(&u) && v >= 0.0 && u + v <= 1.0 && w > 0.0 && w < 1.0
    }

    /// Whether point `p` of the cell is empty, by ray parity to an empty
    /// corner through the terrain's triangles.
    fn truly_empty(cell: &Cell, p: Vec3) -> bool {
        let e = (0..8).find(|&i| !cell.solid(i)).unwrap();
        let target = (cell.base + corner(e)).as_vec3();
        let n = cell.triangles().filter(|t| crosses(p, target, t.map(|e| cell.verts[e].unwrap().0))).count();
        n % 2 == 0
    }

    fn point_in(poly: &[Vec3], x: f32, z: f32) -> bool {
        let mut inside = false;
        for i in 0..poly.len() {
            let (a, b) = (poly[i], poly[(i + poly.len() - 1) % poly.len()]);
            if (a.z > z) != (b.z > z) && x < a.x + (z - a.z) * (b.x - a.x) / (b.z - a.z) {
                inside = !inside;
            }
        }
        inside
    }

    /// For every cut case and random densities and heights (flat and
    /// tilted), the polygons cover exactly the empty part of the surface.
    #[test]
    fn surface_polygons_cover_the_empty_part_of_the_cell() {
        let values = [0u8, 40, 100, 126, 127, 128, 129, 160, 220, 255];
        let (mut tested, mut wrong, mut failed) = ([0; 2], [0; 2], 0);
        for trial in 0..6000u32 {
            let r = |k: u32| hash(trial * 64 + k);
            let d: [u8; 8] = std::array::from_fn(|i| if trial % 2 == 0 { values[r(i as u32) as usize % values.len()] } else { r(i as u32) as u8 });
            let buffer = one_cell(d);
            let cell = Cell::read(&buffer, IVec3::ZERO);
            if cell.case == 0 || cell.case == 255 {
                continue;
            }
            let height = |k: u32| match r(k) % 4 {
                0 => 1.0,
                1 => 0.5,
                _ => (r(k + 20) % 1000) as f32 / 1000.0 * (1.0 - FLOOR) + FLOOR,
            };
            let flat = trial % 3 == 0;
            let h = if flat { Heights([height(10); 4]) } else { Heights([height(10), height(11), height(12), height(13)]) };
            let Some(polys) = surface_polygons(&cell, &h) else {
                failed += 1;
                continue;
            };
            for k in 0..30u32 {
                let (x, z) = ((r(30 + k) % 997) as f32 / 997.0, (r(70 + k) % 991) as f32 / 991.0);
                let y = h.at(IVec3::ZERO, Vec3::new(x, 0.0, z)) - 1e-4;
                let water = polys.iter().any(|p| point_in(p, x, z));
                let truth = truly_empty(&cell, Vec3::new(x, y, z));
                tested[flat as usize] += 1;
                if water != truth {
                    wrong[flat as usize] += 1;
                }
            }
        }
        assert_eq!(failed, 0, "cuts that didn't close");
        // Flat: only points within float noise of the cut go wrong.
        assert!(wrong[1] * 5000 < tested[1], "flat: {} of {} points wrong", wrong[1], tested[1]);
        // Tilted: the bilinear surface meets a terrain triangle along a
        // curve, drawn as its chord (straight, on the triangle, so the shore
        // stays closed): points between them differ.
        assert!(wrong[0] * 50 < tested[0], "tilted: {} of {} points wrong", wrong[0], tested[0]);
    }

    fn ground(n: usize, h: impl Fn(usize, usize) -> f32) -> VoxelBuffer {
        VoxelBuffer::from_fn(n, |x, y, z| Sample::new(density_from_distance(h(x, z) - y as f32), Material::Stone))
    }

    /// Shore vertices lie on the terrain mesh: on one of the terrain's
    /// triangle edges, from its welded vertices.
    #[test]
    fn the_shore_lies_on_the_terrain_mesh_edges() {
        // A bowl.
        let g = ground(24, |x, z| 2.3 + ((x as f32 - 11.5).powi(2) + (z as f32 - 11.5).powi(2)) * 0.06);
        let mut sim = WaterSim::new(g.extent(), 7);
        sim.add_source(&g, IVec3::new(11, 2, 11));
        sim.settle(&g, 100);
        let mesh = mesh(&sim, &g, IVec3::ZERO, IVec3::splat(23));
        assert!(mesh.triangles() > 20);
        let terrain = flying_edges::mesh(&g, &flying_edges::MeshOptions { owned: None });
        let edges: Vec<(Vec3, Vec3)> = terrain
            .indices
            .chunks(3)
            .flat_map(|t| [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])])
            .map(|(a, b)| (terrain.positions[a as usize], terrain.positions[b as usize]))
            .collect();
        let on_edge = |p: Vec3| {
            edges.iter().any(|&(a, b)| {
                let d = b - a;
                let s = ((p - a).dot(d) / d.length_squared()).clamp(0.0, 1.0);
                (a + d * s).distance(p) < 1e-4
            })
        };
        // Every water vertex but the cells' corner columns is a shore vertex.
        let mut shore = 0;
        for (i, &p) in mesh.positions.iter().enumerate() {
            let grid = |v: f32| v == v.round();
            if !(grid(p.x) && grid(p.z)) {
                shore += 1;
                let near = edges.iter().map(|&(a, b)| {
                    let d = b - a;
                    let s = ((p - a).dot(d) / d.length_squared()).clamp(0.0, 1.0);
                    (a + d * s).distance(p)
                }).fold(f32::MAX, f32::min);
                assert!(on_edge(p), "{p} not on a terrain edge (normal {}, {near} off)", mesh.normals[i]);
            }
        }
        assert!(shore > 10);
    }

    /// Meshing a box in two halves gives the same triangles as all at once
    /// (cells are independent; their shared edges meet exactly).
    #[test]
    fn water_meshes_meet_across_a_seam() {
        let g = ground(32, |x, z| 3.5 + ((x as f32 * 0.4).sin() + (z as f32 * 0.3).cos()) * 1.2);
        let mut sim = WaterSim::new(g.extent(), 7);
        for (x, z) in [(8, 8), (20, 14), (14, 24)] {
            let c = (0..20).map(|y| IVec3::new(x, y, z)).find(|&c| sim.open(&g, c)).unwrap();
            sim.add_source(&g, c);
        }
        sim.settle(&g, 300);
        let whole = mesh(&sim, &g, IVec3::ZERO, IVec3::splat(31));
        let a = mesh(&sim, &g, IVec3::ZERO, IVec3::new(16, 31, 31));
        let b = mesh(&sim, &g, IVec3::new(16, 0, 0), IVec3::splat(31));
        let tris = |m: &WaterMesh| {
            let mut v: Vec<[[i64; 3]; 3]> =
                m.indices.chunks(3).map(|t| t.iter().map(|&i| m.positions[i as usize].to_array().map(|c| (c * 4096.0).round() as i64)).collect::<Vec<_>>().try_into().unwrap()).collect();
            v.sort();
            v
        };
        let mut halves = tris(&a);
        halves.extend(tris(&b));
        halves.sort();
        assert_eq!(halves, tris(&whole));
        // And edges shared by two cells' surfaces line up: every edge of the
        // water surface's boundary is on a cell face toward dry land, the
        // shore, or the box.
        let mut count: HashMap<([i64; 3], [i64; 3]), u32> = HashMap::default();
        let q = |p: Vec3| p.to_array().map(|c| (c * 4096.0).round() as i64);
        for t in whole.indices.chunks(3) {
            if whole.normals[t[0] as usize].y < 0.5 {
                continue;
            }
            for (i, j) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
                let (a, b) = (q(whole.positions[i as usize]), q(whole.positions[j as usize]));
                *count.entry(if a < b { (a, b) } else { (b, a) }).or_default() += 1;
            }
        }
        assert!(count.values().all(|&n| n <= 2), "an edge shared by three surface triangles");
    }

    /// No water inside the ground: the centroid of every surface triangle
    /// is in empty space.
    #[test]
    fn no_water_inside_the_ground() {
        let g = ground(32, |x, z| 3.5 + ((x as f32 * 0.4).sin() * (z as f32 * 0.3).cos()) * 2.2);
        let mut sim = WaterSim::new(g.extent(), 7);
        for (x, z) in [(6, 6), (20, 14), (14, 24)] {
            let c = (0..20).map(|y| IVec3::new(x, y, z)).find(|&c| sim.open(&g, c)).unwrap();
            sim.add_source(&g, c);
        }
        sim.settle(&g, 300);
        let m = mesh(&sim, &g, IVec3::ZERO, IVec3::splat(31));
        let mut checked = 0;
        for t in m.indices.chunks(3) {
            let [a, b, c] = [0, 1, 2].map(|k| m.positions[t[k] as usize]);
            if (b - a).cross(c - a).length() < 1e-4 {
                continue;
            }
            let p = (a + b + c) / 3.0;
            let n = m.normals[t[0] as usize];
            let probe = p - n * 1e-3;
            let cell = Cell::read(&g, probe.floor().as_ivec3());
            if cell.case == 0 {
                continue;
            }
            assert!(cell.case == 255 || truly_empty(&cell, probe), "water in rock at {p}");
            checked += 1;
        }
        assert!(checked > 50);
    }

    /// A cliff fall: vertical curtains down the drop, their full height.
    #[test]
    fn a_fall_hangs_curtains_down_the_drop() {
        let g = ground(24, |x, _| if x >= 14 { 1.5 } else { 8.5 });
        let mut sim = WaterSim::new(g.extent(), 7);
        sim.add_source(&g, IVec3::new(10, 8, 10));
        sim.settle(&g, 200);
        let m = mesh(&sim, &g, IVec3::ZERO, IVec3::splat(23));
        let fall_area: f32 = m
            .indices
            .chunks(3)
            .filter(|t| m.normals[t[0] as usize].y.abs() < 1e-3 && m.flow[t[0] as usize] == Vec3::NEG_Y)
            .map(|t| area(&[m.positions[t[0] as usize], m.positions[t[1] as usize], m.positions[t[2] as usize]]))
            .sum();
        // At least the face toward the pit, 7 cells down, a cell wide.
        assert!(fall_area > 5.0, "fall area {fall_area}");
    }
}
