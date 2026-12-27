//! The lists held to brute force, which shares nothing with them: triangles are cut by a chunk's
//! six sides here, and tried against separating axes there. With made shapes of every kind: the
//! game has only trees, but buildings and hanging things must fit.

use super::{lists::{over_line, EVERYTHING}, reach::reaching_into, *};

use bevy_platform::collections::HashSet;

use atlas_world::lod::{select, Window, LEVELS, VIEW};

struct Random(u32);

impl Random {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 >> 8) as f32 / (1 << 24) as f32
    }

    fn within(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * self.next()
    }
}

type Shape = Vec<[Vec3; 3]>;

/// A box's twelve triangles.
fn block(lo: Vec3, hi: Vec3) -> Shape {
    let c = |i: usize| Vec3::new(if i & 1 == 0 { lo.x } else { hi.x }, if i & 2 == 0 { lo.y } else { hi.y }, if i & 4 == 0 { lo.z } else { hi.z });
    let sides = [[0, 1, 3, 2], [4, 5, 7, 6], [0, 1, 5, 4], [2, 3, 7, 6], [0, 2, 6, 4], [1, 3, 7, 5]];
    sides.iter().flat_map(|s| [[c(s[0]), c(s[1]), c(s[2])], [c(s[0]), c(s[2]), c(s[3])]]).collect()
}

/// A cone round `at`, to a point at `tip`.
fn cone(at: Vec3, tip: Vec3, r: f32) -> Shape {
    let p = |i: usize| at + Quat::from_rotation_y(i as f32 / 7.0 * std::f32::consts::TAU) * Vec3::X * r;
    (0..7).map(|i| [p(i), p(i + 1), tip]).collect()
}

/// A tower, a hall of two wings (an L), a bridge on legs; its foot in the ground.
fn building(i: usize, at: Vec3, size: f32) -> Shape {
    let part = |lo: [f32; 3], hi: [f32; 3]| block(at + Vec3::from(lo) - Vec3::Y * 4.0, at + Vec3::from(hi));
    match i % 3 {
        0 => part([0.0; 3], [size * 0.25, size, size * 0.25]),
        1 => [part([0.0; 3], [size, 16.0, 14.0]), part([0.0, 0.0, 14.0], [14.0, 16.0, size])].concat(),
        _ => (0..=(size / 30.0) as i32).map(|i| part([i as f32 * 30.0, 0.0, 2.0], [i as f32 * 30.0 + 3.0, 24.0, 6.0])).chain([part([0.0, 24.0, 0.0], [size, 27.0, 8.0])]).flatten().collect(),
    }
}

/// Whether some of a triangle lies in a box: what is left of it after cutting by six planes.
fn cut(t: [Vec3; 3], lo: Vec3, hi: Vec3) -> bool {
    let mut poly = t.to_vec();
    for axis in 0..3 {
        for (at, sign) in [(lo[axis], 1.0), (hi[axis], -1.0)] {
            let inside = |p: Vec3| (p[axis] - at) * sign;
            let mut out = Vec::new();
            for i in 0..poly.len() {
                let (p, q) = (poly[i], poly[(i + 1) % poly.len()]);
                let (a, b) = (inside(p), inside(q));
                if a >= 0.0 {
                    out.push(p);
                }
                if (a >= 0.0) != (b >= 0.0) {
                    out.push(p + (q - p) * (a / (a - b)));
                }
            }
            poly = out;
        }
    }
    !poly.is_empty()
}

/// The chunks there with the eye at one place, of every level.
fn chunks(eye: Vec3) -> Vec<NodeKey> {
    let mut out: Vec<NodeKey> = select(eye, Window::at_origin(UVec3::new(4, 3, 4)), VIEW, &HashSet::default()).leaves.into_iter().collect();
    out.sort_unstable_by_key(|k| (k.level, k.index.to_array()));
    out
}

/// Shapes over the land and under it, a third of a kind, each in the chunk that holds its foot.
fn things(chunks: &[NodeKey], random: &mut Random, n: usize) -> Vec<(Object, Shape)> {
    let there: HashSet<NodeKey> = chunks.iter().copied().collect();
    let mut out = Vec::new();
    for i in 0..n {
        let at = Vec3::new(random.within(-700.0, 900.0), random.within(-120.0, 220.0), random.within(-700.0, 900.0));
        let (kind, shape) = match i % 3 {
            0 => (Kind::Tree, cone(at, at + Vec3::Y * random.within(3.0, 18.0), random.within(1.0, 14.0))),
            1 => (Kind::Building, building(i / 3, at, random.within(12.0, 240.0))),
            _ => (Kind::Hanging, cone(at, at - Vec3::Y * random.within(4.0, 162.0), random.within(1.0, 9.0))),
        };
        let owner = (0..LEVELS).map(|l| NodeKey::at(at, l)).find(|k| there.contains(k));
        out.extend(owner.map(|k| (Object::new(kind, k, at, shape.iter().copied()).expect("no longer than its kind may be"), shape)));
    }
    out
}

/// Every chunk a shape touches is in its list, whatever level is there, and hardly any more.
#[test]
fn an_object_lists_the_chunks_it_touches() {
    let mut random = Random(7);
    let (mut touched, mut more) = (0, 0);
    for eye in [Vec3::new(100.0, 60.0, 100.0), Vec3::new(-600.0, 90.0, 500.0)] {
        let chunks = chunks(eye);
        for (o, shape) in things(&chunks, &mut random, 400) {
            for k in &chunks {
                // A hair inside: what ends at a side doesn't reach over it.
                let (lo, hi) = (k.low() + 2e-3, k.high() - 2e-3);
                let (is, listed) = (shape.iter().any(|t| cut(*t, lo, hi)), o.touches.contains(k));
                assert!(listed || !is, "{:?} at {} touches {k:?} and doesn't list it", o.kind, o.at);
                touched += is as usize;
                more += (listed && !is) as usize;
            }
        }
    }
    // A tree's few are for the wind.
    assert!(touched > 1000 && more * 40 < touched, "{touched} touched, {more} listed and not touched");
}

/// Groups come and go, chunks come into sight and go, higher and lower: what the lists draw is
/// each time what the rule says of each group, asked afresh.
#[test]
fn the_lists_keep_up_with_the_rule() {
    let mut random = Random(11);
    let chunks = chunks(Vec3::new(100.0, 60.0, 100.0));
    let objects: Vec<Object> = things(&chunks, &mut random, 900).into_iter().map(|t| t.0).collect();
    let all: Vec<Group> = objects.iter().flat_map(|o| groups(std::slice::from_ref(o))).map(|g| g.0).collect();
    let near: Vec<NodeKey> = chunks.iter().filter(|k| all.iter().any(|g| g.chunks.contains(k))).copied().collect();
    let (mut lists, mut there) = (Lists::default(), HashMap::<u32, Group>::default());
    let (mut drawn, mut by_height, mut changes) = (0, 0, 0);
    for step in 0..60 {
        for g in all.iter().skip(step % 7).step_by(9) {
            match there.iter().find(|t| t.1 == g).map(|t| *t.0) {
                Some(id) => {
                    lists.remove(id);
                    there.remove(&id);
                }
                None => assert!(there.insert(lists.add(g.clone()), g.clone()).is_none(), "a number given twice"),
            }
        }
        let was: HashMap<u32, bool> = there.keys().map(|i| (*i, lists.draws(*i))).collect();
        let mut now: HashMap<NodeKey, f32> = HashMap::default();
        for k in &near {
            match (random.next() * 4.0) as u32 {
                0 => now.insert(*k, EVERYTHING),
                1 | 2 => now.insert(*k, over_line(*k, random.within(0.0, k.size() as f32))),
                _ => None,
            };
        }
        let changed = lists.see(now.clone());
        for (id, g) in &there {
            let rule = g.chunks.iter().any(|k| now.get(k).is_some_and(|from| g.top >= *from));
            assert_eq!(lists.draws(*id), rule, "step {step}, {g:?}");
            assert!(rule == was[id] || changed.contains(id), "step {step}: {g:?} changed, and nothing said so");
            drawn += rule as usize;
            by_height += (!rule && g.chunks.iter().any(|k| now.contains_key(k))) as usize;
        }
        changes += changed.len();
    }
    assert!(drawn > 1000 && by_height > 300 && changes > 1000, "{drawn} drawn, {by_height} under the lines: too little to tell");
}

/// Objects drawn as one touch the same chunks of about their own size; the group lists all that
/// any of them touches and no more; and each object is in one group.
#[test]
fn a_group_is_of_objects_that_touch_the_same() {
    let objects: Vec<Object> = things(&chunks(Vec3::new(100.0, 60.0, 100.0)), &mut Random(3), 600).into_iter().map(|t| t.0).collect();
    let owners: HashSet<NodeKey> = objects.iter().map(|o| o.owner).collect();
    for owner in owners {
        let mine: Vec<Object> = objects.iter().filter(|o| o.owner == owner).cloned().collect();
        let groups = groups(&mine);
        let mut seen: Vec<usize> = groups.iter().flat_map(|g| g.1.iter().copied()).collect();
        seen.sort_unstable();
        assert_eq!(seen, (0..mine.len()).collect::<Vec<_>>());
        for (g, of) in &groups {
            let of: Vec<&Object> = of.iter().map(|i| &mine[*i]).collect();
            let near = |o: &Object| o.touches.iter().filter(|k| k.level + 1 >= owner.level).copied().collect::<Vec<_>>();
            assert!(of.iter().all(|o| near(o) == near(of[0]) && o.touches.iter().all(|k| g.chunks.contains(k))), "{g:?}");
            assert!(g.chunks.iter().all(|k| of.iter().any(|o| o.touches.contains(k))), "{g:?}");
            assert_eq!(g.top, of.iter().map(|o| o.top).fold(f32::NEG_INFINITY, f32::max));
        }
    }
}

/// A lamp whose chain comes from two chunks higher, through a whole one: its chunk is asked for
/// though it isn't beside the one it hangs into. One that is longer than its kind may be is refused.
#[test]
fn what_hangs_through_a_whole_chunk_is_found() {
    let hall = NodeKey { level: 0, index: IVec3::ZERO };
    let at = Vec3::new(30.0, 190.5, 30.0);
    let owner = NodeKey::at(at, 0);
    // (How many chunks it hangs through is told for those of 60 units.)
    if owner.index.y != 3 {
        return;
    }
    let lamp = |long: f32| Object::new(Kind::Hanging, owner, at, cone(at, at - Vec3::Y * long, 2.0).into_iter());
    assert!(lamp(140.0).unwrap().touches.contains(&hall));
    assert!(lamp(200.0).is_none(), "farther than anything is looked for");
    let unbuilt: Vec<NodeKey> = (1..6).map(|y| NodeKey { level: 0, index: IVec3::new(0, y, 0) }).collect();
    let asked = |kind: Kind| reaching_into(&unbuilt, &[hall], kind.reach()).into_iter().map(|a| a.0.index.y).collect::<Vec<_>>();
    assert_eq!(asked(Kind::Hanging), [1, 2, 3]);
    assert_eq!(asked(Kind::Tree), [1]);
}

/// Whatever reaches into a chunk that counts is in one that is asked, or it is refused.
#[test]
fn all_that_may_reach_are_asked() {
    let mut random = Random(23);
    let chunks = chunks(Vec3::new(100.0, 60.0, 100.0));
    let counting: Vec<NodeKey> = chunks.iter().step_by(5).copied().collect();
    for kind in [Kind::Tree, Kind::Building, Kind::Hanging] {
        let asked = reaching_into(&chunks, &counting, kind.reach());
        let mut reaching = 0;
        for (o, _) in things(&chunks, &mut random, 900).into_iter().filter(|t| t.0.kind == kind) {
            for (i, _) in counting.iter().enumerate().filter(|(_, k)| o.touches.contains(k)) {
                reaching += 1;
                assert!(asked.iter().any(|(k, into)| *k == o.owner && into.contains(&i)), "{kind:?} at {}: {:?} isn't asked", o.at, o.owner);
            }
        }
        assert!(reaching > 40, "{kind:?}: {reaching} reach, too few to tell");
    }
}
