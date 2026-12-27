use super::*;
use atlas_voxel::{Material, Sample, VoxelBuffer};
use atlas_world::terrain::{CHUNK, STRIDE};
use bevy_platform::collections::HashSet;

fn key(x: i32, y: i32, z: i32) -> NodeKey {
    NodeKey { level: 0, index: IVec3::new(x, y, z) }
}

/// Places in these tests are in sixtieths of a chunk: a sample each, by default.
const PART: f32 = STRIDE as f32 / 60.0;

fn masks(k: NodeKey, solid: &dyn Fn(Vec3) -> bool) -> Result<Arc<Masks>, bool> {
    let b = VoxelBuffer::from_fn(CHUNK, |x, y, z| if solid((k.sample_origin().as_vec3() + Vec3::new(x as f32, y as f32, z as f32) * k.step() as f32) / PART) { Sample::new(255, Material::Stone) } else { Sample::AIR });
    let m = Masks::of_buffer(&b);
    if (0..CHUNK - 1).any(|z| (0..CHUNK - 1).any(|y| m.cut(y, z) != 0)) { Ok(Arc::new(m)) } else { Err(m.row(5, 5) != 0) }
}

/// A fan over chunks `0..n`, which builds what is asked for, as the game does, and
/// comes to rest at `eye`. What it draws, and what was built.
struct World<'a> {
    fan: Fan,
    solid: &'a dyn Fn(Vec3) -> bool,
    built: HashSet<NodeKey>,
    now: f32,
}

impl<'a> World<'a> {
    fn new(n: IVec3, solid: &'a dyn Fn(Vec3) -> bool) -> Self {
        let mut fan = Fan::default();
        fan.set_chunks((0..n.x * n.y * n.z).map(|i| key(i % n.x, i / n.x % n.y, i / (n.x * n.y))), Vec3::ZERO);
        World { fan, solid, built: HashSet::default(), now: 0.0 }
    }

    fn build(&mut self, k: NodeKey) {
        let m = masks(k, self.solid);
        self.fan.learned(k, Known::of(m.as_deref().map_err(|s| *s)));
        self.built.insert(k);
    }

    fn rest(&mut self, eye: Vec3) -> HashSet<NodeKey> {
        for _ in 0..200 {
            self.now += 0.016;
            self.fan.look(Eyes { now: eye * PART, velocity: Vec3::ZERO, facing: None }, self.now, 512);
            for k in self.fan.asked.drain().map(|a| a.0).collect::<Vec<_>>() {
                self.build(k);
            }
        }
        self.fan.met.keys().filter(|k| self.fan.draws(**k, self.now)).copied().collect()
    }
}

/// Behind a ridge nothing is drawn; from over it, and over every chunk, all is.
#[test]
fn a_ridge_hides_what_is_behind_it() {
    let solid = |p: Vec3| p.y < if (125.0..135.0).contains(&p.x) { 110.0 } else { 40.0 };
    let mut w = World::new(IVec3::new(5, 2, 1), &solid);
    let low = w.rest(Vec3::new(20.0, 50.0, 30.0));
    assert_eq!((0..5).map(|x| low.contains(&key(x, 0, 0))).collect::<Vec<_>>(), [true, true, true, false, false]);
    let high = w.rest(Vec3::new(20.0, 300.0, 30.0));
    assert!((0..5).all(|x| high.contains(&key(x, 0, 0))), "{high:?}");
}

/// The chunk behind a ridge isn't drawn, but lines went through it, over the ridge and no lower:
/// what stands behind it that high is in sight.
#[test]
fn lines_over_a_ridge_say_how_low_they_went() {
    let solid = |p: Vec3| p.y < if (125.0..135.0).contains(&p.x) { 50.0 } else { 20.0 };
    let mut w = World::new(IVec3::new(5, 2, 1), &solid);
    let eye = Vec3::new(20.0, 46.0, 30.0);
    let drawn = w.rest(eye);
    let behind = key(3, 0, 0);
    let (_, low) = w.fan.seen_through(w.now, HOLD).find(|t| t.0 == behind).expect("lines went through it");
    // The ridge's top is some 50, and 105 to 115 off; the chunk's near side is at 182.
    let (low, least) = ((behind.min().y as f32 + low) / PART, eye.y + (50.0 - eye.y) / 115.0 * 162.0);
    assert!(!drawn.contains(&behind) && (least - 1.0..least + 3.0).contains(&low), "lowest at {low}, not some {least}");
    // Under the ground none went.
    assert!(w.fan.seen_through(w.now, HOLD).all(|(k, low)| (k.min().y as f32 + low) / PART > 17.0));
}

/// A cave under the ground, a hole a sample wide to it: hidden but for what the hole
/// shows. What no line gets to is never built.
#[test]
fn a_pinhole_opens_no_cave() {
    let cave = |p: Vec3| p.min_element() > 10.0 && p.y < 40.0 && p.x < 410.0 && p.z < 290.0;
    let hole = |p: Vec3| p.x == 220.0 && p.z == 150.0 && p.y > 20.0;
    let solid = |p: Vec3| p.y < 80.0 && !cave(p) && !hole(p);
    let mut w = World::new(IVec3::new(7, 2, 5), &solid);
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
    let mut w = World::new(IVec3::new(3, 1, 1), &wall);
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
    let mut w = World::new(IVec3::new(5, 1, 1), &solid);
    let drawn = w.rest(Vec3::new(30.0, 30.0, 30.0));
    assert!(drawn.contains(&key(3, 0, 0)) && !drawn.contains(&key(4, 0, 0)), "{drawn:?}");
}

/// The mesh stands up to a cell out from the last solid sample, so an eye in the air right
/// beside that may be behind it, and sees through the wall. A cell further off it doesn't.
#[test]
fn an_eye_right_beside_a_wall_sees_through_it() {
    // (Told to a part of a sample.)
    if CHUNK != 64 {
        return;
    }
    let solid = |p: Vec3| p.x < 10.0 || (70.0..90.0).contains(&p.x) || p.x > 200.0;
    let drawn = [89.6, 91.0].map(|x| World::new(IVec3::new(5, 1, 1), &solid).rest(Vec3::new(x, 30.0, 30.0)));
    let seen = drawn.each_ref().map(|d| [0, 3].map(|x| d.contains(&key(x, 0, 0))));
    assert_eq!(seen, [[true, true], [false, true]], "chunk 0, behind the wall, and 3, before it; from 89.6 and 91: {drawn:?}");
}

/// Right over the ground, where a corner of the eye's cell is solid, as much is in sight as a
/// cell higher.
#[test]
fn an_eye_right_over_the_ground_sees_as_far() {
    if CHUNK != 64 {
        return;
    }
    let solid = |p: Vec3| p.y < 40.0;
    // The highest solid sample is at 39: its cube ends half a cell up.
    let seen = [41.0, 39.9, 39.6].map(|y| World::new(IVec3::new(14, 1, 5), &solid).rest(Vec3::new(30.0, y, 150.0)).len());
    assert!(seen[1] * 10 >= seen[0] * 9 && seen[2] * 10 >= seen[0] * 9, "drawn from 41, 39.9 and 39.6 up: {seen:?}");
}

/// What is in sight of a resting eye stays drawn when it sets off, and when the ground changes:
/// it is looked at again in time, though no line met it for long and none does by chance.
#[test]
fn the_end_of_a_rest_hides_nothing() {
    let solid = |p: Vec3| p.y < 40.0;
    for dug in [false, true] {
        let mut w = World::new(IVec3::new(14, 1, 5), &solid);
        let eye = Vec3::new(30.0, 46.0, 150.0);
        let rest = w.rest(eye);
        let long_ago = w.now - 2.0 * HOLD;
        for m in w.fan.met.values_mut() {
            (m.at, m.near, m.close) = (long_ago, long_ago, long_ago);
        }
        assert!(rest.iter().all(|k| w.fan.draws(*k, w.now)), "the eye rested for less than {} s", 2.0 * HOLD);
        for frame in 1..=30 {
            w.now += 0.016;
            if dug && frame == 1 {
                w.fan.changed(w.now);
            }
            let velocity = if dug { Vec3::ZERO } else { Vec3::X * 6.0 };
            w.fan.look(Eyes { now: eye * PART + velocity * 0.016 * frame as f32, velocity, facing: None }, w.now, 0);
            let lost: Vec<_> = rest.iter().filter(|k| !w.fan.draws(**k, w.now)).collect();
            assert!(lost.is_empty(), "dug {dug}, frame {frame}: {} of {} gone: {lost:?}", lost.len(), rest.len());
        }
    }
}

/// And what no line meets any more goes `HOLD` seconds later at most: the end of a rest
/// doesn't count as being met, however often the eye moves.
#[test]
fn what_is_not_met_again_goes() {
    let solid = |p: Vec3| p.y < 40.0;
    for dug in [false, true] {
        let mut w = World::new(IVec3::new(14, 1, 5), &solid);
        let eye = Vec3::new(30.0, 46.0, 150.0);
        w.rest(eye);
        // Outside the grid, so no line gets there.
        let (hidden, now) = (key(3, -9, 3), w.now);
        w.fan.met.insert(hidden, Met { at: now, near: now, close: now, point: eye * PART - Vec3::Y * 500.0, tries: 0 });
        for frame in 1..=70 {
            w.now += 0.016;
            if dug && frame == 1 {
                w.fan.changed(w.now);
            }
            let velocity = if dug { Vec3::ZERO } else { Vec3::X * 6.0 };
            w.fan.look(Eyes { now: eye * PART + velocity * 0.016 * frame as f32, velocity, facing: None }, w.now, 512);
        }
        assert!(!w.fan.draws(hidden, w.now), "dug {dug}: drawn {:.2} s after it was last met", w.now - now);
    }
}

/// Of a chunk a line gets into, every eighth on its way counts: one from over the ground down to
/// a floor in the lower half marks the lower eighth too. After a long rest they still count for
/// a while.
#[test]
fn a_line_marks_the_eighths_on_its_way() {
    let big = NodeKey { level: 1, index: IVec3::ZERO };
    // Rock under y 20 of 2..122, seen from high on the -x side.
    let solid = |p: Vec3| p.y < 20.0;
    let mut fan = Fan::default();
    fan.set_chunks([big], Vec3::ZERO);
    let m = masks(big, &solid);
    fan.learned(big, Known::of(m.as_deref().map_err(|s| *s)));
    let mut now = 0.0;
    for _ in 0..300 {
        now += 0.016;
        fan.look(Eyes { now: Vec3::new(-30.0, 140.0, 30.0) * PART, velocity: Vec3::ZERO, facing: None }, now, 512);
    }
    // The floor is in the four lower eighths.
    assert_eq!(fan.parts(now, 1.0)[&big] & 0b0011_0011, 0b0011_0011);
    now += 10.0;
    fan.changed(now);
    assert_eq!(fan.parts(now + 0.1, 1.0)[&big] & 0b0011_0011, 0b0011_0011);
}
