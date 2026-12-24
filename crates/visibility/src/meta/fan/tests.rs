use super::*;
use atlas_voxel::{Material, Sample, VoxelBuffer};
use bevy_platform::collections::HashSet;

use super::super::{bricks::Bricks, words::Words};

fn key(x: i32, y: i32, z: i32) -> NodeKey {
    NodeKey { level: 0, index: IVec3::new(x, y, z) }
}

fn masks(k: NodeKey, solid: &dyn Fn(Vec3) -> bool) -> Result<Arc<Masks>, bool> {
    let b = VoxelBuffer::from_fn(64, |x, y, z| if solid(k.to_world(Vec3::new(x as f32, y as f32, z as f32))) { Sample::new(255, Material::Stone) } else { Sample::AIR });
    let m = Masks::of_buffer(&b);
    if (0..63).any(|z| (0..63).any(|y| m.cut(y, z) != 0)) { Ok(Arc::new(m)) } else { Err(m.row(5, 5) != 0) }
}

/// A fan over chunks `0..n`, which builds what is asked for, as the game does, and
/// comes to rest at `eye`. What it draws, and what was built.
struct World<'a, M> {
    fan: Fan<M>,
    solid: &'a dyn Fn(Vec3) -> bool,
    built: HashSet<NodeKey>,
    now: f32,
}

impl<'a, M: Meta> World<'a, M> {
    fn new(n: IVec3, tiers: bool, solid: &'a dyn Fn(Vec3) -> bool) -> Self {
        let mut fan = Fan { tiers, ..Fan::<M>::default() };
        fan.set_chunks((0..n.x * n.y * n.z).map(|i| key(i % n.x, i / n.x % n.y, i / (n.x * n.y))), Vec3::ZERO);
        World { fan, solid, built: HashSet::default(), now: 0.0 }
    }

    fn build(&mut self, k: NodeKey) {
        let m = masks(k, self.solid);
        self.fan.learned(k, Known::of(m.as_deref().map_err(|s| *s)));
        if let Ok(m) = m {
            self.fan.lend(k, m, self.now);
        }
        self.built.insert(k);
    }

    fn rest(&mut self, eye: Vec3) -> HashSet<NodeKey> {
        for _ in 0..200 {
            self.now += 0.016;
            self.fan.look(Eyes { now: eye, velocity: Vec3::ZERO, facing: None }, self.now, 512);
            for k in self.fan.asked.drain().map(|a| a.0).collect::<Vec<_>>() {
                self.build(k);
            }
        }
        self.fan.met.keys().filter(|k| self.fan.draws(**k, self.now)).copied().collect()
    }
}

fn both(n: IVec3, solid: &dyn Fn(Vec3) -> bool, check: &dyn Fn(&str, &mut dyn FnMut(Vec3) -> HashSet<NodeKey>)) {
    let (mut words, mut tiers) = (World::<Words>::new(n, false, solid), World::<Bricks<10>>::new(n, true, solid));
    check("words", &mut |eye| words.rest(eye));
    check("tiers", &mut |eye| tiers.rest(eye));
}

/// Behind a ridge nothing is drawn; from over it, and over every chunk, all is.
#[test]
fn a_ridge_hides_what_is_behind_it() {
    let solid = |p: Vec3| p.y < if (125.0..135.0).contains(&p.x) { 110.0 } else { 40.0 };
    both(IVec3::new(5, 2, 1), &solid, &|name, rest| {
        let low = rest(Vec3::new(20.0, 50.0, 30.0));
        assert_eq!((0..5).map(|x| low.contains(&key(x, 0, 0))).collect::<Vec<_>>(), [true, true, true, false, false], "{name}");
        let high = rest(Vec3::new(20.0, 300.0, 30.0));
        assert!((0..5).all(|x| high.contains(&key(x, 0, 0))), "{name}: {high:?}");
    });
}

/// A cave under the ground, a hole a sample wide to it: hidden but for what the hole
/// shows. What no line gets to is never built.
#[test]
fn a_pinhole_opens_no_cave() {
    let cave = |p: Vec3| p.min_element() > 10.0 && p.y < 40.0 && p.x < 410.0 && p.z < 290.0;
    let hole = |p: Vec3| p.x == 220.0 && p.z == 150.0 && p.y > 20.0;
    let solid = |p: Vec3| p.y < 80.0 && !cave(p) && !hole(p);
    let mut w = World::<Words>::new(IVec3::new(7, 2, 5), false, &solid);
    let drawn = w.rest(Vec3::new(210.0, 85.0, 150.0));
    // Lines from round the eye may leave the little world and come back in at its sides.
    let below = |set: &HashSet<NodeKey>| set.iter().filter(|k| k.index.y == 0 && k.index.x % 6 != 0 && k.index.z % 4 != 0).count();
    assert!((0..7).all(|x| drawn.contains(&key(x, 1, 2))), "{drawn:?}");
    assert!(below(&drawn) <= 1 && below(&w.built) <= 1, "of 15: {} drawn, {} built", below(&drawn), below(&w.built));
}

/// Dug open, what is behind a wall comes into sight.
#[test]
fn digging_shows_what_was_hidden() {
    let wall = |p: Vec3| (70.0..80.0).contains(&p.x) || p.y < 10.0;
    let dug = |p: Vec3| wall(p) && Vec2::new(p.y - 30.0, p.z - 30.0).length() > 12.0;
    let eye = Vec3::new(20.0, 30.0, 30.0);
    let mut w = World::<Words>::new(IVec3::new(3, 1, 1), false, &wall);
    assert!(!w.rest(eye).contains(&key(2, 0, 0)));
    w.solid = &dug;
    w.fan.changed(w.now);
    w.build(key(1, 0, 0));
    assert!(w.rest(eye).contains(&key(2, 0, 0)));
}

/// From in the rock the air beyond is seen, as rock isn't drawn from behind.
#[test]
fn an_eye_in_rock_sees_out_of_it() {
    let solid = |p: Vec3| p.x < 90.0 || p.x > 200.0;
    both(IVec3::new(5, 1, 1), &solid, &|name, rest| {
        let drawn = rest(Vec3::new(30.0, 30.0, 30.0));
        assert!(drawn.contains(&key(3, 0, 0)) && !drawn.contains(&key(4, 0, 0)), "{name}: {drawn:?}");
    });
}

/// Trees whose ground is behind a ridge, and whose tops show over it.
#[test]
fn trees_show_over_a_ridge() {
    let solid = |p: Vec3| p.y < if (100.0..110.0).contains(&p.x) { 40.0 } else { 20.0 };
    let eye = Vec3::new(10.0, 38.0, 30.0);
    let mut w = World::<Words>::new(IVec3::new(3, 1, 1), false, &solid);
    let far = key(2, 0, 0);
    w.build(far);
    assert!(!w.rest(eye).contains(&far));
    let tree = (Vec3::new(20.0, 18.0, 20.0), Vec3::new(30.0, 45.0, 35.0));
    w.fan.grown(far, Canopy::of([tree].into_iter(), 1.0));
    assert!(w.rest(eye).contains(&far));
}
