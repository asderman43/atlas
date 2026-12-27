use bevy_math::Vec3;

use atlas_voxel::{density_from_distance, Material, Sample, VoxelBuffer, APRON};

use super::share;
use crate::{chunk, sky::Sky, sun::Sun, Masks, Packed};

const N: usize = 64;
const STRENGTH: f32 = 1.5;

/// A buffer of rock where `inside(p)`, the distance into it, is positive.
fn shape(inside: impl Fn(Vec3) -> f32) -> VoxelBuffer {
    VoxelBuffer::from_fn(N, |x, y, z| Sample::new(density_from_distance(inside(Vec3::new(x as f32, y as f32, z as f32))), Material::Grass))
}

fn mesh(buffer: &VoxelBuffer, open_top: bool) -> Packed {
    let masks = Masks::of_buffer(buffer);
    let sky = Sky::of(&masks, open_top).occluding(STRENGTH);
    let land = |_| 1.0;
    chunk::mesh(buffer, &masks, &sky, &Sun::of(&masks, &land)).expect("a surface")
}

#[test]
fn flat_ground_keeps_all_its_light() {
    for (name, normal) in [("level", Vec3::Y), ("a slope", Vec3::new(0.3, 1.0, 0.0)), ("tilted both ways", Vec3::new(-0.7, 1.0, 0.4)), ("half as steep as a wall", Vec3::new(1.0, 1.0, 0.0))] {
        let n = normal.normalize();
        let mesh = mesh(&shape(|p| (Vec3::splat(31.7) - p).dot(n)), true);
        for (v, p) in mesh.positions.iter().enumerate() {
            // At the buffer's ends the normals are one-sided, and no vertex is there.
            assert_eq!(mesh.normals[v][3].unsigned_abs(), 127, "{name}: at {p:?}");
        }
    }
}

/// The foot of a wall is darker than the open floor, a ledge's edge isn't, and nothing is black.
#[test]
fn creases_are_darker_but_never_black() {
    let mesh = mesh(&shape(|p| (20.3 - p.y).max((30.3 - p.x).min(40.3 - p.y))), true);
    let light = |want: &dyn Fn(Vec3) -> bool| mesh.positions.iter().zip(&mesh.normals).filter(|(p, _)| want(Vec3::from(**p))).map(|(_, n)| n[3].unsigned_abs()).collect::<Vec<_>>();
    let open = light(&|p| p.y < 21.0 && p.x > 33.0);
    let foot = light(&|p| p.y < 22.0 && (29.0..31.5).contains(&p.x));
    let ledge = light(&|p| p.y > 39.0 && p.x > 29.0);
    assert!(!open.is_empty() && !foot.is_empty() && !ledge.is_empty());
    assert!(open.iter().all(|&l| l == 127), "open floor: {open:?}");
    assert!(ledge.iter().all(|&l| l == 127), "the ledge's edge: {ledge:?}");
    assert!(foot.iter().all(|&l| (40..115).contains(&l)), "the foot of the wall: {foot:?}");
}

#[test]
fn where_there_is_no_sky_there_is_still_none() {
    let mesh = mesh(&shape(|p| (20.3 - p.y).max(30.3 - p.x)), false);
    assert!(mesh.normals.iter().all(|n| n[3].unsigned_abs() == 1));
}

/// Two chunks side by side, of one level: a vertex on the face they share has the same normal and
/// light in both, on all three axes, however rough the samples.
#[test]
fn vertices_on_a_shared_face_get_equal_bytes() {
    const STRIDE: usize = N - 2 * APRON;
    // Any density, a function of the world's sample alone.
    let world = |p: [usize; 3]| {
        let h = p.iter().fold(0x9e37_79b9_7f4a_7c15u64, |h, &v| (h ^ v as u64).wrapping_mul(0x0100_0000_01b3).rotate_left(29));
        Sample::new((h >> 24) as u8, Material::Grass)
    };
    let at = |origin: [usize; 3]| VoxelBuffer::from_fn(N, |x, y, z| world([x + origin[0], y + origin[1], z + origin[2]]));
    for axis in 0..3 {
        let mut far = [0; 3];
        far[axis] = STRIDE;
        let [near, far] = [at([0; 3]), at(far)];
        // All in full light: sky light does not yet cross borders.
        let lit = |b: &VoxelBuffer| {
            let masks = Masks::of_buffer(b);
            let sky = Sky::of(&masks, false).occluding(STRENGTH);
            let land = |_| 1.0;
            let mut mesh = chunk::mesh(b, &masks, &sky, &Sun::of(&masks, &land)).expect("a surface");
            for (n, p) in mesh.normals.iter_mut().zip(&mesh.positions) {
                n[3] = 127;
                super::occlude(&masks, STRENGTH, Vec3::from(*p), n);
            }
            mesh
        };
        let (a, b) = (lit(&near), lit(&far));
        // By place on the face; a vertex may be there twice, flat and smooth.
        let on = |m: &Packed, plane: usize| {
            let mut out: Vec<([u32; 3], [u8; 4])> = (0..m.positions.len())
                .filter(|&v| m.positions[v][axis] == plane as f32)
                .map(|v| {
                    let mut p = m.positions[v];
                    p[axis] = 0.0;
                    let [x, y, z, l] = m.normals[v];
                    (p.map(f32::to_bits), [x, y, z, l.abs()].map(|b| b as u8))
                })
                .collect();
            out.sort();
            out.dedup();
            out
        };
        let (mine, theirs) = (on(&a, N - APRON), on(&b, APRON));
        assert!(mine.len() > 1000, "axis {axis}: {} vertices on the face", mine.len());
        assert_eq!(mine, theirs, "axis {axis}");
        let dimmed = mine.iter().filter(|v| v.1[3] < 127).count();
        assert!(dimmed > 100, "axis {axis}: only {dimmed} occluded");
    }
}

#[test]
fn a_share_is_between_none_and_all() {
    let noise = crate::test_maps::pseudo_random(N, 3);
    let masks = Masks::of_buffer(&noise);
    for i in 0..20_000u32 {
        let c = |a: u32| 2.0 + (i * a % 601) as f32 * 0.1;
        let p = Vec3::new(c(37), c(91), c(53));
        let n = [(i % 255) as i32 - 127, (i * 7 % 255) as i32 - 127, (i * 13 % 255) as i32 - 127].map(|v| v as i8);
        let s = share(&masks, p, n);
        assert!((0.0..=1.0).contains(&s), "share {s} at {p} along {n:?}");
    }
}
