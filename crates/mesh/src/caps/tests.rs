use std::collections::HashMap;

use super::*;
use crate::{chunk, sun::Sun, test_maps};

type Corner = [u32; 3];

fn corners(mesh: &Packed) -> Vec<[Corner; 3]> {
    let at: Vec<Corner> = mesh.indexes.iter().map(|i| mesh.positions[i].map(f32::to_bits)).collect();
    at.as_chunks::<3>().0.to_vec()
}

/// The directed edges that aren't met as often the other way, by their ends to the bit: none in a
/// closed body, and none where an edge ends on the middle of another. Only along the chunk's own
/// twelve edges, where two caps meet, may one have corners the other lacks: there edges count by
/// the stretches between all corners on that line.
fn open_edges(meshes: &[Packed]) -> Vec<[[f32; 3]; 2]> {
    let on_face = |v: u32| v == 2f32.to_bits() || v == 62f32.to_bits();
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

/// All the steps of the sun.
fn land(p: Vec3) -> f32 {
    ((p.x + 3.0 * p.y + 5.0 * p.z) * 0.07).fract()
}

/// The six caps' outlines, where there are any.
fn outlines(buffer: &VoxelBuffer, open_top: bool) -> [Option<Outline>; 6] {
    let masks = Masks::of_buffer(buffer);
    let (sky, sun) = (Sky::of(&masks, open_top), Sun::of(&masks, &land));
    std::array::from_fn(|face| Outline::of(buffer, &masks, &sky, &sun, face))
}

fn body(buffer: &VoxelBuffer) -> Vec<Packed> {
    let masks = Masks::of_buffer(buffer);
    let mut all: Vec<Packed> = outlines(buffer, true).iter().flatten().map(Outline::cap).collect();
    all.extend(chunk::mesh(buffer, &masks, &Sky::of(&masks, true), &Sun::of(&masks, &land)));
    all
}

/// A cap's vertex on the contour is one of the chunk's: the same sun and sky light, kept on disk
/// too.
#[test]
fn caps_carry_the_light_of_the_chunk() {
    // Rock with balls out of it, so that shadows and contours cross the faces.
    let arches = VoxelBuffer::from_fn(64, |x, y, z| {
        let air = [(2.0, 30.0, 20.0), (40.0, 40.0, 62.0), (62.0, 20.0, 30.0)].iter().any(|&(a, b, c)| Vec3::new(x as f32 - a, y as f32 - b, z as f32 - c).length() < 14.3);
        Sample::new(if air || y > 44 { 0 } else { 255 }, Material::Moss)
    });
    let masks = Masks::of_buffer(&arches);
    let (sky, sun) = (Sky::of(&masks, true).occluding(1.5), Sun::of(&masks, &land));
    let mesh = chunk::mesh(&arches, &masks, &sky, &sun).expect("a surface");
    let light = |m: &Packed, v: usize| m.normals[v][3].unsigned_abs();
    let chunk: HashMap<Corner, (u8, u8)> = (0..mesh.positions.len()).map(|v| (mesh.positions[v].map(f32::to_bits), (mesh.sun(v), light(&mesh, v)))).collect();
    let (mut met, mut lights) = (std::collections::HashSet::new(), std::collections::HashSet::new());
    for (face, outline) in (0..6).map(|f| Outline::of(&arches, &masks, &sky, &sun, f)).enumerate() {
        let Some(outline) = outline else { continue };
        let mut bytes = Vec::new();
        outline.to_bytes(&mut bytes);
        assert_eq!(Outline::from_bytes(&mut &bytes[..], 64, face).as_ref(), Some(&outline), "face {face}");
        let cap = outline.cap();
        for (v, p) in cap.positions.iter().enumerate() {
            if let Some(&(s, a)) = chunk.get(&p.map(f32::to_bits)) {
                assert_eq!((cap.sun(v), light(&cap, v)), (s, a), "sun and sky light, face {face}, at {p:?}");
                met.insert(s);
                lights.insert(a);
            }
        }
    }
    assert!(met.len() > 8, "only {} steps of the sun compared", met.len());
    assert!(lights.len() > 8, "only {} sky lights compared", lights.len());
}

fn maps() -> Vec<(&'static str, VoxelBuffer)> {
    let mut maps = vec![
        ("hills", test_maps::hills(64, Material::Grass)),
        ("ball", test_maps::sphere(64, 29.5, Material::Stone)),
        ("ball past the faces", test_maps::sphere(64, 36.0, Material::Stone)),
        ("rock", test_maps::filled(64, Sample::new(255, Material::Stone))),
    ];
    maps.extend((1..5).map(|seed| ("noise", test_maps::pseudo_random(64, seed))));
    maps
}

/// The proof there is no seam to close: every chunk is a closed body, wound one way.
#[test]
fn a_chunk_and_its_caps_are_closed() {
    for (name, buffer) in maps() {
        let body = body(&buffer);
        let open = open_edges(&body);
        assert!(open.is_empty(), "{name}: {} open edges, e.g. {:?}", open.len(), &open[..open.len().min(4)]);
    }
}

/// Its inside is on the inside: the volume the triangles close off is that of its rock.
#[test]
fn caps_face_out_of_the_rock() {
    for (name, buffer) in maps() {
        let mut volume = 0.0f64;
        for mesh in body(&buffer) {
            for t in corners(&mesh) {
                let [a, b, c] = t.map(|p| Vec3::from(p.map(f32::from_bits)).as_dvec3() - 32.0);
                volume += a.dot(b.cross(c)) / 6.0;
            }
        }
        let solid = (2..62).flat_map(|z| (2..62).flat_map(move |y| (2..62).map(move |x| (x, y, z)))).filter(|&(x, y, z)| buffer.get(x, y, z).is_solid()).count() as f64;
        assert!((volume - solid).abs() < 0.12 * 216_000.0 && volume > 0.0, "{name}: {volume} within, {solid} solid samples");
    }
}

#[test]
fn a_face_of_rock_is_two_triangles_and_one_of_air_none() {
    let rock = test_maps::filled(64, Sample::new(255, Material::Stone));
    let air = test_maps::filled(64, Sample::AIR);
    let make = |b: &VoxelBuffer, face: usize| {
        outlines(b, false)[face].as_ref().map(Outline::cap)
    };
    for face in 0..6 {
        assert_eq!(make(&air, face), None);
        let got = make(&rock, face).unwrap();
        assert_eq!((got.triangle_count(), got.positions.len()), (2, 4), "face {face}");
        // And the one made without samples is the same body's.
        let whole: Vec<Packed> = (0..6).map(|f| if f == face { wall(64, f, Material::Stone) } else { make(&rock, f).unwrap() }).collect();
        assert!(open_edges(&whole).is_empty(), "face {face}");
    }
}

/// Real chunks at the borders between levels, as they are and with balls dug through those
/// borders: each is a closed body, so nothing is open between any two of them, whatever their
/// levels. And their caps meet: over the shared face, rock on one side only is what one of them
/// covers and the other doesn't.
#[test]
fn real_chunks_of_two_levels_are_closed_dug_or_not() {
    use atlas_world::{edits::EditStore, generator::WorldGen, lod::{ancestor, node_buffer, select, BoundsCache, NodeKey, Window, VIEW}, terrain::CHUNK};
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
                let mut at = fine.min() + IVec3::new(17 + 11 * ball, 41 - 9 * ball, 13 + 13 * ball) * step;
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
            let open = open_edges(&body(&buffer));
            assert!(open.is_empty(), "{k:?}, dug: {}: {} open edges, e.g. {:?}", i % 2 == 1, open.len(), &open[..open.len().min(4)]);
            Some(buffer)
        });
        if let [Some(f), Some(c)] = bodies {
            met += 1;
            let cap = |b: &VoxelBuffer, face: usize| {
                outlines(b, false)[face].as_ref().map(Outline::cap)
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
