//! The sweep against a march, sample by sample, toward the sun.

use bevy_math::Vec3;

use atlas_voxel::{Material, Sample, VoxelBuffer};

use super::{near, steps, Sun};
use crate::{chunk, sky::Sky, test_maps, Masks};

const N: usize = 64;

/// Whether the ray from a sample toward the sun meets rock before it leaves the buffer.
fn marched(buffer: &VoxelBuffer, x: usize, y: usize, z: usize) -> bool {
    (1..N).take_while(|&k| k <= x && y + k < N && z + k < N).any(|k| buffer.get(x - k, y + k, z + k).is_solid())
}

/// `s` without land at a point, by marching from each open corner of its cell.
fn marched_s(buffer: &VoxelBuffer, p: Vec3) -> f32 {
    let c = p.floor();
    let f = p - c;
    let (mut sum, mut weight) = (0.0, 0.0);
    for k in 0..8 {
        let (dx, dy, dz) = (k & 1, k >> 1 & 1, k >> 2);
        let (x, y, z) = (c.x as usize + dx, c.y as usize + dy, c.z as usize + dz);
        if buffer.get(x, y, z).is_solid() {
            continue;
        }
        let along = |d: usize, f: f32| if d == 1 { f } else { 1.0 - f };
        let w = (along(dx, f.x) * along(dy, f.y) * along(dz, f.z)).max(1e-4);
        sum += if marched(buffer, x, y, z) { 0.0 } else { w };
        weight += w;
    }
    sum / weight
}

fn shape(solid: impl Fn(usize, usize, usize) -> bool) -> VoxelBuffer {
    VoxelBuffer::from_fn(N, |x, y, z| if solid(x, y, z) { Sample::new(255, Material::Stone) } else { Sample::AIR })
}

/// A floor with a wall across x.
fn wall() -> VoxelBuffer {
    shape(|x, y, _| y < 10 || (30..33).contains(&x) && y < 30)
}

/// A floor with a slab hanging over it.
fn overhang() -> VoxelBuffer {
    shape(|x, y, z| y < 10 || (20..36).contains(&x) && (24..27).contains(&y) && (20..36).contains(&z))
}

#[test]
fn a_wall_and_an_overhang_shade_as_a_march_does() {
    for (name, buffer) in [("wall", wall()), ("overhang", overhang()), ("noise", test_maps::pseudo_random(N, 9)), ("hills", test_maps::hills(N, Material::Grass))] {
        let masks = Masks::of_buffer(&buffer);
        let open_land = |_| 1.0;
        let sun = Sun::of(&masks, &open_land);
        for z in 0..N {
            for y in 0..N {
                for x in 0..N {
                    assert_eq!(sun.dark[y + N * z] >> x & 1 == 1, marched(&buffer, x, y, z), "{name}: sample {x} {y} {z}");
                }
            }
        }
        let Some(mesh) = chunk::mesh(&buffer, &masks, &Sky::of(&masks, true), &sun) else { continue };
        for (v, p) in mesh.positions.iter().enumerate() {
            assert_eq!(mesh.sun(v), steps(marched_s(&buffer, Vec3::from(*p))), "{name}: vertex at {p:?}");
        }
    }
}

/// The sun is toward `-x, +y, +z`: shadows fall the other way.
#[test]
fn shadows_fall_away_from_the_sun() {
    let open_land = |_| 1.0;
    let at = |buffer: &VoxelBuffer, p: [f32; 3]| {
        let masks = Masks::of_buffer(buffer);
        Sun::of(&masks, &open_land).at(&masks, Vec3::from(p))
    };
    // On the floor, just under 10.
    let (wall, overhang) = (wall(), overhang());
    assert_eq!(at(&wall, [40.0, 9.5, 8.0]), 0.0, "behind the wall");
    assert_eq!(at(&wall, [20.0, 9.5, 8.0]), 1.0, "before the wall");
    assert_eq!(at(&wall, [56.0, 9.5, 8.0]), 1.0, "past the wall's shadow");
    // The slab is some 15 up: its shadow lies 15 toward +x and -z.
    assert_eq!(at(&overhang, [42.0, 9.5, 13.0]), 0.0, "in the overhang's shadow");
    assert_eq!(at(&overhang, [28.0, 9.5, 28.0]), 1.0, "under it, lit from the side");
    assert_eq!(at(&overhang, [14.0, 9.5, 42.0]), 1.0, "toward the sun of it");
}

#[test]
fn s_is_the_land_times_the_chunks_own_rock() {
    let buffer = wall();
    let masks = Masks::of_buffer(&buffer);
    let half = |_| 0.5;
    let sun = Sun::of(&masks, &half);
    assert_eq!(sun.at(&masks, Vec3::new(20.0, 9.5, 8.0)), 0.5);
    assert_eq!(sun.at(&masks, Vec3::new(40.0, 9.5, 8.0)), 0.0);
}

/// One point alone, by a march, is as the sweep has it.
#[test]
fn a_point_alone_has_what_the_sweep_gives() {
    let mut random = 7u32;
    let mut next = || {
        random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        random >> 8
    };
    let buffer = VoxelBuffer::from_fn(64, |_, _, _| if next() % 60 == 0 { Sample::new(250, Material::Stone) } else { Sample::AIR });
    let masks = Masks::of_buffer(&buffer);
    let sun = Sun::of(&masks, &|_| 1.0);
    let mut between = 0;
    for _ in 0..4000 {
        let p = Vec3::new(next() as f32, next() as f32, next() as f32) % 6200.0 / 100.0;
        let (one, all) = (near(&masks, p), sun.at(&masks, p));
        assert!((one - all).abs() < 1e-6, "at {p}: {one} alone, {all} swept");
        between += (one > 0.0 && one < 1.0) as usize;
    }
    assert!(between > 200, "{between} half in the shade: proves little");
    assert_eq!(near(&masks, Vec3::new(30.0, 63.5, 30.0)), 1.0, "over the buffer");
}
