use std::collections::HashMap;

use super::*;
use crate::{chunk, flying_edges::mesh_chunk, test_maps};
use atlas_voxel::CHUNK;

/// The chunks the game has, and the coarser ones.
const SIZES: [usize; 2] = [CHUNK, 64];

type Corner = [u32; 3];

fn corners(mesh: &Packed) -> Vec<[Corner; 3]> {
    let at: Vec<Corner> = mesh.indexes.iter().map(|i| mesh.positions[i].map(f32::to_bits)).collect();
    at.as_chunks::<3>().0.to_vec()
}

/// The directed edges that aren't met as often the other way, by their ends to the bit: none in a
/// closed body, and none where an edge ends on the middle of another. Only along the chunk's own
/// twelve edges, where two caps meet, may one have corners the other lacks: there edges count by
/// the stretches between all corners on that line.
fn open_edges(meshes: &[Packed], size: usize) -> Vec<[[f32; 3]; 2]> {
    let on_face = |v: u32| v == (APRON as f32).to_bits() || v == ((size - APRON) as f32).to_bits();
    // The axis of the chunk's edge both ends lie on.
    let along = |a: Corner, b: Corner| (0..3).find(|&k| (0..3).all(|o| o == k || a[o] == b[o] && on_face(a[o])));
    let edges: Vec<[Corner; 2]> = meshes.iter().flat_map(corners).flat_map(|t| [[t[0], t[1]], [t[1], t[2]], [t[2], t[0]]]).filter(|[a, b]| a != b).collect();
    let mut lines: HashMap<(usize, Corner), Vec<f32>> = HashMap::new();
    let line = |axis: usize, mut p: Corner| {
        p[axis] = 0;
        (axis, p)
    };
    for &[a, b] in &edges {
        if let Some(k) = along(a, b) {
            lines.entry(line(k, a)).or_default().extend([a, b].map(|p| f32::from_bits(p[k])));
        }
    }
    let mut count: HashMap<[Corner; 2], i32> = HashMap::new();
    let mut add = |a: Corner, b: Corner| {
        *count.entry([a, b]).or_default() += 1;
        *count.entry([b, a]).or_default() -= 1;
    };
    lines.values_mut().for_each(|l| {
        l.sort_by(f32::total_cmp);
        l.dedup();
    });
    for [a, b] in edges {
        let Some(k) = along(a, b) else {
            add(a, b);
            continue;
        };
        let (from, to) = (f32::from_bits(a[k]), f32::from_bits(b[k]));
        let mut stops: Vec<f32> = lines[&line(k, a)].iter().copied().filter(|&v| v >= from.min(to) && v <= from.max(to)).collect();
        if to < from {
            stops.reverse();
        }
        let at = |v: f32| {
            let mut p = a;
            p[k] = v.to_bits();
            p
        };
        stops.windows(2).for_each(|w| add(at(w[0]), at(w[1])));
    }
    count.into_iter().filter(|(_, n)| *n > 0).map(|(e, _)| e.map(|p| p.map(f32::from_bits))).collect()
}

fn body(buffer: &VoxelBuffer) -> Vec<Packed> {
    let masks = Masks::of_buffer(buffer);
    let sky = Sky::of(&masks, true);
    let mut all: Vec<Packed> = (0..6).filter_map(|face| Outline::of(buffer, &masks, &sky, face).map(|o| o.cap())).collect();
    // The game's mesher takes its own size only; the plain one is held to it.
    all.extend(if buffer.size() == CHUNK { chunk::mesh(buffer, &masks, &sky) } else { Packed::of_surface(&mesh_chunk(buffer), |p| sky.at(&masks, p)) });
    all
}

fn maps(size: usize) -> Vec<(&'static str, VoxelBuffer)> {
    let half = size as f32 / 2.0;
    let mut maps = vec![
        ("hills", test_maps::hills(size, Material::Grass)),
        ("ball", test_maps::sphere(size, half - 2.5, Material::Stone)),
        ("ball past the faces", test_maps::sphere(size, half + 4.0, Material::Stone)),
        ("rock", test_maps::filled(size, Sample::new(255, Material::Stone))),
    ];
    maps.extend((1..5).map(|seed| ("noise", test_maps::pseudo_random(size, seed))));
    maps
}

/// The proof there is no seam to close: every chunk is a closed body, wound one way.
#[test]
fn a_chunk_and_its_caps_are_closed() {
    for size in SIZES {
        for (name, buffer) in maps(size) {
            let body = body(&buffer);
            let open = open_edges(&body, size);
            assert!(open.is_empty(), "{size} a side, {name}: {} open edges, e.g. {:?}", open.len(), &open[..open.len().min(4)]);
        }
    }
}

/// Its inside is on the inside: the volume the triangles close off is that of its rock.
#[test]
fn caps_face_out_of_the_rock() {
    for size in SIZES {
        let owned = APRON..size - APRON;
        for (name, buffer) in maps(size) {
            let mut volume = 0.0f64;
            for mesh in body(&buffer) {
                for t in corners(&mesh) {
                    let [a, b, c] = t.map(|p| Vec3::from(p.map(f32::from_bits)).as_dvec3() - size as f64 / 2.0);
                    volume += a.dot(b.cross(c)) / 6.0;
                }
            }
            let of = || owned.clone();
            let solid = of().flat_map(|z| of().flat_map(move |y| (APRON..size - APRON).map(move |x| (x, y, z)))).filter(|&(x, y, z)| buffer.get(x, y, z).is_solid()).count() as f64;
            // Half a cell may be missing or over all round: more of a small chunk than of a large one.
            let cells = (size - 2 * APRON) as f64;
            assert!((volume - solid).abs() < 7.2 / cells * cells.powi(3) && volume > 0.0, "{size} a side, {name}: {volume} within, {solid} solid samples");
        }
    }
}

#[test]
fn a_face_of_rock_is_two_triangles_and_one_of_air_none() {
    let make = |b: &VoxelBuffer, face| {
        let masks = Masks::of_buffer(b);
        Outline::of(b, &masks, &Sky::of(&masks, false), face).map(|o| o.cap())
    };
    for size in SIZES {
        let rock = test_maps::filled(size, Sample::new(255, Material::Stone));
        let air = test_maps::filled(size, Sample::AIR);
        for face in 0..6 {
            assert_eq!(make(&air, face), None);
            let got = make(&rock, face).unwrap();
            assert_eq!((got.triangle_count(), got.positions.len()), (2, 4), "{size} a side, face {face}");
            // And the one made without samples is the same body's.
            let whole: Vec<Packed> = (0..6).map(|f| if f == face { wall(size, f, Material::Stone) } else { make(&rock, f).unwrap() }).collect();
            assert!(open_edges(&whole, size).is_empty(), "{size} a side, face {face}");
        }
    }
}

/// Real chunks at the borders between levels, as they are and with balls dug through those
/// borders: each is a closed body, so nothing is open between any two of them, whatever their
/// levels. And their caps meet: over the shared face, rock on one side only is what one of them
/// covers and the other doesn't.
#[test]
fn real_chunks_of_two_levels_are_closed_dug_or_not() {
    use atlas_world::{edits::EditStore, generator::WorldGen, lod::{ancestor, node_buffer, select, BoundsCache, NodeKey, Window, VIEW}, terrain::STRIDE};
    use bevy_math::{IVec3, UVec3};
    let (gen, cache) = (WorldGen::default(), BoundsCache::default());
    let window = Window::at_origin(UVec3::new(4, 2, 4));
    let mut pairs: Vec<(NodeKey, usize, NodeKey)> = Vec::new();
    // Hills, a hillside, mountains, over deep caves.
    for eye in [Vec3::new(-400.0, 60.0, 500.0), Vec3::new(-1659.6, 46.2, 435.2), Vec3::new(900.0, 200.0, -700.0), Vec3::new(1470.0, -30.0, 1230.0)] {
        let leaves = select(eye, window, VIEW, &Default::default()).leaves;
        for level in 0..5 {
            let of = leaves.iter().filter(|k| k.level == level && k.index.y <= 1 && k.index.y >= -1 - (level == 0) as i32);
            let at_border = of.flat_map(|k| (0..6).map(move |face| (*k, face))).filter_map(|(k, face)| {
                let mut index = k.index;
                index[face / 2] += if face.is_multiple_of(2) { -1 } else { 1 };
                let coarse = ancestor(NodeKey { level, index }, level + 1);
                leaves.contains(&coarse).then_some((k, face, coarse))
            });
            pairs.extend(at_border.step_by(17).take(2));
        }
    }
    let (mut met, mut covered) = (0, 0.0);
    for (i, &(fine, face, coarse)) in pairs.iter().enumerate() {
        // Every other pair is dug: balls round points of the shared face, one of rock.
        let mut edits = EditStore::default();
        if i % 2 == 1 {
            let step = fine.step();
            for ball in 0..4 {
                let mut at = fine.min() + IVec3::new(17 + 11 * ball, 41 - 9 * ball, 13 + 13 * ball) * STRIDE as i32 / 60 * step;
                at[face / 2] = if face.is_multiple_of(2) { fine.min() } else { fine.max() }[face / 2];
                for z in -7..=7 {
                    for y in -7..=7 {
                        for x in -7..=7 {
                            let d = 6.3 - Vec3::new(x as f32, y as f32, z as f32).length();
                            if d > -1.0 {
                                let density = atlas_voxel::density_from_distance(if ball == 3 { d } else { -d });
                                edits.set(at + IVec3::new(x, y, z) * step, Sample::new(density, Material::Dirt));
                            }
                        }
                    }
                }
            }
        }
        let bodies = [fine, coarse].map(|k| {
            let o = k.sample_origin();
            let buffer = node_buffer(k, &gen, &edits.overlay(o, o + CHUNK as i32 * k.step()), &cache)?;
            let open = open_edges(&body(&buffer), CHUNK);
            assert!(open.is_empty(), "{k:?}, dug: {}: {} open edges, e.g. {:?}", i % 2 == 1, open.len(), &open[..open.len().min(4)]);
            Some(buffer)
        });
        if let [Some(f), Some(c)] = bodies {
            met += 1;
            let cap = |b: &VoxelBuffer, face| {
                let masks = Masks::of_buffer(b);
                Outline::of(b, &masks, &Sky::of(&masks, false), face).map(|o| o.cap())
            };
            // On one plane, each seen from the other's side.
            for (key, mesh, face) in [(fine, cap(&f, face), face), (coarse, cap(&c, face ^ 1), face ^ 1)] {
                let plane = if face.is_multiple_of(2) { key.min() } else { key.max() }[face / 2] as f32;
                for t in mesh.iter().flat_map(corners) {
                    let [a, b, c] = t.map(|p| key.to_world(Vec3::from(p.map(f32::from_bits))));
                    assert!([a, b, c].iter().all(|p| p[face / 2] == plane), "{key:?}: a corner off the shared plane");
                    let out = (b - a).cross(c - a)[face / 2] * if face.is_multiple_of(2) { -1.0 } else { 1.0 };
                    assert!(out > -1e-3 * (key.step() * key.step()) as f32, "{key:?} face {face}: a triangle faces in");
                    covered += out as f64;
                }
            }
        }
    }
    assert!(met > 20 && covered > 0.0, "only {met} pairs with a surface on both sides");
}
