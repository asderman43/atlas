use bevy_math::prelude::*;

use super::{sweep, *};
use crate::{generator::WorldGen, lod::WORLD_TOP};

/// The slow, simple `C`: every step of a 1-unit march toward the sun.
fn march(height: impl Fn(&[Vec2]) -> Vec<f32>, at: IVec2, steps: i32) -> f32 {
    let places: Vec<Vec2> = (1..=steps).map(|k| (at + IVec2::new(-k, k)).as_vec2()).collect();
    (1..).zip(height(&places)).map(|(k, h)| h - k as f32).fold(f32::MIN, f32::max)
}

fn generated(gen: &WorldGen) -> impl Fn(&[Vec2]) -> Vec<f32> + '_ {
    |at| gen.shapes_at(at).iter().map(|s| s.height).collect()
}

/// A shadow over made-up ground.
fn over(ground: impl Fn(Vec2) -> f32, f: Footprint, dug: Option<&DugTops>) -> LandShadow {
    sweep::shadow(&|at, out| out.extend(at.iter().map(|&p| ground(p))), f, dug, None)
}

fn columns(f: Footprint) -> impl Iterator<Item = IVec2> {
    (0..f.n.y as i32).flat_map(move |z| (0..f.n.x as i32).map(move |x| f.min + IVec2::new(x, z)))
}

/// Footprints at mountains, lowland hills and the start.
const PLACES: [IVec2; 3] = [IVec2::new(70, -40), IVec2::new(0, 0), IVec2::new(-25, 55)];

fn footprint(level: u8, at: IVec2) -> Footprint {
    Footprint { level, min: at * STRIDE as i32, n: UVec2::splat(STRIDE as u32 + 1) }
}

#[test]
fn ground_up_to_32_steps_sunward_casts_as_a_march_does() {
    // A wall across the sun's way, within every column's near steps.
    let wall = |p: Vec2| if (-16.0..-12.0).contains(&(p.x - p.y)) { 40.0 } else { 0.0 };
    let f = Footprint { level: 0, min: IVec2::new(-4, -4), n: UVec2::splat(9) };
    let shadow = over(wall, f, None);
    for c in columns(f) {
        let at = f.world(c);
        let slow = march(|places| places.iter().map(|&p| wall(p)).collect(), at, WORLD_TOP);
        assert_eq!(shadow.caster(c), slow, "column {c} at {at}");
    }
}

#[test]
fn a_far_ridge_casts_as_a_march_does() {
    // A broad ridge hundreds of units sunward, with slopes of one in two: the far columns
    // step over its crest by at most their spacing.
    let ridge = |p: Vec2| (300.0 - ((p.x - p.y) * 0.5 + 200.0).abs() * 0.5).max(0.0);
    let f = footprint(0, IVec2::ZERO);
    let shadow = over(ridge, f, None);
    for c in columns(f) {
        let slow = march(|places| places.iter().map(|&p| ridge(p)).collect(), f.world(c), WORLD_TOP);
        let got = shadow.caster(c);
        assert!((got - slow).abs() < 8.0 && slow > 50.0, "column {c}: {got}, a march {slow}");
    }
}

#[test]
fn a_column_on_a_far_diagonal_lies_between_the_near_and_the_whole_march() {
    let gen = WorldGen::default();
    for at in PLACES {
        let f = footprint(0, at);
        let shadow = LandShadow::new(&gen, f, None);
        for c in columns(f).filter(|c| (c.x + c.y) % 4 == 0).step_by(29) {
            let near = march(generated(&gen), f.world(c), 32);
            let whole = march(generated(&gen), f.world(c), WORLD_TOP);
            let got = shadow.caster(c);
            assert!(near <= got && got <= whole, "column {c} of {at}: {got} not in {near}..={whole}");
        }
    }
}

#[test]
fn surface_points_are_lit_as_a_march_lights_them() {
    let gen = WorldGen::default();
    let height = generated(&gen);
    let (mut within, mut all) = (0, 0);
    for at in PLACES {
        let f = footprint(0, at);
        let shadow = LandShadow::new(&gen, f, None);
        for c in columns(f).step_by(23) {
            let p = f.world(c).as_vec2();
            let y = height(&[p])[0];
            let slow = lit(y, march(&height, f.world(c), WORLD_TOP));
            within += ((shadow.sun(Vec3::new(p.x, y, p.y)) - slow).abs() <= 0.25) as usize;
            all += 1;
        }
    }
    assert!(within * 100 >= all * 95, "{within} of {all} within 0.25 of the march");
}

#[test]
fn footprints_agree_on_shared_columns_in_any_order() {
    let gen = WorldGen::default();
    for level in [0, 2, 4] {
        // Four that meet at a corner, and a small one over that corner.
        let mut all: Vec<Footprint> = [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(x, z)| footprint(level, PLACES[0] + IVec2::new(x, z))).to_vec();
        let corner = all[3].min;
        all.push(Footprint { level, min: corner - 1, n: UVec2::new(3, 2) });
        let cache = LandCache::default();
        let forward: Vec<_> = all.iter().map(|&f| cache.shadow(&gen, f)).collect();
        let backward: Vec<_> = all.iter().rev().map(|&f| LandShadow::new(&gen, f, None)).collect();
        for a in &forward {
            for b in &backward {
                let (fa, fb) = (a.footprint(), b.footprint());
                for c in columns(fa).filter(|&c| c.cmpge(fb.min).all() && c.cmplt(fb.min + fb.n.as_ivec2()).all()) {
                    let (x, y) = (a.caster(c), b.caster(c));
                    assert_eq!(x.to_bits(), y.to_bits(), "level {level} column {c}: {x} in {fa:?}, {y} in {fb:?}");
                }
            }
        }
    }
}

#[test]
fn the_cache_works_a_footprint_out_once() {
    let gen = WorldGen::default();
    let cache = LandCache::default();
    let f = Footprint::round(1, Vec2::new(100.0, -50.0));
    assert!(std::sync::Arc::ptr_eq(&cache.shadow(&gen, f), &cache.clone().shadow(&gen, f)));
}

#[test]
fn a_point_is_dark_3_units_under_the_line_and_lit_on_it() {
    let f = Footprint::round(0, Vec2::new(10.5, 20.5));
    // Flat ground: the line is one step's rise under it.
    let shadow = over(|_| 50.0, f, None);
    for (y, s) in [(50.0, 1.0), (49.0, 1.0), (47.5, 0.5), (46.0, 0.0), (10.0, 0.0)] {
        assert_eq!(shadow.sun(Vec3::new(10.5, y, 20.5)), s, "at height {y}");
    }
}

#[test]
fn coarse_levels_test_no_lower_than_the_ground() {
    for (level, s) in [(2, 0.0), (3, 1.0)] {
        let f = Footprint::round(level, Vec2::new(100.0, 100.0));
        let shadow = over(|_| 50.0, f, None);
        assert_eq!(shadow.sun(Vec3::new(100.0, 20.0, 100.0)), s, "level {level}");
    }
}

#[test]
fn a_dug_column_counts_up_to_120_steps_sunward() {
    let f = Footprint { level: 0, min: IVec2::ZERO, n: UVec2::ONE };
    let at = f.world(IVec2::ZERO);
    // One tall column on flat ground, dug away. (120 and 124 steps are both far columns.)
    for (k, seen) in [(20, true), (120, true), (124, false)] {
        let peak = at + IVec2::new(-k, k);
        let tall = move |p: Vec2| if p.as_ivec2() == peak { 400.0 } else { 0.0 };
        let dug = move |p: IVec2, _| (p == peak).then_some(0.0);
        let before = over(tall, f, None).caster(IVec2::ZERO);
        let after = over(tall, f, Some(&dug)).caster(IVec2::ZERO);
        assert_eq!(before, 400.0 - k as f32);
        assert_eq!(after, if seen { -1.0 } else { before }, "dug {k} steps sunward");
    }
}

#[test]
fn dug_tops_ask_for_the_same_columns() {
    let gen = WorldGen::default();
    let f = footprint(1, PLACES[0]);
    let asked = |dug: Option<&DugTops>| {
        let places = std::cell::RefCell::new(Vec::new());
        sweep::shadow(
            &|at, out| {
                places.borrow_mut().extend_from_slice(at);
                gen.heights_at(at, out);
            },
            f,
            dug,
            None,
        );
        places.into_inner()
    };
    assert_eq!(asked(None), asked(Some(&|_, _| Some(0.0))));
}
