//! Lengyel's table against our mesher, every case: the transition cell
//! meets the fine cells on its face, the coarse cell behind it and its
//! neighbouring transition cells exactly, wound as they are.

use std::collections::HashMap;

use bevy_math::prelude::*;

use atlas_voxel::{crossing_t, Material, Sample, VoxelBuffer, ISO};

use super::cell::{case_code, empty_samples, position, triangles, value_of, vertices, Edge, SAMPLES};
use crate::{flying_edges, MeshOptions};

/// The transition cell's depth in the test, in fine steps.
const DEPTH: f32 = 0.5;

/// Positions compared quantised, as the mesher's and the cell's arithmetic
/// round differently.
type Key = [i64; 3];

fn key(p: Vec3) -> Key {
    (p * 4096.0).round().as_i64vec3().to_array()
}

/// Densities for solid and empty samples: unequal distances from the
/// crossing, so a vertex measured from the wrong end lands elsewhere.
const SCHEMES: [(u8, u8); 3] = [(150, 110), (200, 120), (131, 60)];

fn density(solid: bool, (s, e): (u8, u8)) -> u8 {
    if solid { s } else { e }
}

/// Where a sample of the cell sits in the test's world: depth along x, u
/// along y, v along z (right-handed, as [`super::cell`] says).
fn sample_at(i: usize) -> Vec3 {
    let (u, v, half) = position(i);
    Vec3::new(if half { DEPTH } else { 0.0 }, u as f32, v as f32)
}

/// A vertex of the cell, measured from its edge's lower end as the mesher
/// measures its own.
fn vertex_at(edge: Edge, densities: &[u8; 9]) -> Vec3 {
    let (a, b) = (edge.0 as usize, edge.1 as usize);
    let (pa, pb) = (sample_at(a), sample_at(b));
    let (lo, hi) = if (pa.y, pa.z) < (pb.y, pb.z) { (a, b) } else { (b, a) };
    let t = crossing_t(densities[value_of(lo)], densities[value_of(hi)]);
    sample_at(lo) + (sample_at(hi) - sample_at(lo)) * t
}

/// The cell's triangles for a face's 9 densities.
fn transition(densities: &[u8; 9]) -> Vec<[Vec3; 3]> {
    let case = case_code(densities.map(|d| d <= ISO));
    let corners: Vec<Vec3> = vertices(case).map(|e| vertex_at(e, densities)).collect();
    triangles(case).map(|t| t.map(|i| corners[i])).collect()
}

/// A tiny deterministic generator for the samples off the face.
struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        self.0 >> 33
    }
}

/// The fine cells in front of the face (x in -1..0, 2×2 of them), meshed by
/// flying edges: face samples as given, the rest random.
fn fine_side(densities: &[u8; 9], scheme: (u8, u8), rng: &mut Lcg) -> Vec<[Vec3; 3]> {
    // Sample (x, y, z) sits at world (x - 3, y - 2, z - 2); the face at x = 3.
    let buffer = VoxelBuffer::from_fn(8, |x, y, z| {
        let on_face = x == 3 && (2..=4).contains(&y) && (2..=4).contains(&z);
        let d = if on_face { densities[(y - 2) + 3 * (z - 2)] } else { density(rng.next().is_multiple_of(2), scheme) };
        Sample::new(d, Material::Stone)
    });
    let owned = MeshOptions { owned: Some([2..3, 2..4, 2..4]), wanted: None };
    let offset = Vec3::new(3.0, 2.0, 2.0);
    flying_edges::mesh(&buffer, &owned).triangles().map(|t| t.map(|p| p - offset)).collect()
}

/// The coarse cell behind the transition cell (x in DEPTH..2): its face
/// corners the copies 9-C, the rest random; meshed by flying edges, then
/// squeezed from 0..2 into DEPTH..2 as the strip's room is made.
fn coarse_side(densities: &[u8; 9], scheme: (u8, u8), rng: &mut Lcg) -> Vec<[Vec3; 3]> {
    // Sample (x, y, z) sits at world 2·((x, y, z) - 2); the face at x = 2.
    let buffer = VoxelBuffer::from_fn(8, |x, y, z| {
        let on_face = x == 2 && (2..=3).contains(&y) && (2..=3).contains(&z);
        let d = if on_face { densities[2 * (y - 2) + 6 * (z - 2)] } else { density(rng.next().is_multiple_of(2), scheme) };
        Sample::new(d, Material::Stone)
    });
    let owned = MeshOptions { owned: Some([2..3, 2..3, 2..3]), wanted: None };
    let squeeze = |p: Vec3| {
        let w = (p - 2.0) * 2.0;
        Vec3::new(DEPTH + w.x * (2.0 - DEPTH) / 2.0, w.y, w.z)
    };
    flying_edges::mesh(&buffer, &owned).triangles().map(|t| t.map(squeeze)).collect()
}

fn directed(triangles: &[[Vec3; 3]]) -> Vec<(Key, Key)> {
    triangles.iter().flat_map(|t| [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])]).map(|(a, b)| (key(a), key(b))).collect()
}

/// Whether two points lie on one of the cell's four sides (where its
/// neighbouring transition cells join it, absent here).
fn on_one_side(a: Key, b: Key) -> bool {
    let two = key(Vec3::splat(2.0))[0];
    [0, two].iter().any(|&s| (a[1] == s && b[1] == s) || (a[2] == s && b[2] == s))
}

#[test]
fn the_table_has_a_vertex_on_every_edge_the_surface_crosses() {
    // The 16 edges a vertex may lie on: 12 between neighbouring fine
    // samples, 4 between the half-resolution ones.
    let mut cell_edges: Vec<Edge> = Vec::new();
    for a in 0..SAMPLES {
        for b in a + 1..SAMPLES {
            let ((ua, va, ha), (ub, vb, hb)) = (position(a), position(b));
            let step = if ha { 2 } else { 1 };
            let apart = ua.abs_diff(ub) + va.abs_diff(vb);
            if ha == hb && apart == step {
                cell_edges.push(Edge(a as u8, b as u8));
            }
        }
    }
    assert_eq!(cell_edges.len(), 16);
    for case in 0..512 {
        let empty = empty_samples(case);
        assert_eq!(case_code(empty), case);
        let crossed = |e: &Edge| empty[value_of(e.0 as usize)] != empty[value_of(e.1 as usize)];
        let mut want: Vec<Edge> = cell_edges.iter().copied().filter(crossed).collect();
        let mut got: Vec<Edge> = vertices(case).collect();
        want.sort_unstable_by_key(|e| (e.0, e.1));
        got.sort_unstable_by_key(|e| (e.0, e.1));
        assert_eq!(got, want, "case {case:#05x}: the vertices are not the crossed edges");
        let n = got.len();
        assert!(triangles(case).flatten().all(|i| i < n), "case {case:#05x}: a triangle names a missing vertex");
    }
}

/// The runs (case, densities, fill) in which some edge of the cell's slab
/// (its face, its inside, its half-resolution side) isn't crossed as often
/// each way by the cell, the fine cells and the coarse cell together, with
/// how many such edges.
fn open_runs(transition: impl Fn(&[u8; 9]) -> Vec<[Vec3; 3]>) -> Vec<(usize, (u8, u8), usize)> {
    let depth = key(Vec3::splat(DEPTH))[0];
    let mut failed = Vec::new();
    for case in 0..512 {
        for (s, &scheme) in SCHEMES.iter().enumerate() {
            let densities = empty_samples(case).map(|empty| density(!empty, scheme));
            let mut rng = Lcg(case as u64 * 7 + s as u64);
            // A few fills of the samples off the face: the contours on it
            // must not depend on them.
            for _ in 0..3 {
                let mut all = transition(&densities);
                all.extend(fine_side(&densities, scheme, &mut rng));
                all.extend(coarse_side(&densities, scheme, &mut rng));
                let mut count: HashMap<(Key, Key), i32> = HashMap::new();
                for (a, b) in directed(&all) {
                    let inside = |k: Key| (0..=depth).contains(&k[0]);
                    if a != b && inside(a) && inside(b) && !on_one_side(a, b) {
                        *count.entry((a, b)).or_default() += 1;
                    }
                }
                let open = count.iter().filter(|((a, b), n)| count.get(&(*b, *a)).copied().unwrap_or(0) != **n).count();
                if open > 0 {
                    failed.push((case, scheme, open));
                }
            }
        }
    }
    failed
}

#[test]
fn every_case_meets_the_fine_cells_and_the_coarse_cell() {
    let failed = open_runs(transition);
    assert!(failed.is_empty(), "{} of {} runs open, first: {:?}", failed.len(), 512 * SCHEMES.len() * 3, &failed[..failed.len().min(12)]);
}

#[test]
fn lengyels_own_bits_would_join_ambiguous_faces_the_other_way() {
    // Fed inside bits (his convention), wound as his table winds them, the
    // cells close only where no face is ambiguous: why [`case_code`] sets
    // its bits for empty samples.
    let his = |densities: &[u8; 9]| -> Vec<[Vec3; 3]> {
        let case = case_code(densities.map(|d| d > ISO));
        let corners: Vec<Vec3> = vertices(case).map(|e| vertex_at(e, densities)).collect();
        triangles(case).map(|t| t.map(|i| corners[i])).map(|[a, b, c]| [a, c, b]).collect()
    };
    let failed = open_runs(his);
    assert!(!failed.is_empty());
    // A square is ambiguous when each diagonal's corners agree and the two
    // diagonals disagree: the four fine squares, and the coarse face (0 2 6 8).
    let ambiguous = |case: usize| {
        let e = empty_samples(case);
        let square = |[a, b, c, d]: [usize; 4]| e[a] == e[d] && e[b] == e[c] && e[a] != e[b];
        [0, 1, 3, 4].iter().any(|&s| square([s, s + 1, s + 3, s + 4])) || square([0, 2, 6, 8])
    };
    assert!(failed.iter().all(|&(case, ..)| ambiguous(case)), "a case without an ambiguous face failed");
}

#[test]
fn neighbouring_cells_meet_along_their_sides() {
    // Cells side by side share the 3 fine samples (and their 2 copies) of
    // the side between them. Per side's samples, the edges a cell puts on
    // that side must be the same whatever its other samples, and the
    // reverse of those its neighbour puts on its own side.
    let two = key(Vec3::splat(2.0))[0];
    for scheme in SCHEMES {
        // (axis of the side: 1 = u, 2 = v) → per side samples' emptiness,
        // the low side's and the high side's edges.
        for axis in [1, 2] {
            let (low_samples, high_samples) = if axis == 1 { ([0, 3, 6], [2, 5, 8]) } else { ([0, 1, 2], [6, 7, 8]) };
            let mut low: HashMap<[bool; 3], Vec<(Key, Key)>> = HashMap::new();
            let mut high: HashMap<[bool; 3], Vec<(Key, Key)>> = HashMap::new();
            for case in 0..512 {
                let empty = empty_samples(case);
                let densities = empty.map(|e| density(!e, scheme));
                let edges = directed(&transition(&densities));
                let on = |plane: i64, samples: [usize; 3], into: &mut HashMap<[bool; 3], Vec<(Key, Key)>>, shift: i64| {
                    let mut mine: Vec<(Key, Key)> = edges
                        .iter()
                        .filter(|(a, b)| a[axis] == plane && b[axis] == plane)
                        .map(|&(mut a, mut b)| {
                            a[axis] -= shift;
                            b[axis] -= shift;
                            (a, b)
                        })
                        .collect();
                    mine.sort_unstable();
                    let side = samples.map(|i| empty[i]);
                    let before = into.entry(side).or_insert_with(|| mine.clone());
                    assert_eq!(*before, mine, "case {case:#05x}: its side {samples:?} differs from another case's with the same samples");
                };
                on(0, low_samples, &mut low, 0);
                on(two, high_samples, &mut high, two);
            }
            for (side, high_edges) in &high {
                let mut reversed: Vec<(Key, Key)> = high_edges.iter().map(|&(a, b)| (b, a)).collect();
                reversed.sort_unstable();
                assert_eq!(reversed, low[side], "side {side:?} along axis {axis}: neighbours don't meet");
            }
        }
    }
}
