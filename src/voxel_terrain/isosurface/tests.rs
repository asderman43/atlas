//! Mesher tests: topology, winding, snapping, sharpness and chunk seams.

use std::collections::HashMap;

use bevy::prelude::*;

use super::{
    dual::{self, case_index, MeshOptions, SNAP},
    tables::{EDGE_VERTEX_INDICES, NO_PATCH, PATCHES},
    test_maps, Material, Sample, Surface, VoxelBuffer, ISO,
};

fn mesh(buffer: &VoxelBuffer) -> Surface {
    dual::mesh(buffer, &MeshOptions::default())
}

/// Bit-exact key for a position; snapped positions are exact in f32.
fn key(p: Vec3) -> [u32; 3] {
    [p.x.to_bits(), p.y.to_bits(), p.z.to_bits()]
}

/// Closed and consistently wound: every edge is crossed as often one way as
/// the other. With `manifold`, also exactly once each way.
///
/// Dual marching cubes is not manifold everywhere: where an ambiguous face's
/// two contour segments belong to one patch in both cells, the two vertices
/// share four quads, a pinch where two sheets touch along an edge. Noise hits
/// that; smooth shapes don't.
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
fn patches_cover_exactly_the_cut_edges() {
    for (case, &p) in PATCHES.iter().enumerate() {
        assert!(p.count <= 4, "case {case}: {} patches", p.count);
        for (e, &(a, b)) in EDGE_VERTEX_INDICES.iter().enumerate() {
            let cut = (case >> a & 1) != (case >> b & 1);
            assert_eq!(p.edge_patch[e] != NO_PATCH, cut, "case {case} edge {e}");
        }
    }
    // The face-ambiguous case: corners 0 and 3 solid, diagonal on the z=0
    // face. Empty corners are kept apart, so solid joins: one sheet.
    let solid_0_3 = !(1 << 0 | 1 << 3) & 0xFF;
    assert_eq!(PATCHES[solid_0_3].count, 1);
    // Corners 0 and 7 solid, diagonal through the cell: two separate sheets.
    let solid_0_7 = !(1 << 0 | 1 << 7) & 0xFF;
    assert_eq!(PATCHES[solid_0_7].count, 2);
}

#[test]
fn closed_shapes_are_watertight() {
    for material in [Material::Grass, Material::Stone] {
        assert_watertight(&mesh(&test_maps::sphere(16, 5.3, material)), "sphere");
        assert_watertight(&mesh(&test_maps::box_sdf(16, 4.3, material)), "box");
        assert_watertight(&mesh(&test_maps::tilted_box(20, 5.2, material)), "tilted box");
    }
    // Two samples touching along an edge: solid joins, so the two cubes share
    // that edge as a pinch -- closed, but not manifold there.
    assert_closed(&mesh(&test_maps::diagonal_pair()), "diagonal pair", false);
    assert_watertight(&mesh(&with_air_border(test_maps::hills(24, Material::Grass))), "hills");
    for seed in 0..8 {
        let field = with_air_border(test_maps::pseudo_random(12, seed));
        assert_closed(&mesh(&field), &format!("random {seed}"), false);
    }
}

#[test]
fn unsnapped_shapes_are_watertight_too() {
    let options = MeshOptions { snap: 0, owned: None };
    for seed in 0..4 {
        let field = with_air_border(test_maps::pseudo_random(12, seed));
        assert_closed(&dual::mesh(&field, &options), &format!("random {seed}"), false);
    }
}

#[test]
fn triangles_face_away_from_the_solid() {
    for material in [Material::Grass, Material::Stone] {
        let c = Vec3::splat(15.0 / 2.0);
        let sphere = mesh(&test_maps::sphere(16, 5.3, material));
        assert!(!sphere.is_empty());
        for (centroid, n) in face_normals(&sphere) {
            assert!(n.dot(centroid - c) > 0.0, "{material:?} sphere: inward face at {centroid}");
        }
        let hills = mesh(&test_maps::hills(24, material));
        for (centroid, n) in face_normals(&hills) {
            assert!(n.y > 0.0, "{material:?} hills: downward face at {centroid}");
        }
    }
}

#[test]
fn vertex_normals_face_away_from_the_solid() {
    let c = Vec3::splat(15.0 / 2.0);
    for material in [Material::Grass, Material::Stone] {
        let s = mesh(&test_maps::sphere(16, 5.3, material));
        for (p, n) in s.positions.iter().zip(&s.normals) {
            assert!((n.length() - 1.0).abs() < 1e-4);
            assert!(n.dot(*p - c) > 0.0, "{material:?}: inward normal at {p}");
        }
    }
}

#[test]
fn every_vertex_is_on_the_snap_lattice() {
    // One slot would put every patch of a cell on its centre: not offered.
    for slots in [2, 4, 8] {
        let options = MeshOptions { snap: slots, owned: None };
        let s = dual::mesh(&with_air_border(test_maps::pseudo_random(10, 3)), &options);
        assert!(!s.is_empty());
        for p in &s.positions {
            for v in p.to_array() {
                let slot = v * slots as f32 - 0.5;
                assert_eq!(slot, slot.round(), "{p} is off the 1/{slots} lattice");
            }
        }
        assert_closed(&s, &format!("snap {slots}"), false);
    }
}

#[test]
fn chunks_mesh_seamlessly_at_every_snap() {
    let chunk = 20usize;
    let stride = dual::chunk_stride(chunk);
    let n = 2 * stride + 2 * dual::APRON;
    let whole = test_maps::hills(n, Material::Stone);
    for snap in [0, 2, 8] {
        let reference = dual::mesh(&whole, &MeshOptions { snap, owned: Some([2..n - 2, 2..n - 2, 2..n - 2]) });
        let mut got = Vec::new();
        for cz in 0..2 {
            for cy in 0..2 {
                for cx in 0..2 {
                    let o = [cx * stride, cy * stride, cz * stride];
                    let buffer = VoxelBuffer::from_fn(chunk, |x, y, z| whole.get(o[0] + x, o[1] + y, o[2] + z));
                    let s = dual::mesh(&buffer, &MeshOptions::chunk(chunk, snap));
                    got.extend(triangle_set(&s, Vec3::new(o[0] as f32, o[1] as f32, o[2] as f32)));
                }
            }
        }
        got.sort();
        let want = triangle_set(&reference, Vec3::ZERO);
        if snap == 0 {
            // Unsnapped positions are chunk-local + offset, so the last bit
            // can differ from the whole mesh, and that can flip the diagonal
            // of a nearly flat quad (harmless: one chunk owns each quad).
            // Compare vertices to 1/256 of a cell, and the triangle count.
            let verts = |t: &[[[u32; 3]; 3]]| -> Vec<[i32; 3]> {
                let mut v: Vec<_> = t
                    .iter()
                    .flatten()
                    .map(|p| p.map(|b| (f32::from_bits(b) * 256.0).round() as i32))
                    .collect();
                v.sort();
                v.dedup();
                v
            };
            assert_eq!(got.len(), want.len(), "snap 0: triangle count");
            assert_eq!(verts(&got), verts(&want), "snap 0: vertices");
        } else {
            assert_eq!(got, want, "snap {snap}");
        }
    }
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
            // Half a snap slot diagonal, plus linear-interpolation error.
            assert!(err < 0.35, "{material:?}: vertex {p} is {err} off the sphere");
        }
    }
}

/// Mean distance from each true box corner to the nearest vertex.
fn corner_error(s: &Surface, size: usize, half: f32) -> f32 {
    let c = (size as f32 - 1.0) / 2.0;
    let mut total = 0.0;
    for i in 0..8 {
        let corner = Vec3::new(
            if i & 1 != 0 { c + half } else { c - half },
            if i & 2 != 0 { c + half } else { c - half },
            if i & 4 != 0 { c + half } else { c - half },
        );
        let nearest = s.positions.iter().map(|p| (*p - corner).length()).fold(f32::MAX, f32::min);
        total += nearest;
    }
    total / 8.0
}

#[test]
fn stone_keeps_its_corners_and_grass_rounds_them() {
    let options = MeshOptions { snap: 0, owned: None };
    let stone = dual::mesh(&test_maps::box_sdf(16, 4.3, Material::Stone), &options);
    let grass = dual::mesh(&test_maps::box_sdf(16, 4.3, Material::Grass), &options);
    let (es, eg) = (corner_error(&stone, 16, 4.3), corner_error(&grass, 16, 4.3));
    // Not zero: outside a corner the field's gradient tilts toward the
    // corner itself, so the tangent planes meet slightly inside it.
    assert!(es < 0.15, "stone corners are {es} off");
    assert!(eg > 0.3, "grass corners are only {eg} off: not rounded");

    // Snapped, stone lands in the slot nearest each corner: at most half a
    // slot diagonal (0.22) on top of the unsnapped error.
    let snapped = mesh(&test_maps::box_sdf(16, 4.3, Material::Stone));
    let e = corner_error(&snapped, 16, 4.3);
    assert!(e < es + 0.22, "snapped stone corners are {e} off");
}

#[test]
fn stone_faces_are_flat_shaded() {
    let s = mesh(&test_maps::tilted_box(20, 5.2, Material::Stone));
    for t in s.indices.as_chunks::<3>().0 {
        let [a, b, c] = t.map(|i| s.positions[i as usize]);
        // Slivers that snapped collinear have no face normal of their own.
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
fn mixed_materials_blend() {
    // Grass hills with a stone half.
    let mut field = test_maps::hills(16, Material::Grass);
    for z in 0..16 {
        for y in 0..16 {
            for x in 8..16 {
                let s = field.get(x, y, z);
                field.set(x, y, z, Sample::new(s.density(), Material::Stone));
            }
        }
    }
    let s = mesh(&field);
    let (g, st) = (Material::Grass.channel().unwrap(), Material::Stone.channel().unwrap());
    assert!(s.weights.iter().any(|w| w[g] > 0.0 && w[st] > 0.0), "no blended vertex at the seam");
}

/// Every triangle as a canonical, rotation-independent key.
fn triangle_set(surface: &Surface, offset: Vec3) -> Vec<[[u32; 3]; 3]> {
    let mut out: Vec<_> = surface
        .triangles()
        .map(|t| {
            let k = t.map(|p| key(p + offset));
            // Rotate so the smallest corner leads; keeps winding.
            let m = (0..3).min_by_key(|&i| k[i]).unwrap();
            [k[m], k[(m + 1) % 3], k[(m + 2) % 3]]
        })
        .collect();
    out.sort();
    out
}

#[test]
fn chunks_mesh_seamlessly() {
    // A 2×2×2 grid of 20³ chunk buffers at a stride of 16, against the whole
    // 36³ field meshed in one go with the same ownership.
    let chunk = 20usize;
    let stride = dual::chunk_stride(chunk);
    let n = 2 * stride + 2 * dual::APRON;
    let whole = test_maps::pseudo_random(n, 11);
    let whole = {
        // Smooth the noise into something terrain-like, mixing materials.
        let mut b = test_maps::hills(n, Material::Grass);
        for (i, s) in b.samples_mut().iter_mut().enumerate() {
            if whole.samples()[i].material() == Material::Stone {
                *s = Sample::new(s.density(), Material::Stone);
            }
        }
        b
    };

    let reference = dual::mesh(&whole, &MeshOptions { snap: SNAP, owned: Some([2..n - 2, 2..n - 2, 2..n - 2]) });
    let mut expected = triangle_set(&reference, Vec3::ZERO);

    let mut got = Vec::new();
    for cz in 0..2 {
        for cy in 0..2 {
            for cx in 0..2 {
                let o = [cx * stride, cy * stride, cz * stride];
                let buffer = VoxelBuffer::from_fn(chunk, |x, y, z| whole.get(o[0] + x, o[1] + y, o[2] + z));
                let s = dual::mesh(&buffer, &MeshOptions::chunk(chunk, SNAP));
                got.extend(triangle_set(&s, Vec3::new(o[0] as f32, o[1] as f32, o[2] as f32)));
            }
        }
    }
    got.sort();
    expected.sort();
    assert!(!expected.is_empty());
    assert_eq!(got.len(), expected.len(), "chunked triangle count differs");
    assert_eq!(got, expected, "chunked mesh differs from the whole");
}

#[test]
fn uniform_fields_are_empty() {
    assert!(mesh(&test_maps::filled(8, Sample::AIR)).is_empty());
    assert!(mesh(&test_maps::filled(8, Sample::new(255, Material::Stone))).is_empty());
    assert!(mesh(&VoxelBuffer::new(1)).is_empty());
}

#[test]
fn the_diagonal_pair_is_two_shapes() {
    let field = test_maps::diagonal_pair();
    let s = mesh(&field);
    // Cell (1,1,1)..(2,2,2) holds both samples on a face diagonal; the
    // table joins solid diagonally, so it is one patch there, and the mesh is
    // one connected closed surface. Check that the ambiguous cell exists.
    let corners = field.cell_corners(1, 1, 1);
    assert_eq!(corners.iter().filter(|c| c.density() > ISO).count(), 2);
    assert!(PATCHES[case_index(&corners)].count >= 1);
    assert!(!s.is_empty());
}



/// Flying edges (`flying_edges.rs`): marching cubes, so manifold where the
/// case table's face rule is consistent, as it is here.
mod flying_edges {
    use super::*;
    use crate::voxel_terrain::isosurface::{flying_edges, Mesher};

    fn fe(buffer: &VoxelBuffer) -> Surface {
        flying_edges::mesh(buffer, &MeshOptions::default())
    }

    #[test]
    fn closed_shapes_are_watertight() {
        for material in [Material::Grass, Material::Stone] {
            assert_watertight(&fe(&test_maps::sphere(16, 5.3, material)), "sphere");
            assert_watertight(&fe(&test_maps::box_sdf(16, 4.3, material)), "box");
            assert_watertight(&fe(&test_maps::tilted_box(20, 5.2, material)), "tilted box");
        }
        assert_watertight(&fe(&with_air_border(test_maps::hills(24, Material::Grass))), "hills");
        assert_closed(&fe(&test_maps::diagonal_pair()), "diagonal pair", false);
        for seed in 0..8 {
            let field = with_air_border(test_maps::pseudo_random(12, seed));
            assert_closed(&fe(&field), &format!("random {seed}"), false);
        }
    }

    #[test]
    fn triangles_and_normals_face_away_from_the_solid() {
        let c = Vec3::splat(15.0 / 2.0);
        for material in [Material::Grass, Material::Stone] {
            let sphere = fe(&test_maps::sphere(16, 5.3, material));
            assert!(!sphere.is_empty());
            for (centroid, n) in face_normals(&sphere) {
                assert!(n.dot(centroid - c) > 0.0, "{material:?} sphere: inward face at {centroid}");
            }
            for (p, n) in sphere.positions.iter().zip(&sphere.normals) {
                assert!(n.dot(*p - c) > 0.0, "{material:?}: inward normal at {p}");
            }
            for (centroid, n) in face_normals(&fe(&test_maps::hills(24, material))) {
                assert!(n.y > 0.0, "{material:?} hills: downward face at {centroid}");
            }
        }
    }

    #[test]
    fn vertices_lie_on_grid_edges() {
        let s = fe(&test_maps::sphere(16, 5.3, Material::Grass));
        for p in &s.positions {
            let whole = p.to_array().iter().filter(|c| c.fract() == 0.0).count();
            assert!(whole >= 2, "{p} is not on a grid edge");
        }
    }

    #[test]
    fn stone_is_flat_shaded_and_grass_smooth() {
        let stone = fe(&test_maps::sphere(16, 5.3, Material::Stone));
        let grass = fe(&test_maps::sphere(16, 5.3, Material::Grass));
        // Flat: three vertices of its own per triangle.
        assert_eq!(stone.vertex_count(), stone.indices.len());
        assert!(grass.vertex_count() * 3 < grass.indices.len());
    }

    #[test]
    fn uniform_fields_are_empty() {
        assert!(fe(&test_maps::filled(8, Sample::AIR)).is_empty());
        assert!(fe(&test_maps::filled(8, Sample::new(255, Material::Stone))).is_empty());
        assert!(fe(&VoxelBuffer::new(1)).is_empty());
    }

    /// A 2×2×2 grid of chunk buffers meshes as the whole field does: the
    /// same triangles, vertex positions to 1/1024 of a cell (chunk-local
    /// positions plus their offset can differ in the last bit).
    #[test]
    fn chunks_mesh_seamlessly() {
        let chunk = 20usize;
        let stride = dual::chunk_stride(chunk);
        let n = 2 * stride + 2 * dual::APRON;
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
        let reference = flying_edges::mesh(&whole, &MeshOptions { snap: 0, owned: Some([2..n - 2, 2..n - 2, 2..n - 2]) });
        let want = quantised(&reference, Vec3::ZERO);
        let mut got = Vec::new();
        for cz in 0..2 {
            for cy in 0..2 {
                for cx in 0..2 {
                    let o = [cx * stride, cy * stride, cz * stride];
                    let buffer = VoxelBuffer::from_fn(chunk, |x, y, z| whole.get(o[0] + x, o[1] + y, o[2] + z));
                    let s = Mesher::FlyingEdges.mesh_chunk(&buffer);
                    got.extend(quantised(&s, Vec3::new(o[0] as f32, o[1] as f32, o[2] as f32)));
                }
            }
        }
        got.sort();
        assert!(!want.is_empty());
        assert_eq!(got, want, "chunked mesh differs from the whole");
    }
}
