//! The fast way against the plain one, corner by corner.

use bevy_math::Vec3;

use atlas_voxel::{Material, Sample, VoxelBuffer};

use crate::{flying_edges::mesh_chunk, sky::Sky, sun::Sun, test_maps, Masks, Packed};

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
    // All steps of the sun, changing fast.
    let land = |p: Vec3| ((p.x + 3.0 * p.z) * 0.07).fract();
    let sun = Sun::of(&masks, &land);
    for (open_top, occlusion) in [(false, 0.0), (true, 0.0), (true, 1.5)] {
        let sky = Sky::of(&masks, open_top).occluding(occlusion);
        let mut want = Packed::of_surface(&mesh_chunk(buffer), |p| sky.at(&masks, p), |p| sun.at(&masks, p));
        if let Some(want) = &mut want {
            want.light(&masks, &sky);
        }
        for eight in [false, true] {
            if eight && !super::able() {
                continue;
            }
            assert_same(&format!("{name}, open top {open_top}, occlusion {occlusion}, eight at a time {eight}"), &super::mesh_by(buffer, &masks, &sky, &sun, eight, &mut || {}), &want);
        }
    }
}

/// `shape` made of patches of all materials.
fn patched(shape: &VoxelBuffer, side: usize) -> VoxelBuffer {
    VoxelBuffer::from_fn(64, |x, y, z| {
        let i = (x / side * 7 + y / side * 3 + z / side * 5) % 9;
        Sample::new(shape.get(x, y, z).density(), Material::from_id(i as u8))
    })
}

#[test]
fn a_chunk_is_the_plain_mesh_packed() {
    let hills = test_maps::hills(64, Material::Grass);
    let ball = test_maps::sphere(64, 27.3, Material::Stone);
    check("air", &test_maps::filled(64, Sample::AIR));
    check("rock", &test_maps::filled(64, Sample::new(255, Material::Stone)));
    check("flat grass", &test_maps::floor(64, 30.4, Material::Grass));
    check("flat stone", &test_maps::floor(64, 30.4, Material::Stone));
    check("hills", &hills);
    check("stone ball", &ball);
    check("stone hills", &test_maps::hills(64, Material::Stone));
    check("box", &test_maps::box_sdf(64, 20.3, Material::Sand));
    check("tilted box", &test_maps::tilted_box(64, 17.0, Material::DeepStone));
    for side in [1, 3, 11] {
        check(&format!("hills in patches of {side}"), &patched(&hills, side));
        check(&format!("ball in patches of {side}"), &patched(&ball, side));
        check(&format!("floor in patches of {side}"), &patched(&test_maps::floor(64, 30.4, Material::Grass), side));
    }
}

#[test]
fn noise_is_the_plain_mesh_packed() {
    // Every case in every place, steps from 0 to 255, no gradient at all here and there.
    let noise = test_maps::pseudo_random(64, 5);
    check("noise", &noise);
    // Few enough vertices for 16 bits, and with a border between fast and plain in it.
    for cut in [12, 20, 24, 28, 40] {
        check(&format!("noise up to {cut}"), &VoxelBuffer::from_fn(64, |x, y, z| if y < cut { noise.get(x, y, z) } else { Sample::AIR }));
    }
    check("steps", &VoxelBuffer::from_fn(64, |x, y, z| if (x / 5 + z / 7 + y / 6) % 2 == 0 { Sample::new(255, Material::from_id((x % 12) as u8)) } else { Sample::AIR }));
}

/// A cave with a mouth: light in every level.
#[test]
fn light_is_spread_as_the_world_does() {
    let cave = VoxelBuffer::from_fn(64, |x, y, z| {
        let p = Vec3::new(x as f32, y as f32, z as f32);
        let ground = 40.0 - p.y + 3.0 * (p.x * 0.2).sin();
        let shaft = Vec3::new(p.x - 20.0, 0.0, p.z - 20.0).length() - 4.0;
        let hall = ((p - Vec3::new(32.0, 14.0, 30.0)) * Vec3::new(0.5, 1.5, 0.6)).length() - 13.0;
        Sample::new(atlas_voxel::density_from_distance(ground.min(shaft.max(p.y - 60.0)).min(hall)), if x > 30 { Material::Grass } else { Material::Stone })
    });
    check("cave", &cave);
    let masks = Masks::of_buffer(&cave);
    for (open_top, loss) in [(false, 1), (true, 1), (true, 2)] {
        let (sky, light) = (Sky::losing(&masks, open_top, loss), atlas_world::light::sky_light(&cave, open_top, loss));
        let on = |i: usize| [i % 64, i / 64 % 64, i / 4096].iter().any(|v| [0, 3, 63].contains(v));
        let dim: Vec<(usize, u8)> = (0..64 * 64 * 64).filter(|&i| on(i) && !cave.samples()[i].is_solid() && light[i] < 15 - loss).map(|i| (i, light[i])).collect();
        assert_eq!(sky.dim_on(&masks, &[0, 3, 63]), dim, "open top {open_top}, {loss} levels a sample");
        let mut seen = std::collections::HashSet::new();
        for i in 0..40_000u32 {
            // All over the chunk, on samples and between them.
            let p = Vec3::new((i * 37 % 641) as f32, (i * 91 % 643) as f32, (i * 53 % 647) as f32) * 0.1;
            let (got, want) = (sky.at(&masks, p), atlas_world::light::light_at(&light, &cave, p));
            assert_eq!(got, want, "at {p}, open top {open_top}, {loss} levels a sample");
            seen.insert((want * 15.0).round() as u32);
        }
        assert!(!open_top || seen.len() * loss as usize >= 16, "light of {} levels only", seen.len());
    }
}
