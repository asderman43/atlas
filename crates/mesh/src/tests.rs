//! Mesher tests: topology, winding, shading, materials and chunk seams.

use std::collections::HashMap;

use bevy_math::prelude::*;

use atlas_voxel::{chunk_stride, Material, Sample, VoxelBuffer};

use crate::{flying_edges, test_maps, MeshOptions, Surface};

fn mesh(buffer: &VoxelBuffer) -> Surface {
    flying_edges::mesh(buffer, &MeshOptions::default())
}

/// Bit-exact key for a position: welded and flat-shaded copies are exact.
fn key(p: Vec3) -> [u32; 3] {
    [p.x.to_bits(), p.y.to_bits(), p.z.to_bits()]
}

/// Closed and consistently wound: every edge is crossed as often one way as
/// the other. With `manifold`, also exactly once each way.
///
/// Noise and the diagonal pair are checked without `manifold`: where solid
/// joins diagonally two sheets may touch along an edge.
fn assert_closed(surface: &Surface, name: &str, manifold: bool) {
    let mut directed: HashMap<([u32; 3], [u32; 3]), i32> = HashMap::new();
    for [a, b, c] in surface.triangles() {
        for (u, v) in [(a, b), (b, c), (c, a)] {
            *directed.entry((key(u), key(v))).or_default() += 1;
        }
    }
    for (&(u, v), &count) in &directed {
        let back = directed.get(&(v, u)).copied().unwrap_or(0);
        assert_eq!(count, back, "{name}: edge used {count} times one way, {back} the other");
        if manifold {
            assert_eq!(count, 1, "{name}: non-manifold edge");
        }
    }
}

fn assert_watertight(surface: &Surface, name: &str) {
    assert_closed(surface, name, true);
}

fn face_normals(surface: &Surface) -> impl Iterator<Item = (Vec3, Vec3)> + '_ {
    surface.triangles().filter_map(|[a, b, c]| {
        let n = (b - a).cross(c - a).try_normalize()?;
        Some(((a + b + c) / 3.0, n))
    })
}

/// An air border, so the shape is closed inside the buffer.
fn with_air_border(mut buffer: VoxelBuffer) -> VoxelBuffer {
    let n = buffer.size();
    for z in 0..n {
        for y in 0..n {
            for x in 0..n {
                if [x, y, z].iter().any(|&c| c == 0 || c == n - 1) {
                    buffer.set(x, y, z, Sample::AIR);
                }
            }
        }
    }
    buffer
}

#[test]
fn closed_shapes_are_watertight() {
    for material in [Material::Grass, Material::Stone] {
        assert_watertight(&mesh(&test_maps::sphere(16, 5.3, material)), "sphere");
        assert_watertight(&mesh(&test_maps::box_sdf(16, 4.3, material)), "box");
        assert_watertight(&mesh(&test_maps::tilted_box(20, 5.2, material)), "tilted box");
    }
    assert_watertight(&mesh(&with_air_border(test_maps::hills(24, Material::Grass))), "hills");
    assert_closed(&mesh(&test_maps::diagonal_pair()), "diagonal pair", false);
    for seed in 0..8 {
        let field = with_air_border(test_maps::pseudo_random(12, seed));
        assert_closed(&mesh(&field), &format!("random {seed}"), false);
    }
}

#[test]
fn triangles_and_normals_face_away_from_the_solid() {
    let c = Vec3::splat(15.0 / 2.0);
    for material in [Material::Grass, Material::Stone] {
        let sphere = mesh(&test_maps::sphere(16, 5.3, material));
        assert!(!sphere.is_empty());
        for (centroid, n) in face_normals(&sphere) {
            assert!(n.dot(centroid - c) > 0.0, "{material:?} sphere: inward face at {centroid}");
        }
        for (p, n) in sphere.positions.iter().zip(&sphere.normals) {
            assert!(n.dot(*p - c) > 0.0, "{material:?}: inward normal at {p}");
        }
        for (centroid, n) in face_normals(&mesh(&test_maps::hills(24, material))) {
            assert!(n.y > 0.0, "{material:?} hills: downward face at {centroid}");
        }
    }
}

#[test]
fn vertices_lie_on_grid_edges() {
    let s = mesh(&test_maps::sphere(16, 5.3, Material::Grass));
    for p in &s.positions {
        let whole = p.to_array().iter().filter(|c| c.fract() == 0.0).count();
        assert!(whole >= 2, "{p} is not on a grid edge");
    }
}

#[test]
fn stone_is_flat_shaded_and_grass_smooth() {
    let stone = mesh(&test_maps::sphere(16, 5.3, Material::Stone));
    let grass = mesh(&test_maps::sphere(16, 5.3, Material::Grass));
    // Flat: three vertices of its own per triangle.
    assert_eq!(stone.vertex_count(), stone.indices.len());
    assert!(grass.vertex_count() * 3 < grass.indices.len());
}

#[test]
fn uniform_fields_are_empty() {
    assert!(mesh(&test_maps::filled(8, Sample::AIR)).is_empty());
    assert!(mesh(&test_maps::filled(8, Sample::new(255, Material::Stone))).is_empty());
    assert!(mesh(&VoxelBuffer::new(1)).is_empty());
}

/// A 2×2×2 grid of chunk buffers meshes as the whole field does: the
/// same triangles, vertex positions to 1/1024 of a cell (chunk-local
/// positions plus their offset can differ in the last bit).
#[test]
fn chunks_mesh_seamlessly() {
    let chunk = 20usize;
    let stride = chunk_stride(chunk);
    let n = 2 * stride + 2 * atlas_voxel::APRON;
    let noise = test_maps::pseudo_random(n, 11);
    let mut whole = test_maps::hills(n, Material::Grass);
    for (i, s) in whole.samples_mut().iter_mut().enumerate() {
        if noise.samples()[i].material() == Material::Stone {
            *s = Sample::new(s.density(), Material::Stone);
        }
    }
    let quantised = |s: &Surface, o: Vec3| -> Vec<[[i32; 3]; 3]> {
        let mut out: Vec<_> = s
            .triangles()
            .map(|t| {
                let k = t.map(|p| ((p + o) * 1024.0).round().as_ivec3().to_array());
                let m = (0..3).min_by_key(|&i| k[i]).unwrap();
                [k[m], k[(m + 1) % 3], k[(m + 2) % 3]]
            })
            .collect();
        out.sort();
        out
    };
    let reference = flying_edges::mesh(&whole, &MeshOptions { owned: Some([2..n - 2, 2..n - 2, 2..n - 2]), wanted: None });
    let want = quantised(&reference, Vec3::ZERO);
    let mut got = Vec::new();
    for cz in 0..2 {
        for cy in 0..2 {
            for cx in 0..2 {
                let o = [cx * stride, cy * stride, cz * stride];
                let buffer = VoxelBuffer::from_fn(chunk, |x, y, z| whole.get(o[0] + x, o[1] + y, o[2] + z));
                let s = flying_edges::mesh_chunk(&buffer);
                got.extend(quantised(&s, Vec3::new(o[0] as f32, o[1] as f32, o[2] as f32)));
            }
        }
    }
    got.sort();
    assert!(!want.is_empty());
    assert_eq!(got, want, "chunked mesh differs from the whole");
}

#[test]
fn every_vertex_is_used() {
    let s = mesh(&test_maps::hills(20, Material::Grass));
    let mut used = vec![false; s.vertex_count()];
    for &i in &s.indices {
        used[i as usize] = true;
    }
    assert!(used.iter().all(|&u| u));
}

#[test]
fn the_sphere_is_where_it_should_be() {
    let c = Vec3::splat(23.0 / 2.0);
    for material in [Material::Grass, Material::Stone] {
        let s = mesh(&test_maps::sphere(24, 8.4, material));
        for p in &s.positions {
            let err = ((*p - c).length() - 8.4).abs();
            // Linear interpolation along an edge of a curved field.
            assert!(err < 0.2, "{material:?}: vertex {p} is {err} off the sphere");
        }
    }
}

#[test]
fn stone_faces_are_flat_shaded() {
    let s = mesh(&test_maps::tilted_box(20, 5.2, Material::Stone));
    for t in s.indices.as_chunks::<3>().0 {
        let [a, b, c] = t.map(|i| s.positions[i as usize]);
        let Some(face) = (b - a).cross(c - a).try_normalize() else { continue };
        for &i in t {
            assert!(s.normals[i as usize].dot(face) > 0.9999);
        }
    }
}

#[test]
fn weights_follow_the_material() {
    let s = mesh(&test_maps::hills(16, Material::Sand));
    let ch = Material::Sand.channel().unwrap();
    for w in &s.weights {
        assert!((w.iter().sum::<f32>() - 1.0).abs() < 1e-5);
        assert_eq!(w[ch], 1.0);
    }
}

#[test]
fn mixed_materials_meet_in_one_mesh() {
    // Grass hills with a stone half: triangles of both, one closed sheet.
    let mut field = test_maps::hills(16, Material::Grass);
    for z in 0..16 {
        for y in 0..16 {
            for x in 8..16 {
                let s = field.get(x, y, z);
                field.set(x, y, z, Sample::new(s.density(), Material::Stone));
            }
        }
    }
    let s = mesh(&with_air_border(field));
    let (g, st) = (Material::Grass.channel().unwrap(), Material::Stone.channel().unwrap());
    assert!(s.weights.iter().any(|w| w[g] == 1.0) && s.weights.iter().any(|w| w[st] == 1.0));
    assert_closed(&s, "grass and stone", false);
}

/// `mesh_parallel` on real threads, `bands` of them.
fn mesh_threads(buffer: &VoxelBuffer, options: &MeshOptions, bands: usize) -> Surface {
    flying_edges::mesh_bands(buffer, &crate::Masks::of_buffer(buffer), options, bands, 1, |f, k| {
        std::thread::scope(|s| {
            for i in 0..k {
                s.spawn(move || f(i));
            }
        })
    })
}

#[test]
fn bands_mesh_exactly_as_one() {
    // Mixed stone and grass: flat-shaded copies and shared vertices meet on
    // the planes between bands.
    let hills = test_maps::hills(40, Material::Grass);
    let mixed = VoxelBuffer::from_fn(40, |x, y, z| {
        let s = hills.get(x, y, z);
        Sample::new(s.density(), if (x / 3 + y / 2 + z / 5) % 3 == 0 { Material::Stone } else { Material::Grass })
    });
    let maps = [
        ("sphere grass", test_maps::sphere(48, 20.0, Material::Grass)),
        ("sphere stone", test_maps::sphere(48, 20.0, Material::Stone)),
        ("tilted box", test_maps::tilted_box(32, 9.0, Material::Stone)),
        ("mixed hills", mixed),
        ("noise", test_maps::pseudo_random(24, 7)),
        ("diagonal pair", test_maps::diagonal_pair()),
        ("empty", test_maps::filled(16, Sample::AIR)),
    ];
    for (name, buffer) in &maps {
        let n = buffer.size();
        let mut all = vec![MeshOptions::default()];
        if n >= 12 {
            all.extend([MeshOptions::chunk(n), MeshOptions { owned: Some([3..n - 5, 1..n - 2, 4..n - 3]), wanted: None }]);
        }
        for options in all {
            let want = flying_edges::mesh(buffer, &options);
            for bands in [1, 2, 3, 7, 16, 64] {
                let got = mesh_threads(buffer, &options, bands);
                assert!(got == want, "{name}, {options:?}, {bands} bands: differs from the sequential mesh");
            }
        }
    }
}

#[test]
fn wanted_cells_leave_out_the_rest_exactly() {
    // Hills with stone and grass: the triangles meshed with only some cells
    // wanted are the full mesh's triangles of those cells, the same corners.
    let hills = test_maps::hills(40, Material::Grass);
    let buffer = VoxelBuffer::from_fn(40, |x, y, z| {
        let s = hills.get(x, y, z);
        Sample::new(s.density(), if (x / 3 + z / 5) % 2 == 0 { Material::Stone } else { Material::Grass })
    });
    let n = buffer.size();
    let options = MeshOptions::chunk(n);
    let full = flying_edges::mesh(&buffer, &options);
    // Cells wanted: a checkerboard of 7-cell blocks.
    let wanted_cell = |x: usize, y: usize, z: usize| (x / 7 + y / 7 + z / 7) % 2 == 0;
    let rows: Vec<u64> = (0..n * n).map(|r| (0..n).filter(|&x| wanted_cell(x, r % n, r / n)).fold(0u64, |b, x| b | 1 << x)).collect();
    let part = flying_edges::mesh(&buffer, &MeshOptions { wanted: Some(rows), ..options.clone() });
    let key = |t: [Vec3; 3]| {
        let mut k = t.map(|p| [p.x.to_bits(), p.y.to_bits(), p.z.to_bits()]);
        k.sort();
        k
    };
    // A triangle's cell: the floor of its middle (it lies in its cell).
    let cell_of = |t: [Vec3; 3]| ((t[0] + t[1] + t[2]) / 3.0).floor().as_uvec3();
    let mut want: Vec<_> = full.triangles().filter(|t| { let c = cell_of(*t); wanted_cell(c.x as usize, c.y as usize, c.z as usize) }).map(key).collect();
    let mut got: Vec<_> = part.triangles().map(key).collect();
    want.sort();
    got.sort();
    assert!(!got.is_empty() && got.len() < full.triangle_count());
    assert_eq!(got, want);
}

/// The table splits a cell's empty space as 6-connectivity of its empty
/// corners does (`docs/occluder/octant-connectivity.md`, Fact 1): two empty corners
/// lie in one piece of the cell cut by its triangles if and only if a path
/// of empty cube edges joins them. The faces were checked in
/// `docs/design/transvoxel-face-ambiguity.md`; this also covers the body
/// diagonals. Pieces are found by flood fill over a 12³ grid of points
/// inside the cell (none on a triangle's plane), a step
/// blocked where it crosses a triangle (vertices at edge midpoints).
#[test]
fn empty_corners_join_only_along_empty_edges() {
    use crate::tables::{EDGE_VERTEX_INDICES, TRIANGLE_TABLE, VERTEX_POSITIONS};
    use bevy_math::DVec3;
    const N: usize = 12;
    // Offsets per axis no small integer combination of which is a whole
    // number: no point lies on a triangle's plane.
    const OFFSET: [f64; 3] = [0.3141, 0.4473, 0.6211];
    let point = |i: usize, axis: usize| (i as f64 + OFFSET[axis]) / N as f64;
    let mid = |e: i8| {
        let (a, b) = EDGE_VERTEX_INDICES[e as usize];
        (VERTEX_POSITIONS[a].as_dvec3() + VERTEX_POSITIONS[b].as_dvec3()) * 0.5
    };
    // Whether segment p..q crosses triangle t (Möller–Trumbore).
    let crosses = |p: DVec3, q: DVec3, [a, b, c]: [DVec3; 3]| {
        let d = q - p;
        let (e1, e2) = (b - a, c - a);
        let h = d.cross(e2);
        let det = e1.dot(h);
        if det.abs() < 1e-12 {
            return false;
        }
        let s = p - a;
        let u = s.dot(h) / det;
        let k = s.cross(e1);
        let v = d.dot(k) / det;
        let t = e2.dot(k) / det;
        u >= 0.0 && v >= 0.0 && u + v <= 1.0 && (0.0..=1.0).contains(&t)
    };
    let idx = |x: usize, y: usize, z: usize| x + N * (y + N * z);
    for case in 0..256usize {
        let row = TRIANGLE_TABLE[case];
        let tris: Vec<[DVec3; 3]> = row.chunks(3).take_while(|t| t[0] >= 0).map(|t| [mid(t[0]), mid(t[1]), mid(t[2])]).collect();
        // Pieces: a label per grid point.
        let mut label = vec![usize::MAX; N * N * N];
        let mut pieces = 0;
        for start in 0..N * N * N {
            if label[start] != usize::MAX {
                continue;
            }
            label[start] = pieces;
            let mut stack = vec![start];
            while let Some(i) = stack.pop() {
                let (x, y, z) = (i % N, i / N % N, i / (N * N));
                let p = DVec3::new(point(x, 0), point(y, 1), point(z, 2));
                for (axis, dir) in [(0, -1i32), (0, 1), (1, -1), (1, 1), (2, -1), (2, 1)] {
                    let mut c = [x as i32, y as i32, z as i32];
                    c[axis] += dir;
                    if c[axis] < 0 || c[axis] >= N as i32 {
                        continue;
                    }
                    let j = idx(c[0] as usize, c[1] as usize, c[2] as usize);
                    if label[j] != usize::MAX {
                        continue;
                    }
                    let q = DVec3::new(point(c[0] as usize, 0), point(c[1] as usize, 1), point(c[2] as usize, 2));
                    if tris.iter().any(|&t| crosses(p, q, t)) {
                        continue;
                    }
                    label[j] = pieces;
                    stack.push(j);
                }
            }
            pieces += 1;
        }
        let empty = |c: usize| case >> c & 1 == 1;
        let piece_of = |c: usize| {
            let v = VERTEX_POSITIONS[c];
            let at = |f: f32| if f == 0.0 { 0 } else { N - 1 };
            label[idx(at(v.x), at(v.y), at(v.z))]
        };
        // The fill finds the pieces: one for a uniform cell; two empty
        // corners on a face or body diagonal each alone; two solid corners
        // join on a face diagonal, not on the body diagonal (no face holds
        // both).
        match case {
            0 | 255 => assert_eq!(pieces, 1),
            0b1001 | 0b1000_0001 | 0b0111_1110 => assert_eq!(pieces, 3, "case {case}"),
            0b1111_0110 => assert_eq!(pieces, 2, "case {case}: solid joins diagonally"),
            _ => {}
        }
        // Every piece holds a corner, and no piece holds both kinds.
        for p in 0..pieces {
            let corners: Vec<usize> = (0..8).filter(|&c| piece_of(c) == p).collect();
            assert!(!corners.is_empty(), "case {case}: piece {p} holds no corner");
            assert!(corners.iter().all(|&c| empty(c) == empty(corners[0])), "case {case}: piece {p} holds empty and solid corners {corners:?}");
        }
        // Empty corners joined along empty edges, by union-find.
        let mut root: [usize; 8] = std::array::from_fn(|c| c);
        fn find(root: &mut [usize; 8], mut c: usize) -> usize {
            while root[c] != c {
                c = root[c];
            }
            c
        }
        for &(a, b) in &EDGE_VERTEX_INDICES {
            if empty(a) && empty(b) {
                let (ra, rb) = (find(&mut root, a), find(&mut root, b));
                root[ra] = rb;
            }
        }
        for a in (0..8).filter(|&c| empty(c)) {
            for b in (0..8).filter(|&c| empty(c) && c > a) {
                let joined = find(&mut root, a) == find(&mut root, b);
                assert_eq!(piece_of(a) == piece_of(b), joined, "case {case}: corners {a} and {b} in one piece: {}, joined by empty edges: {joined}", piece_of(a) == piece_of(b));
            }
        }
    }
}
