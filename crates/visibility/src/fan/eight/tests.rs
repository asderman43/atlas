use super::{super::{line::What, For}, *};
use crate::fan::{Eyes, Known};
use atlas_mesh::Masks;
use atlas_voxel::{Material, Sample, VoxelBuffer};
use atlas_world::{lod::NodeKey, terrain::CHUNK};
use bevy_math::prelude::*;

/// Hills with caves under them, coarser further off; some chunks not known.
fn fan(seed: f32) -> Fan {
    let solid = |p: Vec3| {
        let hill = 40.0 + 25.0 * ((p.x * 0.031 + seed).sin() + (p.z * 0.043).cos());
        let cave = ((p.x * 0.11).sin() + (p.y * 0.17 + seed).sin() + (p.z * 0.13).sin()) > 0.9;
        p.y < hill && !cave
    };
    let near = (0..64).map(|i| NodeKey { level: 0, index: IVec3::new(i & 3, i >> 2 & 3, i >> 4) - 2 });
    let far = (0..64).map(|i| NodeKey { level: 1, index: IVec3::new(i & 3, i >> 2 & 3, i >> 4) - 2 }).filter(|k| k.index.cmplt(IVec3::NEG_ONE).any() || k.index.cmpgt(IVec3::ZERO).any());
    let keys: Vec<NodeKey> = near.chain(far).collect();
    let mut fan = Fan::default();
    fan.set_chunks(keys.iter().copied(), Vec3::ZERO);
    for (_, k) in keys.iter().enumerate().filter(|k| k.0 % 11 != 7) {
        let b = VoxelBuffer::from_fn(CHUNK, |x, y, z| if solid(k.sample_origin().as_vec3() + Vec3::new(x as f32, y as f32, z as f32) * k.step() as f32) { Sample::new(255, Material::Stone) } else { Sample::AIR });
        let m = Masks::of_buffer(&b);
        let mixed = (0..CHUNK - 1).any(|z| (0..CHUNK - 1).any(|y| m.cut(y, z) != 0));
        fan.learned(*k, Known::of(if mixed { Ok(&m) } else { Err(m.row(5, 5) != 0) }));
    }
    fan.look(Eyes { now: Vec3::new(3.0, 95.0, 5.0), velocity: Vec3::ZERO, facing: None }, 0.0, 0);
    fan
}

/// Eight at a time finds what one at a time does, line by line and in the same order.
#[test]
fn eight_lines_find_what_each_finds_alone() {
    if !able() {
        return;
    }
    let kinds = [For::Sight, For::Close, For::Near, For::Know, For::Way];
    let (mut met, mut unknown, mut free) = (0, 0, 0);
    for seed in 0..4 {
        let mut fan = fan(seed as f32);
        let rays: Vec<Ray> = (0..6000).map(|i| {
            let from = Vec3::new(3.0, 95.0, 5.0) + fan.scatter() * Vec3::new(180.0, 120.0, 180.0);
            let to = fan.scatter() * 300.0;
            // Some straight along an axis.
            let d = if i % 50 == 0 { [Vec3::X, Vec3::NEG_Y, Vec3::NEG_Z][i / 50 % 3] } else { (to - from).normalize() };
            Ray { from, d, limit: if i % 3 == 0 { from.distance(to) } else { f32::INFINITY }, what: kinds[i % 5], free: None }
        }).collect();
        let mut together = Vec::new();
        // SAFETY: `able`, and `look` brought all up to date.
        unsafe { fan.eight(&rays, &mut together) };
        together.sort_by_key(|e| e.ray);
        let mut together = together.into_iter().peekable();
        for (i, r) in rays.iter().enumerate() {
            let mut alone = Vec::new();
            fan.line(i as u32, r, &mut alone);
            let ours: Vec<Event> = std::iter::from_fn(|| together.next_if(|e| e.ray == i as u32)).collect();
            assert_eq!(ours, alone, "seed {seed}, line {i} from {} along {}, {}: eight at a time, then alone", r.from, r.d, r.limit);
            met += alone.iter().filter(|e| matches!(e.what, What::Met(_))).count();
            unknown += alone.iter().filter(|e| e.what == What::Unknown).count();
            free += alone.iter().filter(|e| e.what == What::Free).count();
        }
    }
    assert!(met > 5000 && unknown > 500 && free > 300, "too little to tell: {met} met, {unknown} not known, {free} free");
}

/// The chunks gone through are the same ones too, for lines from the eye and for no others.
#[test]
fn eight_lines_go_through_what_each_goes_through_alone() {
    if !able() {
        return;
    }
    let eye = Vec3::new(3.0, 95.0, 5.0);
    let mut noted = 0;
    for seed in 0..4 {
        let mut fan = fan(seed as f32);
        let rays: Vec<Ray> = (0..6000).map(|i| {
            let from = eye + fan.scatter() * 100.0;
            let to = fan.scatter() * 300.0;
            let d = (to - from).normalize();
            match i % 6 {
                0 => Ray::on(from, d, For::Sight),
                1 => Ray::to(from, to, 0, For::Sight),
                2 => Ray::to(from, to, 0, For::Near),
                n => Ray::on(from, d, [For::Close, For::Near, For::Know][n - 3]),
            }
        }).collect();
        let through = |events: &[Event]| {
            let mut out: Vec<Event> = events.iter().filter(|e| matches!(e.what, What::Through(..))).copied().collect();
            out.sort_by_key(|e| e.ray);
            out
        };
        let (mut together, mut alone) = (Vec::new(), Vec::new());
        // SAFETY: `able`, and `look` brought all up to date.
        unsafe { fan.eight(&rays, &mut together) };
        rays.iter().enumerate().for_each(|(i, r)| fan.line(i as u32, r, &mut alone));
        let (ours, theirs) = (through(&together), through(&alone));
        let apart = ours.iter().zip(&theirs).find(|(a, b)| a != b);
        assert!(ours == theirs, "seed {seed}: {} gone through eight at a time, {} alone; first apart {apart:?}", ours.len(), theirs.len());
        assert!(ours.iter().all(|e| e.ray % 6 < 2), "seed {seed}: a line from round the eye counted");
        noted += ours.len();
    }
    assert!(noted > 1000, "too little to tell: {noted}");
}
