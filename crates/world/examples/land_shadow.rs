//! The land's shadow at 5 mountain places, levels 0 to 6: the time a footprint takes, and the
//! share of surface points lit within 0.25 of a 1-unit march (`docs/plans/graphics/lighting.md`,
//! trial 1). `cargo run --release -p atlas-world --example land_shadow`; under a minute.

use std::time::Instant;

use atlas_world::{
    generator::WorldGen,
    land::{lit, Footprint, LandShadow},
    lod::{NodeKey, LEVELS, WORLD_TOP},
};
use bevy_math::prelude::*;

/// Every `EVERY`th surface column of a footprint is marched.
const EVERY: usize = 2;

fn main() {
    let gen = WorldGen::default();
    let places = mountains(&gen, 5);
    println!("places (x, height, z): {places:.0?}");
    println!("level  ms a footprint (median, worst)  within 0.25  points  of them shaded by the march");
    for level in 0..LEVELS {
        let (mut ms, mut within, mut all, mut shaded) = (Vec::new(), 0, 0, 0);
        for place in &places {
            let key = NodeKey::holding(place.as_ivec3(), level);
            let f = Footprint::node(key);
            let start = Instant::now();
            let shadow = LandShadow::new(&gen, f, None);
            ms.push(start.elapsed().as_secs_f64() * 1e3);
            for i in (0..(f.n.x * f.n.y) as usize).step_by(EVERY) {
                let c = f.min + IVec2::new((i % f.n.x as usize) as i32, (i / f.n.x as usize) as i32);
                let at = f.world(c);
                let y = gen.shape(at.x as f32, at.y as f32).height;
                let slow = lit(y, march(&gen, at, y));
                let fast = shadow.sun(Vec3::new(at.x as f32, y, at.y as f32));
                within += ((fast - slow).abs() <= 0.25) as usize;
                shaded += (slow < 0.5) as usize;
                all += 1;
            }
        }
        ms.sort_by(f64::total_cmp);
        let share = |n: usize| 100.0 * n as f64 / all as f64;
        println!("{level:5}  {:6.2} {:6.2}  {:24.2} %  {all:6}  {:5.1} %", ms[ms.len() / 2], ms[ms.len() - 1], share(within), share(shaded));
    }
}

/// `C` at world `(x, z)` by every 1-unit step toward the sun, as far as a summit could still
/// shade a point at height `y`.
fn march(gen: &WorldGen, at: IVec2, y: f32) -> f32 {
    let mut top = f32::MIN;
    let mut k = 1;
    while k <= WORLD_TOP && (WORLD_TOP - k) as f32 > top.max(y) {
        let places: [Vec2; 64] = std::array::from_fn(|i| (at + IVec2::new(-1, 1) * (k + i as i32)).as_vec2());
        for (i, s) in gen.shapes_at(&places).iter().enumerate() {
            top = top.max(s.height - (k + i as i32) as f32);
        }
        k += 64;
    }
    top
}

/// The highest columns of a coarse grid from 2 to 8 km out, at least 1.5 km apart.
fn mountains(gen: &WorldGen, count: usize) -> Vec<Vec3> {
    let mut found: Vec<Vec3> = (-80..80)
        .flat_map(|z| (-80..80).map(move |x| IVec2::new(x, z) * 100))
        .filter(|p| p.as_vec2().length() > 2000.0)
        .map(|p| Vec3::new(p.x as f32, gen.shape(p.x as f32, p.y as f32).height, p.y as f32))
        .collect();
    found.sort_by(|a, b| b.y.total_cmp(&a.y));
    let mut places: Vec<Vec3> = Vec::new();
    for p in found {
        if places.len() < count && places.iter().all(|q| q.xz().distance(p.xz()) > 1500.0) {
            places.push(p);
        }
    }
    places
}
