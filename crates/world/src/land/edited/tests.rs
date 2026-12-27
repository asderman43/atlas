use bevy_math::prelude::*;

use atlas_mesh::{sun::Sun, Masks};
use atlas_voxel::{Material, Sample, VoxelBuffer};

use super::*;
use crate::{edits::EditStore, land::{sweep, Footprint, LandShadow}, regions::{encode_edited, Blob, ChunkStore}};

fn rock() -> Sample {
    Sample::new(250, Material::Stone)
}

/// Sets every sample of `lo..hi`.
fn fill(store: &mut EditStore, lo: IVec3, hi: IVec3, s: Sample) {
    for z in lo.z..hi.z {
        for y in lo.y..hi.y {
            for x in lo.x..hi.x {
                store.set(IVec3::new(x, y, z), s);
            }
        }
    }
}

fn bits(store: &EditStore) -> EditBits {
    EditBits::of(&store.overlay(IVec3::splat(-1000), IVec3::splat(1000)))
}

/// A point's land shade behind a ridge one column thick, `k` steps sunward, before and after a
/// hole is dug through it. Both ridges stand on a column the far steps sample (`k` 64 to 128
/// takes every 4th `u`), as a narrow ridge between two samples is not seen at all.
fn behind_a_dug_ridge(k: i32) -> (f32, f32) {
    let f = Footprint { level: 0, min: IVec2::ZERO, n: UVec2::splat(4) };
    // A column on a far diagonal (`u + v` a multiple of 4) whose `u` is `k` past one.
    let c = IVec2::new(k.rem_euclid(4), (-k).rem_euclid(4));
    let at = f.world(c);
    let wall = at.x - k;
    let ground = move |p: Vec2| if p.x as i32 == wall { 200.0 } else { 0.0 };
    let shadow = |dug: Option<&crate::land::DugTops>| sweep::shadow(&|at, out| out.extend(at.iter().map(|&p| ground(p))), f, dug, None);
    let mut store = EditStore::default();
    fill(&mut store, IVec3::new(wall, 40, at.y - 20), IVec3::new(wall + 1, 200, at.y + 200), Sample::AIR);
    let edits = bits(&store);
    let point = Vec3::new(at.x as f32, 60.0, at.y as f32);
    assert_eq!(dug_top(&edits, IVec2::new(wall, at.y + k), 200.0), Some(39.5));
    let dug = |column: IVec2, height: f32| dug_top(&edits, column, height);
    (shadow(None).sun(point), shadow(Some(&dug)).sun(point))
}

#[test]
fn a_hole_dug_119_steps_sunward_changes_a_points_shade_and_at_121_not() {
    assert_eq!(behind_a_dug_ridge(119), (0.0, 1.0), "dug 119 steps sunward");
    assert_eq!(behind_a_dug_ridge(121), (0.0, 0.0), "dug 121 steps sunward");
}

#[test]
fn a_dug_column_has_a_new_top_and_a_tunnel_or_a_build_leaves_it() {
    let mut store = EditStore::default();
    let column = IVec2::new(3, -5);
    let at = |y| IVec3::new(column.x, y, column.y);
    // A tunnel under the surface, and a platform above it.
    fill(&mut store, at(10), at(20) + IVec3::new(1, 0, 1), Sample::AIR);
    fill(&mut store, at(60), at(64) + IVec3::new(1, 0, 1), rock());
    assert_eq!(dug_top(&bits(&store), column, 30.4), None);
    // Dug from the top down to the tunnel.
    fill(&mut store, at(20), at(31) + IVec3::new(1, 0, 1), Sample::AIR);
    assert_eq!(dug_top(&bits(&store), column, 30.4), Some(9.5));
}

#[test]
fn edited_rock_shades_up_to_the_reach_and_no_farther() {
    for step in [1, 2, 8] {
        let reach = 120 / step;
        for (k, seen) in [(1, true), (reach, true), (reach + 1, false)] {
            // A sample on the buffer's sunward faces, rock `k` steps outside.
            let at = IVec3::new(0, 40, 40);
            let mut store = EditStore::default();
            store.set((at + IVec3::new(-k, k, k)) * step, rock());
            let rows = shaded(&bits(&store), IVec3::ZERO, step, 64);
            let got = rows.is_some_and(|r| r[(at.y + 64 * at.z) as usize] & 1 == 1);
            assert_eq!(got, seen, "step {step}, {k} steps out");
        }
    }
}

/// The ground of the tower tests, and the tower: 100 high, beside four chunks' corner.
const FLOOR: i32 = 10;
const TOWER: (IVec3, IVec3) = (IVec3::new(48, FLOOR, 68), IVec3::new(58, 110, 78));

fn solid_at(p: IVec3) -> bool {
    p.y < FLOOR || (p.cmpge(TOWER.0).all() && p.cmplt(TOWER.1).all())
}

#[test]
fn a_tower_shades_the_next_chunks_as_a_march_over_the_edited_world_does() {
    let mut store = EditStore::default();
    fill(&mut store, TOWER.0, TOWER.1, rock());
    for (level, indices) in [(0u8, [IVec3::ZERO, IVec3::X, IVec3::Z, IVec3::new(1, 0, 0) + IVec3::Z]), (1, [IVec3::ZERO, IVec3::X, IVec3::Z, IVec3::NEG_X])] {
        let mut shades_from_outside = 0;
        for index in indices {
            let key = NodeKey { level, index };
            let (origin, step) = (key.sample_origin(), key.step());
            let buffer = VoxelBuffer::from_fn(64, |x, y, z| {
                let p = origin + IVec3::new(x as i32, y as i32, z as i32) * step;
                if solid_at(p) { rock() } else { Sample::AIR }
            });
            let masks = Masks::of_buffer(&buffer);
            let (lo, hi) = light_box(key);
            let beyond = shaded(&EditBits::of(&store.overlay(lo, hi)), origin, step, 64);
            let open_land = |_| 1.0;
            let alone = Sun::of(&masks, &open_land);
            let mut sun = Sun::of(&masks, &open_land);
            if let Some(beyond) = &beyond {
                sun = sun.shaded(beyond);
            }
            for z in 0..63 {
                for y in (0..63).step_by(3) {
                    for x in 0..63 {
                        let p = IVec3::new(x, y, z);
                        let world = origin + p * step;
                        if solid_at(world) {
                            continue;
                        }
                        let marched = (1..300).any(|k| solid_at(world + IVec3::new(-k, k, k) * step));
                        let s = sun.at(&masks, p.as_vec3());
                        assert_eq!(s < 0.5, marched, "level {level} chunk {index}, sample {world}: s = {s}");
                        shades_from_outside += (marched && alone.at(&masks, p.as_vec3()) > 0.5) as u32;
                    }
                }
            }
        }
        assert!(shades_from_outside > 100, "level {level}: only {shades_from_outside} shadows from outside a chunk");
    }
}

#[test]
fn a_platform_raises_no_column_and_leaves_the_air_under_it_lit() {
    let mut store = EditStore::default();
    // Above the tallest ground near by.
    let gen = crate::generator::WorldGen::default();
    let key = NodeKey { level: 0, index: IVec3::ZERO };
    let f = Footprint::node(key);
    fill(&mut store, IVec3::new(-40, 400, 0), IVec3::new(40, 402, 80), rock());
    let edits = bits(&store);
    let built = LandShadow::new(&gen, f, Some(&|column, height| dug_top(&edits, column, height)));
    assert_eq!(built.casters(), LandShadow::new(&gen, f, None).casters());
    // Under a platform from x 0 to 80 at y 40: lit where the ray comes out beside it.
    let mut store = EditStore::default();
    fill(&mut store, IVec3::new(0, 40, 0), IVec3::new(80, 42, 80), rock());
    let rows = shaded(&bits(&store), IVec3::ZERO, 1, 64).expect("a shadow");
    let dark = |x: usize, y: usize, z: usize| rows[y + 64 * z] >> x & 1 == 1;
    assert!(!dark(10, 10, 20), "the ray passes beside the platform, on the sun's side");
    assert!(dark(50, 10, 20), "the ray meets the platform");
    assert!(!dark(50, 50, 20), "above it");
}

#[test]
fn the_order_of_edits_and_a_save_and_load_change_nothing() {
    let boxes = [(TOWER.0, TOWER.1, rock()), (IVec3::new(50, 30, 70), IVec3::new(70, 40, 72), Sample::AIR), (IVec3::new(-20, 0, 60), IVec3::new(-10, 9, 66), Sample::AIR)];
    let make = |order: [usize; 3]| {
        let mut store = EditStore::default();
        for i in order {
            let (lo, hi, s) = boxes[i];
            fill(&mut store, lo, hi, s);
        }
        store
    };
    // Boxes that overlap would differ by order, as the world would: here the later sample of
    // each place is the same.
    let mut first = make([0, 1, 2]);
    let mut other = make([2, 1, 0]);
    for store in [&mut first, &mut other] {
        fill(store, boxes[1].0, boxes[1].1, Sample::AIR);
    }
    let want = bits(&first);
    assert_eq!(bits(&other), want);

    // Saved: whole chunks, the edits marked.
    let chunks = first.chunks().into_iter().map(|c| {
        let mask = first.edited_in(c);
        let base = c * 60 + 2;
        let samples: Vec<Sample> = (0..mask.len() as i32).map(|i| first.get(base + IVec3::new(i % 60, i / 60 % 60, i / 3600)).unwrap_or_else(rock)).collect();
        (c, Blob { bytes: encode_edited(&samples, Some(&mask)), edited: true })
    });
    let loaded = EditStore::with_saved(ChunkStore::new(chunks));
    let got = bits(&loaded);
    assert!(got == want, "loaded edits differ");
    assert_eq!(shaded(&got, IVec3::new(60, 0, 0), 1, 64), shaded(&want, IVec3::new(60, 0, 0), 1, 64));
}
