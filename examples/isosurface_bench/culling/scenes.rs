//! The scenes the culling is held to (`docs/research/culling-metadata.md`). Fixed
//! before anything was compared; they may only be made harder.

use std::sync::Arc;

use bevy::math::{IVec3, Vec2, Vec3};
use atlas_voxel::{density_from_distance, Material, Sample};
use atlas_world::{edits::EditStore, generator::WorldGen, terrain::VOXEL};

use super::world::{Ground, Source, World};

pub struct Scene {
    pub name: &'static str,
    pub world: World,
    pub eye: Vec3,
    /// Where the eye goes, for a scene that moves: a straight way, and its speed.
    pub to: Option<(Vec3, f32)>,
}

pub const NAMES: [&str; 21] = [
    // Underground.
    "sealed caves", "pinhole near", "pinhole far", "hole far", "dug shaft", "cave mouth", "in a cave", "small join",
    // Horizon.
    "hills", "hillside", "mountain", "range behind", "over a ridge", "peak over ridge", "gap and tunnel", "tower and notch", "high up",
    // Moving.
    "moving in hills", "up over a ridge", "down a shaft", "rising fast",
];

/// Digs or builds in balls of radius `r` along `a..=b`.
fn line(edits: &mut EditStore, a: Vec3, b: Vec3, r: f32, dig: bool) {
    let (lo, hi) = ((a.min(b) - r - 2.0).floor().as_ivec3(), (a.max(b) + r + 2.0).ceil().as_ivec3());
    let way = b - a;
    for z in lo.z..=hi.z {
        for y in lo.y..=hi.y {
            for x in lo.x..=hi.x {
                let p = Vec3::new(x as f32, y as f32, z as f32);
                let t = ((p - a).dot(way) / way.length_squared().max(1e-6)).clamp(0.0, 1.0);
                let inside = (r - p.distance(a + way * t)) / VOXEL as f32;
                let on_lattice = IVec3::new(x, y, z) % VOXEL == IVec3::ZERO;
                if on_lattice && inside > if dig { 0.0 } else { -1.0 } {
                    edits.set(IVec3::new(x, y, z), Sample::new(density_from_distance(if dig { -inside } else { inside }), Material::Stone));
                }
            }
        }
    }
}

/// Smooth noise in 0..1, a feature a unit.
fn noise(p: Vec2) -> f32 {
    let hash = |x: f32, y: f32| ((x as i32).wrapping_mul(374_761_393).wrapping_add((y as i32).wrapping_mul(668_265_263)) as u32).wrapping_mul(1_274_126_177).rotate_left(13) % 4096;
    let (c, f) = (p.floor(), p - p.floor());
    let f = f * f * (3.0 - 2.0 * f);
    let at = |x: f32, y: f32| hash(c.x + x, c.y + y) as f32 / 4095.0;
    (at(0.0, 0.0) * (1.0 - f.x) + at(1.0, 0.0) * f.x) * (1.0 - f.y) + (at(0.0, 1.0) * (1.0 - f.x) + at(1.0, 1.0) * f.x) * f.y
}

/// Ground with a little roughness over `land`, and what `air` carves from it.
fn made(land: impl Fn(Vec2) -> f32 + Send + Sync + Clone + 'static, air: impl Fn(Vec3) -> f32 + Send + Sync + 'static) -> World {
    let height = move |p: Vec2| land(p) + 5.0 * noise(p / 37.0) + 1.5 * noise(p / 9.0);
    let h = height.clone();
    World::new(Source::Made(Arc::new(move |p| (height(Vec2::new(p.x, p.z)) - p.y).min(air(p))), Arc::new(move |x, z| h(Vec2::new(x, z)))))
}

/// Halls and passages everywhere under y = 40: air is negative.
fn halls(p: Vec3) -> f32 {
    let floor = (p.y + 62.0).rem_euclid(46.0) - 23.0;
    let wall = |a: f32, b: f32| ((a / 23.0).sin() + (b / 29.0).cos()) * 9.0 + 5.0;
    if p.y > 40.0 { p.y - 40.0 + 8.0 } else { (floor.abs() - 8.0).max(-wall(p.x + p.y, p.z)).max(p.y - 40.0) }
}

/// A shaft `r` wide from y = 20 up, at (x, z).
fn shaft(p: Vec3, at: Vec2, r: f32) -> f32 {
    (Vec2::new(p.x, p.z).distance(at) - r).max(20.0 - p.y)
}

/// A ridge `high` along z at `x`, `wide` across.
fn ridge(p: Vec2, x: f32, high: f32, wide: f32) -> f32 {
    high * (-((p.x - x) / wide).powi(2)).exp()
}

fn over(gen: &WorldGen, x: f32, z: f32, up: f32) -> Vec3 {
    Vec3::new(x, gen.height(x, z) + up, z)
}

/// The scene called `name`, built round its eye when first asked for.
pub fn scene(name: &'static str) -> Scene {
    let gen = WorldGen::default();
    let made_at = |world: World, x: f32, z: f32, up: f32| {
        let y = world.height(x, z) + up;
        Scene { name, world, eye: Vec3::new(x, y, z), to: None }
    };
    let dug = |eye: Vec3, dig: &dyn Fn(&mut EditStore)| {
        let mut edits = EditStore::default();
        dig(&mut edits);
        Scene { name, world: World::new(Source::Generated(edits)), eye, to: None }
    };
    let as_is = |eye: Vec3| dug(eye, &|_| {});
    let flat = |_: Vec2| 62.0;
    match name {
        "sealed caves" => made_at(made(flat, halls), 30.0, 30.0, 4.0),
        "pinhole near" => made_at(made(flat, |p| halls(p).min(shaft(p, Vec2::new(44.5, 38.5), 1.0))), 30.0, 30.0, 4.0),
        "pinhole far" => made_at(made(flat, |p| halls(p).min(shaft(p, Vec2::new(330.5, 260.5), 1.0))), 30.0, 30.0, 4.0),
        "hole far" => made_at(made(flat, |p| halls(p).min(shaft(p, Vec2::new(330.5, 260.5), 7.0))), 30.0, 30.0, 4.0),
        "small join" => {
            let hall = |p: Vec3, lo: Vec3, hi: Vec3| (lo - p).max(p - hi).max_element();
            let air = move |p: Vec3| {
                let a = hall(p, Vec3::new(-60.0, -80.0, -60.0), Vec3::new(60.0, -30.0, 60.0));
                let b = hall(p, Vec3::new(90.0, -80.0, -60.0), Vec3::new(420.0, -30.0, 300.0));
                let slot = hall(p, Vec3::new(58.0, -70.0, 40.0), Vec3::new(92.0, -67.0, 42.0));
                a.min(b).min(slot)
            };
            Scene { name, world: made(flat, air), eye: Vec3::new(-20.0, -60.0, -10.0), to: None }
        }
        "dug shaft" => {
            let top = over(&gen, -1900.0, 700.0, 0.0);
            dug(top + Vec3::new(1.0, 3.0, 0.5), &|e| {
                line(e, top + Vec3::Y * 4.0, top - Vec3::Y * 90.0, 4.0, true);
                line(e, top - Vec3::Y * 90.0, top + Vec3::new(120.0, -90.0, 30.0), 5.0, true);
            })
        }
        "cave mouth" => {
            // Into the slope that rises most round here.
            let eye = over(&gen, -1659.6, 435.2, 4.0);
            let way = (0..64).map(|i| Vec2::from_angle(i as f32 * std::f32::consts::TAU / 64.0)).max_by(|a, b| {
                let h = |d: &Vec2| gen.height(eye.x + d.x * 50.0, eye.z + d.y * 50.0);
                h(a).total_cmp(&h(b))
            });
            let way = way.map(|w| Vec3::new(w.x, 0.0, w.y)).unwrap();
            dug(eye, &|e| {
                line(e, eye + way * 12.0, eye + way * 130.0 - Vec3::Y * 12.0, 6.0, true);
                line(e, eye + way * 130.0 - Vec3::Y * 12.0, eye + way * 130.0 + Vec3::new(way.z, -0.3, -way.x) * 150.0, 12.0, true);
            })
        }
        "in a cave" => {
            // The first roomy place 35 to 90 under the ground, round the start's caves.
            let mut world = World::new(Source::Generated(EditStore::default()));
            let mut eye = None;
            'search: for i in 0..4000 {
                let (x, z) = (-1900.0 + (i % 40) as f32 * 9.0, 700.0 + (i / 40 % 10) as f32 * 9.0);
                let p = over(&gen, x, z, -35.0 - (i / 400) as f32 * 6.0);
                if world.open(p, 4) {
                    eye = Some(p);
                    break 'search;
                }
            }
            Scene { name, world, eye: eye.expect("a cave"), to: None }
        }
        "hills" => as_is(over(&gen, -1900.0, 700.0, 3.0)),
        "hillside" => as_is(Vec3::new(-1659.6, 46.2, 435.2)),
        "mountain" => as_is(over(&gen, -795.0, -194.0, 4.0)),
        "range behind" => as_is(over(&gen, -5200.0, 3100.0, 4.0)),
        "high up" => as_is(over(&gen, 150.0, 120.0, 300.0)),
        // A valley, seen over a ridge from half-way up the other side.
        "over a ridge" => made_at(made(|p| 40.0 + ridge(p, 260.0, 90.0, 60.0) + ridge(p, 900.0, 160.0, 120.0) + 100.0 * ((-p.x) / 500.0).clamp(0.0, 1.0), halls), -300.0, 30.0, 4.0),
        // A near ridge, and a peak far behind it whose top alone stands over it.
        "peak over ridge" => made_at(made(|p| 40.0 + ridge(p, 160.0, 60.0, 50.0) + 420.0 * (-(p - Vec2::new(1300.0, 200.0)).length_squared() / 90_000.0).exp(), halls), 0.0, 30.0, 4.0),
        // A wall of a mountain with a cleft, and a tunnel through it, and land behind.
        "gap and tunnel" => {
            let land = |p: Vec2| 40.0 + ridge(p, 420.0, 260.0, 110.0) * (((p.y - 160.0).abs() - 10.0) / 40.0).clamp(0.0, 1.0) + ridge(p, 1500.0, 120.0, 200.0);
            made_at(made(land, |p| halls(p).min(Vec2::new(p.y - 58.0, p.z + 40.0).length() - 9.0)), 0.0, 0.0, 14.0)
        }
        // The far range, with a tower built behind its nearer hills and a notch dug in
        // one: both 700 units off and more.
        "tower and notch" => {
            let eye = over(&gen, -5200.0, 3100.0, 4.0);
            // Where the ground hides most behind it.
            let hidden = |d: Vec2| {
                let slope = |r: f32| (gen.height(eye.x + d.x * r, eye.z + d.y * r) - eye.y) / r;
                let near = (4..70).map(|i| (i as f32 * 10.0, slope(i as f32 * 10.0))).max_by(|a, b| a.1.total_cmp(&b.1)).unwrap();
                (near, slope(900.0))
            };
            let way = (0..128).map(|i| Vec2::from_angle(i as f32 * std::f32::consts::TAU / 128.0)).max_by(|a, b| {
                let gap = |d: &Vec2| { let (near, far) = hidden(*d); near.1.min(0.5) - far };
                gap(a).total_cmp(&gap(b))
            }).unwrap();
            let ((at, slope), _) = hidden(way);
            let foot = over(&gen, eye.x + way.x * 900.0, eye.z + way.y * 900.0, -10.0);
            let top = eye.y + slope * 900.0 + 70.0;
            let side = Vec2::new(-way.y, way.x);
            let crest = Vec2::new(eye.x, eye.z) + (way + side * 0.35).normalize() * at.max(300.0);
            let crest = over(&gen, crest.x, crest.y, 0.0);
            dug(eye, &|e| {
                line(e, foot, Vec3::new(foot.x, top.max(foot.y + 60.0), foot.z), 16.0, false);
                let along = Vec3::new(way.x, 0.0, way.y) * 90.0;
                for h in [-30.0, -10.0, 10.0] {
                    line(e, crest - along + Vec3::Y * h, crest + along + Vec3::Y * h, 16.0, true);
                }
            })
        }
        "moving in hills" => {
            let mut s = as_is(over(&gen, -1900.0, 700.0, 8.0));
            s.to = Some((Vec3::new(-1840.0, gen.height(-1840.0, 740.0).max(gen.height(-1870.0, 720.0)).max(s.eye.y - 6.0) + 8.0, 740.0), 20.0));
            s
        }
        // Added 2026-12-24, after a hole found in the game: off from rest at 90 a second.
        "rising fast" => {
            let mut s = as_is(Vec3::new(150.0, 46.0, 120.0));
            s.to = Some((Vec3::new(150.0, 100.0, 120.0), 90.0));
            s
        }
        "up over a ridge" => {
            let mut s = made_at(made(|p| 40.0 + ridge(p, 130.0, 90.0, 45.0) + ridge(p, 900.0, 160.0, 120.0), halls), 0.0, 30.0, 4.0);
            s.to = Some((s.eye + Vec3::new(30.0, 130.0, 0.0), 40.0));
            s
        }
        "down a shaft" => {
            let mut s = made_at(made(flat, |p| halls(p).min(shaft(p, Vec2::new(30.0, 30.0), 6.0))), 30.0, 30.0, 6.0);
            s.to = Some((Vec3::new(30.0, 24.0, 30.0), 20.0));
            s
        }
        _ => unreachable!("no scene {name}"),
    }
}
