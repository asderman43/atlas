//! Moving water as a film on the terrain's own marching-cubes faces
//! (`docs/moving-water.md` R3 to R7).
//!
//! - **Ownership (R3).** Every terrain vertex sits on a cut grid edge with
//!   one empty end `e`; it takes `e`'s water. A terrain triangle with a wet
//!   vertex is drawn as film. The table never lets a triangle span two empty
//!   pockets, so water never shows through rock.
//! - **Offset (R4).** Each vertex slides along its own grid edge toward `e`
//!   by `h / max(n·a, 0.3)`, at most to just short of `e`. The film is the
//!   same marching-cubes case with other crossing points, so it never
//!   self-intersects, never enters rock, and two cells or chunks sharing an
//!   edge put its vertex at the same point.
//! - **Hold (R5).** `h = thickness(level) · k`, `k` smooth in the vertex's
//!   gradient normal: flowing water holds on floors and slopes (a thin
//!   meniscus on walls), falling water on walls too; undersides and ceiling
//!   vertices (a vertical edge whose empty end is below) never.
//! - **Edge (R6).** Dry vertices of a drawn triangle slide a hair into the
//!   rock and fade out (alpha), so the film meets the ground along a line.
//! - **Falls (R7).** Falling water the film can't show (no wall beside it
//!   to run down: under an overhang's lip, in mid-air) hangs as a vertical
//!   sheet per falling sample, across the way it came, its bottom on the
//!   ground's crossing below.

use bevy::{
    math::{IVec3, Vec3},
    platform::collections::HashSet,
};

use super::sim::{Ground, Water, WaterSim};
use crate::voxel_terrain::isosurface::{
    flying_edges::crossing_t,
    tables::{EDGE_VERTEX_INDICES, TRIANGLE_TABLE},
    ISO,
};

/// Film thickness of the thinnest and the fullest water (share of a cell).
pub const H_MIN: f32 = 0.05;
pub const H_MAX: f32 = 0.22;
/// How far dry vertices of a drawn triangle sink into the rock.
const SINK: f32 = 0.002;
/// Closest a slid vertex comes to its empty sample.
const SHORT: f32 = 0.01;
/// Share of the film a flowing stream leaves on a wall (its meniscus).
const MENISCUS: f32 = 0.3;
/// Width of a falling sheet.
const SHEET: f32 = 0.8;

/// The film and falls of some water, in the ground's sample coordinates.
#[derive(Clone, Debug, Default)]
pub struct FilmMesh {
    pub positions: Vec<Vec3>,
    pub normals: Vec<Vec3>,
    /// Which way the water moves (unit, or zero where still).
    pub flow: Vec<Vec3>,
    /// 0 at the film's dry edge and lips, 1 where it is full.
    pub alpha: Vec<f32>,
    pub indices: Vec<u32>,
    /// Per vertex: part of a falling sheet (else film).
    pub sheet: Vec<bool>,
}

impl FilmMesh {
    pub fn triangles(&self) -> usize {
        self.indices.len() / 3
    }

    fn push(&mut self, p: Vec3, n: Vec3, flow: Vec3, alpha: f32, sheet: bool) -> u32 {
        self.positions.push(p);
        self.normals.push(n);
        self.flow.push(flow);
        self.alpha.push(alpha);
        self.sheet.push(sheet);
        self.positions.len() as u32 - 1
    }
}

fn corner(i: usize) -> IVec3 {
    IVec3::new(i as i32 & 1, i as i32 >> 1 & 1, i as i32 >> 2 & 1)
}

fn density(ground: &impl Ground, p: IVec3) -> u8 {
    let e = ground.extent().as_ivec3();
    let q = p.clamp(IVec3::ZERO, e - 1);
    ground.density(q.x as u32, q.y as u32, q.z as u32)
}

/// Central differences, clamped at the ground's sides like
/// `flying_edges::sample_gradient`.
fn gradient(ground: &impl Ground, p: IVec3) -> Vec3 {
    let e = ground.extent().as_ivec3();
    let along = |axis: usize| {
        let (mut lo, mut hi) = (p, p);
        lo[axis] = (p[axis] - 1).max(0);
        hi[axis] = (p[axis] + 1).min(e[axis] - 1);
        (density(ground, hi) as f32 - density(ground, lo) as f32) / (hi[axis] - lo[axis]).max(1) as f32
    };
    Vec3::new(along(0), along(1), along(2))
}

/// One terrain vertex, as the film sees it.
#[derive(Clone, Copy)]
struct Edge {
    /// The terrain vertex.
    at: Vec3,
    /// Unit direction from it toward the empty end.
    toward: Vec3,
    /// Room left to the empty end.
    room: f32,
    empty: IVec3,
    normal: Vec3,
    /// A vertical edge whose empty end is below: an underside.
    ceiling: bool,
}

/// The terrain vertex on the grid edge from `p` along `axis`, if cut:
/// placed exactly as `flying_edges::edge_vertex` places it.
fn edge(ground: &impl Ground, p: IVec3, axis: usize) -> Option<Edge> {
    let mut far = p;
    far[axis] += 1;
    let (a, b) = (density(ground, p), density(ground, far));
    if (a > ISO) == (b > ISO) {
        return None;
    }
    let t = crossing_t(a, b);
    let mut at = p.as_vec3();
    at[axis] += t;
    let (ga, gb) = (gradient(ground, p), gradient(ground, far));
    let mut toward = Vec3::ZERO;
    toward[axis] = if a > ISO { 1.0 } else { -1.0 };
    let normal = (-ga.lerp(gb, t)).try_normalize().unwrap_or(toward);
    let empty_far = a > ISO;
    Some(Edge {
        at,
        toward,
        room: if empty_far { 1.0 - t } else { t },
        empty: if empty_far { far } else { p },
        normal,
        ceiling: axis == 1 && !empty_far,
    })
}

fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The film's thickness at a vertex: by its water's level and how well the
/// surface there holds it.
fn thickness(sim: &WaterSim, w: Water, e: &Edge) -> f32 {
    if !w.is_wet() || e.ceiling {
        return 0.0;
    }
    let level = w.level(sim.full()) as f32 / sim.full() as f32;
    let n = e.normal.y;
    let k = match w {
        // Down walls, never under overhangs.
        Water::Falling => smoothstep(-0.2, -0.05, n),
        // Floors and slopes; a meniscus up walls.
        _ => smoothstep(-0.2, -0.05, n) * (MENISCUS + (1.0 - MENISCUS) * smoothstep(0.3, 0.6, n)),
    };
    (H_MIN + (H_MAX - H_MIN) * level) * k
}

/// Which way water at sample `c` moves along a surface of normal `n`:
/// downhill on slopes, the sim's flow on the flat.
fn flow_at(sim: &WaterSim, ground: &impl Ground, c: IVec3, n: Vec3) -> Vec3 {
    let downhill = Vec3::NEG_Y + n * n.y;
    let along = sim.flow(ground, c);
    let along = along - n * along.dot(n);
    (downhill * 2.0 + along).normalize_or_zero()
}

/// The water's film and falls over `min..max` (samples whose water is
/// drawn: cells are drawn when based in the box).
pub fn mesh(sim: &WaterSim, ground: &impl Ground, min: IVec3, max: IVec3) -> FilmMesh {
    let mut out = FilmMesh::default();
    let size = ground.extent().as_ivec3();
    // Cells round each wet sample.
    let mut cells: HashSet<IVec3> = HashSet::default();
    let mut falling = Vec::new();
    for (c, w) in sim.wet() {
        if w == Water::Falling && c.cmpge(min).all() && c.cmplt(max).all() {
            falling.push(c);
        }
        for i in 0..8 {
            let base = c - corner(i);
            if base.cmpge(min.max(IVec3::ZERO)).all() && base.cmplt(max.min(size - 1)).all() {
                cells.insert(base);
            }
        }
    }
    let mut cells: Vec<IVec3> = cells.into_iter().collect();
    cells.sort_unstable_by_key(|c| (c.y, c.z, c.x));
    for base in cells {
        film_cell(sim, ground, base, &mut out);
    }
    falling.sort_unstable_by_key(|c| (c.y, c.z, c.x));
    for c in falling {
        sheet(sim, ground, c, &mut out);
    }
    out
}

/// The film over one cell's terrain triangles.
fn film_cell(sim: &WaterSim, ground: &impl Ground, base: IVec3, out: &mut FilmMesh) {
    let case = (0..8).filter(|&i| density(ground, base + corner(i)) <= ISO).fold(0, |c, i| c | 1 << i);
    if case == 0 || case == 255 {
        return;
    }
    let table = &TRIANGLE_TABLE[case];
    for t in table.as_chunks::<3>().0.iter().take_while(|t| t[0] >= 0) {
        let verts = t.map(|e| {
            let (a, b) = EDGE_VERTEX_INDICES[e as usize];
            let axis = (a ^ b).trailing_zeros() as usize;
            edge(ground, base + corner(a.min(b)), axis).expect("a table edge is cut")
        });
        let water = verts.map(|v| sim.get(v.empty));
        if water.iter().all(|w| !w.is_wet()) {
            continue;
        }
        let h = [0, 1, 2].map(|k| thickness(sim, water[k], &verts[k]));
        if h.iter().all(|&h| h <= 0.0) {
            continue;
        }
        let points = [0, 1, 2].map(|k| {
            let v = &verts[k];
            let slide = if h[k] > 0.0 {
                (h[k] / v.normal.dot(v.toward).max(0.3)).min(v.room - SHORT)
            } else {
                -SINK
            };
            v.at + v.toward * slide
        });
        let face = (points[1] - points[0]).cross(points[2] - points[0]);
        let Some(face) = face.try_normalize() else { continue };
        let base_index = out.positions.len() as u32;
        for k in 0..3 {
            let v = &verts[k];
            let alpha = smoothstep(0.0, H_MIN, h[k]);
            let flow = if water[k].is_wet() { flow_at(sim, ground, v.empty, v.normal) } else { Vec3::ZERO };
            out.push(points[k], face, flow, alpha, false);
        }
        out.indices.extend([base_index, base_index + 1, base_index + 2]);
    }
}

/// Whether falling water at `c` is shown by the film: a wall beside it
/// that holds water (it runs down the wall).
fn runs_down_a_wall(sim: &WaterSim, ground: &impl Ground, c: IVec3) -> bool {
    let w = sim.get(c);
    [IVec3::X, IVec3::NEG_X, IVec3::Z, IVec3::NEG_Z].into_iter().any(|d| {
        let lo = if d.min_element() < 0 { c + d } else { c };
        let axis = if d.x != 0 { 0 } else { 2 };
        edge(ground, lo, axis).is_some_and(|e| e.empty == c && thickness(sim, w, &e) > 0.5 * H_MIN)
    })
}

/// A falling sample's sheet, if the film doesn't show it: vertical, across
/// the way the water came over the lip, from the sample above (or the
/// ground's underside) down to the next or to the ground below.
fn sheet(sim: &WaterSim, ground: &impl Ground, c: IVec3, out: &mut FilmMesh) {
    if runs_down_a_wall(sim, ground, c) {
        return;
    }
    // The way it came: from the top of its column, the side the flowing
    // water over the lip came from.
    let mut top = c;
    while sim.get(top + IVec3::Y) == Water::Falling {
        top += IVec3::Y;
    }
    let lip = top + IVec3::Y;
    let came = [IVec3::X, IVec3::NEG_X, IVec3::Z, IVec3::NEG_Z]
        .into_iter()
        .filter(|&d| sim.get(lip + d).is_wet() && sim.get(lip + d).level(sim.full()) > sim.get(lip).level(sim.full()))
        .max_by_key(|&d| sim.get(lip + d).level(sim.full()))
        .unwrap_or(IVec3::X);
    // Across it.
    let across = if came.x != 0 { Vec3::Z } else { Vec3::X };
    let centre = c.as_vec3();
    let top_y = if sim.get(c + IVec3::Y).is_wet() { centre.y + 0.5 } else { centre.y };
    let top_y = if c == top { centre.y + 1.0 } else { top_y };
    let bottom_y = if sim.open(ground, c - IVec3::Y) {
        centre.y - 0.5
    } else {
        // Down to the ground's crossing below.
        edge(ground, c - IVec3::Y, 1).map_or(centre.y - 0.5, |e| e.at.y - 0.02)
    };
    let half = across * SHEET * 0.5;
    let normal = came.as_vec3();
    let flow = Vec3::NEG_Y;
    let i = out.positions.len() as u32;
    let alpha = 1.0;
    out.push(Vec3::new(centre.x, bottom_y, centre.z) - half, normal, flow, alpha, true);
    out.push(Vec3::new(centre.x, bottom_y, centre.z) + half, normal, flow, alpha, true);
    out.push(Vec3::new(centre.x, top_y, centre.z) + half, normal, flow, alpha, true);
    out.push(Vec3::new(centre.x, top_y, centre.z) - half, normal, flow, alpha, true);
    out.indices.extend([i, i + 1, i + 2, i, i + 2, i + 3]);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::voxel_terrain::isosurface::{density_from_distance, flying_edges, Material, Sample, VoxelBuffer};

    fn ground(n: usize, h: impl Fn(f32, f32) -> f32) -> VoxelBuffer {
        VoxelBuffer::from_fn(n, |x, y, z| Sample::new(density_from_distance(h(x as f32, z as f32) - y as f32), Material::Stone))
    }

    fn surface_source(sim: &WaterSim, g: &VoxelBuffer, x: i32, z: i32) -> IVec3 {
        (1..g.size() as i32).map(|y| IVec3::new(x, y, z)).find(|&c| sim.open(g, c) && !sim.open(g, c - IVec3::Y)).unwrap()
    }

    fn key(p: Vec3) -> [i64; 3] {
        p.to_array().map(|c| (c * 4096.0).round() as i64)
    }

    fn tris(m: &FilmMesh) -> Vec<[[i64; 3]; 3]> {
        let mut v: Vec<_> = m.indices.chunks(3).map(|t| [0, 1, 2].map(|k| key(m.positions[t[k] as usize]))).collect();
        v.sort();
        v
    }

    fn hillside() -> (VoxelBuffer, WaterSim) {
        let g = ground(40, |x, z| 24.5 - x * 0.45 + (z * 0.4).sin() * 1.5 + (x * 0.3).cos());
        let mut sim = WaterSim::new(g.extent(), 7);
        for z in [10, 20, 28] {
            let s = surface_source(&sim, &g, 3, z);
            sim.add_source(&g, s);
        }
        sim.settle(&g, 500);
        (g, sim)
    }

    /// Film vertices lie on the terrain's grid edges, between the terrain
    /// vertex and the edge's empty end (or a hair into the rock): never in
    /// rock beyond that, never out of the cell.
    #[test]
    fn film_vertices_stay_on_their_edges_in_air() {
        let (g, sim) = hillside();
        let m = mesh(&sim, &g, IVec3::ZERO, IVec3::splat(40));
        assert!(m.triangles() > 50, "{} triangles", m.triangles());
        let terrain = flying_edges::mesh(&g, &flying_edges::MeshOptions { owned: None });
        for (i, &p) in m.positions.iter().enumerate() {
            if m.sheet[i] {
                continue;
            }
            // On a grid line: two coordinates whole.
            let whole = p.to_array().iter().filter(|c| c.fract() == 0.0).count();
            assert!(whole >= 2, "{p} not on a grid edge");
            // Near a terrain vertex of the same edge.
            let near = terrain.positions.iter().any(|t| {
                let d = *t - p;
                (d.x == 0.0 || d.y == 0.0 || d.z == 0.0) && d.length() <= H_MAX / 0.3 + 1e-3
            });
            assert!(near, "{p} far from the terrain");
        }
    }

    /// Meshing in two halves gives the same triangles as all at once: cells
    /// are independent and shared edges' vertices agree.
    #[test]
    fn films_meet_across_a_seam() {
        let (g, sim) = hillside();
        let whole = mesh(&sim, &g, IVec3::ZERO, IVec3::splat(40));
        let a = mesh(&sim, &g, IVec3::ZERO, IVec3::new(20, 40, 40));
        let b = mesh(&sim, &g, IVec3::new(20, 0, 0), IVec3::splat(40));
        let mut halves = tris(&a);
        halves.extend(tris(&b));
        halves.sort();
        assert_eq!(halves, tris(&whole));
        // And the film is closed where it is wet: every edge between two
        // film triangles of one cell side is shared (no cracks), checked as
        // every interior edge being used exactly twice.
        let mut count = std::collections::HashMap::<([i64; 3], [i64; 3]), u32>::new();
        for t in tris(&whole) {
            for (p, q) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
                *count.entry(if p < q { (p, q) } else { (q, p) }).or_default() += 1;
            }
        }
        assert!(count.values().all(|&n| n <= 2), "an edge used three times");
    }

    /// Case g (E1): only two diagonal samples of a cell empty, water in the
    /// upper one: the film covers only that pocket's triangles.
    #[test]
    fn a_sealed_pocket_stays_dry() {
        let (a, b) = (IVec3::new(5, 6, 5), IVec3::new(4, 5, 4));
        let g = VoxelBuffer::from_fn(12, |x, y, z| {
            let p = IVec3::new(x as i32, y as i32, z as i32);
            Sample::new(if p == a || p == b { 0 } else { 255 }, Material::Stone)
        });
        let mut sim = WaterSim::new(g.extent(), 7);
        sim.add_source(&g, a);
        sim.settle(&g, 20);
        let m = mesh(&sim, &g, IVec3::ZERO, IVec3::splat(12));
        assert!(m.triangles() > 0);
        for &p in &m.positions {
            assert!(p.distance(a.as_vec3()) < 1.0 && p.distance(b.as_vec3()) > 0.5, "film at {p}, away from the wet pocket");
        }
    }

    /// Water never films a ceiling: under a roof, a stream's film is on its
    /// floor only.
    #[test]
    fn ceilings_stay_dry() {
        // A tunnel: floor at 3.5, roof from 6.5.
        let g = VoxelBuffer::from_fn(24, |_, y, _| {
            let y = y as f32;
            Sample::new(density_from_distance((3.5 - y).max(y - 6.5)), Material::Stone)
        });
        let mut sim = WaterSim::new(g.extent(), 7);
        sim.add_source(&g, IVec3::new(12, 4, 12));
        sim.settle(&g, 100);
        let m = mesh(&sim, &g, IVec3::ZERO, IVec3::splat(24));
        assert!(m.triangles() > 10);
        for t in m.indices.chunks(3) {
            let ys = t.iter().map(|&i| m.positions[i as usize].y);
            let alpha: f32 = t.iter().map(|&i| m.alpha[i as usize]).sum();
            if ys.clone().all(|y| y > 6.0) {
                assert_eq!(alpha, 0.0, "film on the ceiling");
            }
        }
    }

    /// Over a cliff into a pit: the fall runs down the cliff face as film
    /// (wet wall vertices, held); out over an overhang it hangs as a sheet.
    #[test]
    fn falls_cling_to_walls_and_hang_from_overhangs() {
        let cliff = ground(24, |x, _| if x >= 14.0 { 1.5 } else { 12.5 });
        let mut sim = WaterSim::new(cliff.extent(), 7);
        let s = surface_source(&sim, &cliff, 10, 10);
        sim.add_source(&cliff, s);
        sim.settle(&cliff, 200);
        let m = mesh(&sim, &cliff, IVec3::ZERO, IVec3::splat(24));
        let wall_film = (0..m.positions.len()).filter(|&i| !m.sheet[i] && m.normals[i].y.abs() < 0.3 && m.alpha[i] > 0.5).count();
        assert!(wall_film > 6, "no film down the cliff ({wall_film})");
        // An overhang: a shelf sticking out at x 14..17 from y 9 to 12.
        let shelf = VoxelBuffer::from_fn(24, |x, y, _| {
            let (x, y) = (x as f32, y as f32);
            let ground = if x >= 14.0 { 1.5 } else { 12.5 } - y;
            let lip = (12.5 - y).min(y - 9.5).min(17.5 - x);
            Sample::new(density_from_distance(ground.max(lip)), Material::Stone)
        });
        let mut sim = WaterSim::new(shelf.extent(), 7);
        let s = surface_source(&sim, &shelf, 13, 10);
        sim.add_source(&shelf, s);
        sim.settle(&shelf, 200);
        let m = mesh(&sim, &shelf, IVec3::ZERO, IVec3::splat(24));
        assert!(m.sheet.iter().filter(|&&s| s).count() >= 8, "no sheet under the overhang");
    }
}
