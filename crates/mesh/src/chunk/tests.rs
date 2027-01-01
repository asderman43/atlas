//! The fast way against the plain one, corner by corner.

use bevy_math::Vec3;

use atlas_voxel::{Material, Sample, VoxelBuffer, CHUNK};

use crate::{flying_edges::mesh_chunk, sky::Sky, test_maps, Masks, Packed};

/// Every corner of every triangle, in order, with all that is known of it; and how many
/// vertices there are, each used.
fn assert_same(name: &str, got: &Option<Packed>, want: &Option<Packed>) {
    let (Some(got), Some(want)) = (got, want) else {
        assert_eq!(got.is_some(), want.is_some(), "{name}: whether there is a mesh");
        return;
    };
    assert_eq!(got.indexes.len(), want.indexes.len(), "{name}: indexes");
    for (i, (g, w)) in got.indexes.iter().zip(want.indexes.iter()).enumerate() {
        assert_eq!(got.vertex(g), want.vertex(w), "{name}: corner {} of triangle {}, at {:?}", i % 3, i / 3, want.positions[w]);
    }
    assert_eq!(got.positions.len(), want.positions.len(), "{name}: vertices");
    let mut used = vec![false; got.positions.len()];
    got.indexes.iter().for_each(|i| used[i] = true);
    assert!(used.iter().all(|u| *u), "{name}: a vertex no triangle has");
    assert_eq!(got.bounds, want.bounds, "{name}: bounds");
}

fn check(name: &str, buffer: &VoxelBuffer) {
    let masks = Masks::of_buffer(buffer);
    for open_top in [false, true] {
        let sky = Sky::of(&masks, open_top);
        let want = Packed::of_surface(&mesh_chunk(buffer), |p| sky.at(&masks, p));
        for eight in [false, true] {
            if eight && !super::able() {
                continue;
            }
            assert_same(&format!("{name}, open top {open_top}, eight at a time {eight}"), &super::mesh_by(buffer, &masks, &sky, eight, &mut || {}), &want);
        }
    }
}

/// A length given for 64 samples a side, for a buffer of `size`.
fn scaled(v: f32, size: usize) -> f32 {
    v * size as f32 / 64.0
}

/// `shape` made of patches of all materials.
fn patched(shape: &VoxelBuffer, side: usize) -> VoxelBuffer {
    VoxelBuffer::from_fn(CHUNK, |x, y, z| {
        let i = (x / side * 7 + y / side * 3 + z / side * 5) % 9;
        Sample::new(shape.get(x, y, z).density(), Material::from_id(i as u8))
    })
}

#[test]
fn a_chunk_is_the_plain_mesh_packed() {
    let s = |v| scaled(v, CHUNK);
    let hills = test_maps::hills(CHUNK, Material::Grass);
    let ball = test_maps::sphere(CHUNK, s(27.3), Material::Stone);
    check("air", &test_maps::filled(CHUNK, Sample::AIR));
    check("rock", &test_maps::filled(CHUNK, Sample::new(255, Material::Stone)));
    check("flat grass", &test_maps::floor(CHUNK, s(30.4), Material::Grass));
    check("flat stone", &test_maps::floor(CHUNK, s(30.4), Material::Stone));
    check("hills", &hills);
    check("stone ball", &ball);
    check("stone hills", &test_maps::hills(CHUNK, Material::Stone));
    check("box", &test_maps::box_sdf(CHUNK, s(20.3), Material::Sand));
    check("tilted box", &test_maps::tilted_box(CHUNK, s(17.0), Material::DeepStone));
    for side in [1, 3, 11] {
        check(&format!("hills in patches of {side}"), &patched(&hills, side));
        check(&format!("ball in patches of {side}"), &patched(&ball, side));
        check(&format!("floor in patches of {side}"), &patched(&test_maps::floor(CHUNK, s(30.4), Material::Grass), side));
    }
}

#[test]
fn noise_is_the_plain_mesh_packed() {
    // Every case in every place, steps from 0 to 255, no gradient at all here and there.
    let noise = test_maps::pseudo_random(CHUNK, 5);
    check("noise", &noise);
    // Few enough vertices for 16 bits, and with a border between fast and plain in it.
    for cut in [12, 20, 24, 28, 40] {
        check(&format!("noise up to {cut}"), &VoxelBuffer::from_fn(CHUNK, |x, y, z| if y < cut * CHUNK / 64 { noise.get(x, y, z) } else { Sample::AIR }));
    }
    check("steps", &VoxelBuffer::from_fn(CHUNK, |x, y, z| if (x / 5 + z / 7 + y / 6) % 2 == 0 { Sample::new(255, Material::from_id((x % 12) as u8)) } else { Sample::AIR }));
}

/// A cave with a mouth, light in every level; as many samples a side as asked.
fn cave(size: usize) -> VoxelBuffer {
    VoxelBuffer::from_fn(size, |x, y, z| {
        let p = Vec3::new(x as f32, y as f32, z as f32) / scaled(1.0, size);
        let ground = 40.0 - p.y + 3.0 * (p.x * 0.2).sin();
        let shaft = Vec3::new(p.x - 20.0, 0.0, p.z - 20.0).length() - 4.0;
        let hall = ((p - Vec3::new(32.0, 14.0, 30.0)) * Vec3::new(0.5, 1.5, 0.6)).length() - 13.0;
        Sample::new(atlas_voxel::density_from_distance(ground.min(shaft.max(p.y - 60.0)).min(hall)), if p.x > 30.0 { Material::Grass } else { Material::Stone })
    })
}

#[test]
fn a_cave_is_the_plain_mesh_packed() {
    check("cave", &cave(CHUNK));
}

#[test]
fn light_is_spread_as_the_world_does() {
    for size in [CHUNK, 34] {
        let cave = cave(size);
        let masks = Masks::of_buffer(&cave);
        for open_top in [false, true] {
            let (sky, light) = (Sky::of(&masks, open_top), atlas_world::light::sky_light(&cave, open_top));
            let mut seen = std::collections::HashSet::new();
            for i in 0..40_000u32 {
                // All over the chunk, on samples and between them.
                let p = Vec3::new((i * 37 % 641) as f32, (i * 91 % 643) as f32, (i * 53 % 647) as f32) * scaled(0.1, size);
                let (got, want) = (sky.at(&masks, p), atlas_world::light::light_at(&light, &cave, p));
                assert_eq!(got, want, "{size} a side, at {p}, open top {open_top}");
                seen.insert((want * 15.0).round() as u32);
            }
            // A small cave has no way long enough for the faintest levels.
            assert!(!open_top || seen.len() >= if size < 64 { 8 } else { 16 }, "{size} a side: light of {} levels only", seen.len());
        }
    }
}
