//! Why the flood fill (`occlusion::cave_walk`) drew everything in hills and
//! through the smallest hole: a bug, or what the method can't do?
//!
//! [`exact`] is the same method written again, sharing nothing with it but the
//! samples: components of empty samples per chunk, joined where two chunks
//! share an empty sample, walked with every set of directions kept (not just
//! the first to arrive). Where `cave_walk` reaches more than it, that is a bug
//! of `cave_walk`; what both reach though no line gets there is the method.
//! [`in_sight`] is a line test cell by cell, sharing nothing with either.

use std::collections::{HashMap, HashSet, VecDeque};

use bevy_math::{prelude::*, DVec3};
use bevy_platform::collections as bevy;

use atlas_mesh::{flying_edges, Masks};
use atlas_visibility::{
    occlusion::{cave_walk, dense_spaces, CullData, Tree},
    pieces::ALL_PIECES,
    regions::SampleSpaces,
};
use atlas_voxel::{Material, Sample, VoxelBuffer, APRON};
use atlas_world::lod::{ancestor, NodeKey, LEVELS};

const N: i32 = 60;

fn key(c: IVec3) -> NodeKey {
    NodeKey { level: 0, index: c }
}

struct World<'a> {
    solid: &'a dyn Fn(IVec3) -> bool,
    split: bevy::HashSet<NodeKey>,
    leaves: bevy::HashSet<NodeKey>,
    data: bevy::HashMap<NodeKey, CullData>,
    meshed: HashMap<NodeKey, Box<[u16]>>,
    buffers: HashMap<NodeKey, VoxelBuffer>,
}

impl<'a> World<'a> {
    fn new(size: IVec3, solid: &'a dyn Fn(IVec3) -> bool) -> World<'a> {
        let mut w = World { solid, split: Default::default(), leaves: Default::default(), data: Default::default(), meshed: Default::default(), buffers: Default::default() };
        for i in 0..size.x * size.y * size.z {
            let k = key(IVec3::new(i % size.x, i / size.x % size.y, i / (size.x * size.y)));
            w.split.extend((1..LEVELS).map(|l| ancestor(k, l)));
            w.leaves.insert(k);
            let b = VoxelBuffer::from_fn(64, |x, y, z| if solid(k.sample_origin() + IVec3::new(x as i32, y as i32, z as i32)) { Sample::new(255, Material::Stone) } else { Sample::AIR });
            let masks = Masks::of_buffer(&b);
            let (d, meshed) = CullData::of_masks(k, &masks, &flying_edges::mesh_chunk(&b), ALL_PIECES);
            w.data.insert(k, d);
            w.meshed.insert(k, meshed);
            w.buffers.insert(k, b);
        }
        w
    }

    fn with_surface(&self) -> usize {
        self.data.values().filter(|d| d.bounds.is_some()).count()
    }

    /// Chunks the game's walk would draw.
    fn walked(&self, eye: Vec3) -> HashSet<NodeKey> {
        let tree = Tree { split: &self.split, leaves: &self.leaves };
        let home = tree.leaf_at(eye.floor().as_ivec3()).unwrap();
        let start = SampleSpaces::of_masks(&Masks::of_buffer(&self.buffers[&home])).space_at((eye.floor().as_ivec3() - home.min()).as_uvec3());
        assert!(start.is_some(), "the eye is in rock");
        let r = cave_walk(eye, &tree, &dense_spaces(&self.data), start).unwrap();
        self.leaves.iter().copied().filter(|k| self.data[k].bounds.is_some() && r.sees_any(*k, &self.meshed[k])).collect()
    }

    /// Chunks with a cut cell a line from the eye gets beside.
    fn in_sight(&self, eye: Vec3) -> HashSet<NodeKey> {
        let mut out = HashSet::new();
        for &k in &self.leaves {
            let (lo, hi) = (k.min(), k.max());
            'chunk: for z in lo.z..hi.z {
                for y in lo.y..hi.y {
                    for x in lo.x..hi.x {
                        let c = IVec3::new(x, y, z);
                        if (self.solid)(c) != (self.solid)(c + IVec3::Y) || (self.solid)(c) != (self.solid)(c + IVec3::X) || (self.solid)(c) != (self.solid)(c + IVec3::Z) {
                            let empty = (0..8).map(|i| c + IVec3::new(i & 1, i >> 1 & 1, i >> 2)).filter(|p| !(self.solid)(*p));
                            if empty.into_iter().any(|p| line(self.solid, eye, p)) {
                                out.insert(k);
                                break 'chunk;
                            }
                        }
                    }
                }
            }
        }
        out
    }

    /// The method written again (see the module's notes).
    fn exact(&self, eye: Vec3) -> HashSet<NodeKey> {
        let at = |c: IVec3| (c.x + (N + 1) * (c.y + (N + 1) * c.z)) as usize;
        // Per chunk, each owned sample's component (0: solid).
        let mut labels: HashMap<IVec3, Vec<u32>> = HashMap::new();
        for k in &self.leaves {
            let mut of = vec![0u32; ((N + 1) * (N + 1) * (N + 1)) as usize];
            let mut count = 0;
            for i in 0..of.len() as i32 {
                let first = IVec3::new(i % (N + 1), i / (N + 1) % (N + 1), i / ((N + 1) * (N + 1)));
                if of[i as usize] != 0 || (self.solid)(k.min() + first) {
                    continue;
                }
                count += 1;
                of[i as usize] = count;
                let mut stack = vec![first];
                while let Some(c) = stack.pop() {
                    for d in [IVec3::X, IVec3::NEG_X, IVec3::Y, IVec3::NEG_Y, IVec3::Z, IVec3::NEG_Z] {
                        let n = c + d;
                        if n.cmpge(IVec3::ZERO).all() && n.cmple(IVec3::splat(N)).all() && of[at(n)] == 0 && !(self.solid)(k.min() + n) {
                            of[at(n)] = count;
                            stack.push(n);
                        }
                    }
                }
            }
            labels.insert(k.index, of);
        }
        let mut links: HashMap<(IVec3, u32), HashSet<(usize, IVec3, u32)>> = HashMap::new();
        for (&c, of) in &labels {
            for f in 0..6 {
                let mut d = IVec3::ZERO;
                d[f / 2] = if f % 2 == 0 { -1 } else { 1 };
                let Some(theirs) = labels.get(&(c + d)) else { continue };
                for j in 0..(N + 1) * (N + 1) {
                    let mut p = IVec3::ZERO;
                    (p[(f / 2 + 1) % 3], p[(f / 2 + 2) % 3]) = (j % (N + 1), j / (N + 1));
                    let mut q = p;
                    p[f / 2] = if f % 2 == 0 { 0 } else { N };
                    q[f / 2] = N - p[f / 2];
                    if of[at(p)] != 0 {
                        links.entry((c, of[at(p)])).or_default().insert((f, c + d, theirs[at(q)]));
                    }
                }
            }
        }
        let cell = eye.floor().as_ivec3();
        let home = NodeKey::holding(cell, 0);
        let mut queue: VecDeque<(IVec3, u32, u8)> = (0..8).map(|i| (home.index, labels[&home.index][at(cell - home.min() + IVec3::new(i & 1, i >> 1 & 1, i >> 2))], 0)).filter(|s| s.1 != 0).collect();
        let mut seen: HashSet<_> = queue.iter().copied().collect();
        while let Some((c, l, dirs)) = queue.pop_front() {
            for &(f, n, m) in links.get(&(c, l)).into_iter().flatten() {
                if dirs & 1 << (f ^ 1) == 0 && seen.insert((n, m, dirs | 1 << f)) {
                    queue.push_back((n, m, dirs | 1 << f));
                }
            }
        }
        let reached: HashSet<(IVec3, u32)> = seen.into_iter().map(|s| (s.0, s.1)).collect();
        // Drawn: a component reached borders a solid sample.
        let mut out = HashSet::new();
        for (&c, of) in &labels {
            let k = key(c);
            let touches = (0..of.len() as i32).any(|i| {
                let p = IVec3::new(i % (N + 1), i / (N + 1) % (N + 1), i / ((N + 1) * (N + 1)));
                of[i as usize] != 0 && reached.contains(&(c, of[i as usize])) && (0..27).any(|j| {
                    let n = p + IVec3::new(j % 3, j / 3 % 3, j / 9) - 1;
                    n.cmpge(IVec3::ZERO).all() && n.cmple(IVec3::splat(N)).all() && of[at(n)] == 0
                })
            });
            if touches {
                out.insert(k);
            }
        }
        out
    }
}

/// Whether a line from `a` to sample `b` meets no solid sample: every cube
/// round a sample that it passes, in order.
fn line(solid: &dyn Fn(IVec3) -> bool, a: Vec3, b: IVec3) -> bool {
    let (a, b) = (a.as_dvec3() + 0.5, b.as_dvec3() + 0.5);
    let d = b - a;
    let mut c = a.floor().as_ivec3();
    let end = b.floor().as_ivec3();
    let step = d.signum().as_ivec3();
    let inv = d.abs().recip();
    let mut next = DVec3::select(d.cmpgt(DVec3::ZERO), a.ceil() - a, a - a.floor()) * inv;
    next = DVec3::select(d.cmpeq(DVec3::ZERO), DVec3::INFINITY, next);
    while c != end {
        if solid(c) {
            return false;
        }
        let i = if next.x <= next.y && next.x <= next.z { 0 } else if next.y <= next.z { 1 } else { 2 };
        if next[i] > 1.0 {
            break;
        }
        c[i] += step[i];
        next[i] += inv[i];
    }
    true
}

/// Rooms and passages under everything, 16 high, held up by pillars.
fn caves(p: IVec3) -> bool {
    (24..40).contains(&p.y) && !(p.x.rem_euclid(37) < 6 && p.z.rem_euclid(41) < 6)
}

fn report(name: &str, w: &World, eye: Vec3) -> [usize; 4] {
    let (walk, exact, sight) = (w.walked(eye), w.exact(eye), w.in_sight(eye));
    println!("{name:<34} {:>3} chunks with a surface; cave_walk {:>3}, written again {:>3}, in sight {:>3}; only cave_walk {}, only written again {}, in sight but not walked {}",
        w.with_surface(), walk.len(), exact.len(), sight.len(), walk.difference(&exact).count(), exact.difference(&walk).count(), sight.difference(&walk).count());
    assert_eq!(sight.difference(&walk).count(), 0, "{name}: hides what is in sight");
    [w.with_surface(), walk.len(), exact.len(), sight.len()]
}

/// One hole a sample wide: far off, it brings back the caves past it (the walk
/// never turns back); in the eye's own chunk, where no way was taken yet, every
/// cave there is.
#[test]
fn the_smallest_hole_opens_everything() {
    let eye = Vec3::new(160.5, 134.5, 160.5);
    let size = IVec3::new(6, 3, 6);
    let sealed = |p: IVec3| p.y < 131 && !caves(p);
    let far = |p: IVec3| sealed(p) && !(p.x == 290 && p.z == 290);
    let near = |p: IVec3| sealed(p) && !(p.x == 130 && p.z == 130);
    let shut = report("caves, no hole", &World::new(size, &sealed), eye);
    let away = report("caves, a hole 1 wide, 183 away", &World::new(size, &far), eye);
    let open = report("caves, a hole 1 wide, 43 away", &World::new(size, &near), eye);
    assert_eq!(shut[1], shut[3], "sealed, the walk is exact");
    for w in [away, open] {
        assert_eq!(w[3], shut[3], "nothing more is in sight");
        assert_eq!(w[1], w[2], "a bug would be a difference here");
        assert!(w[1] > shut[1]);
    }
    assert!(open[1] >= shut[1] + 36, "drawn: {} of {}", open[1], open[0]);
}

/// Bare hills, no cave: all the air is one space, so what is behind a hill is
/// reached over it.
#[test]
fn hills_are_all_one_space() {
    let solid = |p: IVec3| (p.y as f32) < 80.0 + 45.0 * (p.x as f32 / 33.0).sin() * (p.z as f32 / 41.0).cos();
    let w = World::new(IVec3::new(8, 3, 8), &solid);
    let [_, walk, exact, sight] = report("hills, no caves", &w, Vec3::new(155.5, 40.5, 5.5));
    assert_eq!(walk, exact);
    assert!(sight * 5 < walk, "{sight} in sight, {walk} walked");
}

/// A room joined to the next by a slot 1 wide round a corner.
#[test]
fn a_small_join_opens_the_next_room() {
    let solid = |p: IVec3| {
        let a = (10..110).contains(&p.x) && (10..50).contains(&p.y) && (10..110).contains(&p.z);
        let b = (130..350).contains(&p.x) && (10..50).contains(&p.y) && (10..230).contains(&p.z);
        let slot = p.y == 12 && ((p.z == 100 && (110..121).contains(&p.x)) || (p.x == 120 && (100..106).contains(&p.z)) || (p.z == 105 && (120..131).contains(&p.x)));
        !(a || b || slot)
    };
    let w = World::new(IVec3::new(6, 1, 4), &solid);
    let [_, walk, exact, sight] = report("two rooms, a bent slot 1 wide", &w, Vec3::new(30.5, 30.5, 30.5));
    assert_eq!(walk, exact);
    assert_eq!((sight, walk), (4, 16));
}

/// THE BUG, small: two tunnels whose ends meet only at a corner, on the face
/// between two chunks. The surface is shut there (solid joins diagonally), and
/// inside a chunk the labelling keeps such tunnels apart. But a face is kept as
/// squares, set where any corner of the square is in the space, so on a face both
/// tunnels set the square between them and the walk passes.
#[test]
fn a_diagonal_touch_on_a_chunk_face_leaks() {
    // Owned samples start at 2: the first face between chunks is x = 62.
    let tunnels = |face: i32| move |p: IVec3| !((p.y == 30 && p.z == 30 && (10..=face).contains(&p.x)) || (p.y == 31 && p.z == 31 && (face..180).contains(&p.x)) || (p - IVec3::new(12, 30, 30)).abs().max_element() < 4);
    let eye = Vec3::new(12.5, 30.5, 30.5);
    let count = |face: i32| {
        let solid = tunnels(face);
        report(&format!("tunnels touching at x = {face}"), &World::new(IVec3::new(3, 1, 1), &solid), eye)
    };
    let inside = count(40);
    let on_face = count(62);
    assert_eq!(inside[1], inside[2], "inside a chunk it is right");
    assert_eq!((on_face[1], on_face[2]), (3, 2), "on a face it leaks: mend it and this fails");
}

/// How much of what is drawn too much the bug is to blame for, on the game's
/// own ground.
#[test]
fn on_the_games_ground_the_bug_is_small() {
    use atlas_world::{edits::Overlay, generator::WorldGen, lod::{node_buffer, BoundsCache}};
    let gen = WorldGen::default();
    for (name, x, z) in [("hills", -1900.0, 700.0), ("mountain", -795.0, -194.0), ("hillside", -1659.6, 435.2)] {
        let eye = Vec3::new(x, gen.shape(x, z).height + 4.0, z);
        let size = IVec3::new(7, 5, 7);
        // Moved so the eye's chunk is the middle one of the top but one row.
        let first = NodeKey::holding(eye.floor().as_ivec3(), 0).index - IVec3::new(3, 3, 3);
        let cache = BoundsCache::default();
        let buffers: HashMap<IVec3, Option<VoxelBuffer>> = (0..size.x * size.y * size.z)
            .map(|i| IVec3::new(i % size.x, i / size.x % size.y, i / (size.x * size.y)))
            .map(|c| (c, node_buffer(key(c + first), &gen, &Overlay::default(), &cache)))
            .collect();
        let uniform: HashMap<IVec3, bool> = buffers.keys().map(|c| (*c, cache.known_uniform(key(*c + first)).unwrap_or(false))).collect();
        let solid = |p: IVec3| {
            let c = ((p - APRON as i32).div_euclid(IVec3::splat(N))).clamp(IVec3::ZERO, size - 1);
            let l = p - key(c).sample_origin();
            match &buffers[&c] {
                Some(b) if l.cmpge(IVec3::ZERO).all() && l.cmplt(IVec3::splat(64)).all() => b.get(l.x as usize, l.y as usize, l.z as usize).is_solid(),
                Some(_) => p.y < 60,
                None => uniform[&c],
            }
        };
        let w = World::new(size, &solid);
        let eye = eye - (first * N).as_vec3();
        let [_, walk, exact, sight] = report(&format!("generated, {name}"), &w, eye);
        println!("    of {} drawn too much, the bug makes {}", walk - sight, walk - exact);
        assert!(walk >= exact && exact >= sight);
    }
}

/// Over random ground full of thin and diagonal joins, `cave_walk` against the
/// method written again.
#[test]
fn over_noise_it_reaches_what_the_method_does() {
    let (mut more, mut less, mut total) = (0, 0, 0);
    for seed in 0..6u32 {
        let mut s = seed.wrapping_mul(7919).wrapping_add(12345);
        let mut next = |n: i32| {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            (s >> 4) as i32 % n
        };
        // Tunnels a sample or two wide, turning, some only meeting at corners.
        let mut open: HashSet<IVec3> = HashSet::new();
        let eye = IVec3::new(100, 60, 100);
        for t in 0..70 {
            let mut p = if t < 3 { eye } else { IVec3::new(next(230), next(110), next(230)) + 4 };
            for _ in 0..12 {
                let mut d = IVec3::ZERO;
                d[next(3) as usize] = 1 - 2 * next(2);
                if next(3) == 0 {
                    d[next(3) as usize] = 1 - 2 * next(2);
                }
                for _ in 0..5 + next(40) {
                    p = (p + d).clamp(IVec3::splat(3), IVec3::new(240, 120, 240));
                    open.insert(p);
                }
            }
        }
        for i in 0..8 {
            open.insert(eye + IVec3::new(i & 1, i >> 1 & 1, i >> 2));
        }
        let solid = move |p: IVec3| !open.contains(&p);
        let w = World::new(IVec3::new(4, 2, 4), &solid);
        let eye = eye.as_vec3() + 0.5;
        let (walk, exact) = (w.walked(eye), w.exact(eye));
        report(&format!("noise {seed}"), &w, eye);
        more += walk.difference(&exact).count();
        less += exact.difference(&walk).count();
        total += exact.len();
    }
    println!("over noise: {total} reached; {more} more by cave_walk, {less} fewer");
}
