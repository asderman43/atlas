use super::*;
use crate::{
    graph::SpaceGraph,
    occlusion::{dense_spaces, face_axes, tests::flat, Tree, CELLS, FACES},
    packed::tests::{mixed_tree, rng},
    pieces::{piece_at, ALL_PIECES},
    regions::SampleSpaces,
    shadows::tests::Scene,
};
use atlas_mesh::Masks;
use atlas_world::lod::{ancestor, NodeKey};
use bevy_platform::collections::{HashMap, HashSet};

// ---------------------------------------------------------------- arcs

fn diamond64(x: f64, y: f64) -> f64 {
    if y >= 0.0 {
        if x >= 0.0 {
            y / (x + y)
        } else {
            1.0 - x / (-x + y)
        }
    } else if x < 0.0 {
        2.0 - y / (-x - y)
    } else {
        3.0 + x / (x - y)
    }
}

#[test]
fn diamond_is_monotone_in_the_angle() {
    let mut r = rng(1);
    let mut v: Vec<(f64, f32)> = (0..20_000)
        .map(|_| {
            let a = r() as f64 * std::f64::consts::TAU;
            let len = 0.001 + r() as f64 * 1000.0;
            (a, diamond((a.cos() * len) as f32, (a.sin() * len) as f32))
        })
        .collect();
    v.sort_by(|a, b| a.0.total_cmp(&b.0));
    for w in v.windows(2) {
        assert!(w[1].1 >= w[0].1 - 1e-5, "{w:?}");
    }
    assert_eq!([diamond(1.0, 0.0), diamond(0.0, 1.0), diamond(-1.0, 0.0), diamond(0.0, -1.0)], [0.0, 1.0, 2.0, 3.0]);
    for _ in 0..1000 {
        let (x, y) = (r() * 20.0 - 10.0, r() * 20.0 - 10.0);
        let d = (diamond(-x, -y) - diamond(x, y)).rem_euclid(4.0);
        assert!((d - 2.0).abs() < 1e-4, "({x}, {y}): {d}");
    }
}

/// Boxes, each with points in it: random, straddling the seam (+x), thin,
/// far and near.
fn boxes(r: &mut impl FnMut() -> f32) -> Vec<(Vec2, Vec2)> {
    let mut out = Vec::new();
    for i in 0..3000 {
        let c = Vec2::new(r() * 200.0 - 100.0, r() * 200.0 - 100.0) * if i % 5 == 0 { 50.0 } else { 1.0 };
        let h = Vec2::new(r(), r()) * [0.0, 0.5, 5.0, 40.0][i % 4];
        let c = if i % 7 == 0 { Vec2::new(c.x.abs() + h.x + 0.01, h.y * (r() - 0.5)) } else { c };
        out.push((c - h, c + h));
    }
    out
}

/// Every point of every box is in its arc; the arc is no wider than the
/// corners' angles plus rounding; a box holding the origin is full, and
/// one well under half a circle isn't. With `pad` steps at each end.
fn arcs_hold(pad: i32) -> Vec<String> {
    let mut r = rng(4);
    let mut bad = Vec::new();
    for (lo, hi) in boxes(&mut r) {
        let arc = Arc::of_box_rounded(lo, hi, pad);
        let origin = lo.cmple(Vec2::ZERO).all() && hi.cmpge(Vec2::ZERO).all();
        if origin {
            if !arc.is_full() {
                bad.push(format!("{lo} {hi}: holds the origin, arc {arc:?}"));
            }
            continue;
        }
        let corners = [lo, Vec2::new(hi.x, lo.y), Vec2::new(lo.x, hi.y), hi];
        let mut points: Vec<Vec2> = corners.to_vec();
        for _ in 0..40 {
            points.push(lo + (hi - lo) * Vec2::new(r(), r()));
        }
        for p in points {
            if !arc.contains(step_of(p.x, p.y)) {
                bad.push(format!("{lo} {hi}: point {p} (step {}) outside {arc:?}", step_of(p.x, p.y)));
            }
        }
        // Exact span of the corners, in steps.
        let a: Vec<f64> = corners.iter().map(|c| diamond64(c.x as f64, c.y as f64)).collect();
        let span = a.iter().map(|&x| (x - a[0] + 2.0).rem_euclid(4.0) - 2.0).fold((0.0f64, 0.0f64), |(mn, mx), d| (mn.min(d), mx.max(d)));
        let steps = (span.1 - span.0) * (STEPS / 4) as f64;
        if arc.is_full() {
            if steps < 0.98 * HALF as f64 {
                bad.push(format!("{lo} {hi}: full, but spans {steps} steps"));
            }
        } else if arc.len as f64 > steps + 2.0 * pad as f64 + 2.5 {
            bad.push(format!("{lo} {hi}: {} steps, spans {steps}", arc.len));
        }
    }
    bad
}

#[test]
fn arcs_hold_their_boxes() {
    let bad = arcs_hold(1);
    assert!(bad.is_empty(), "{} failures: {:?}", bad.len(), &bad[..bad.len().min(5)]);
    // A box touching the origin, on an edge or a corner, is full.
    assert!(!Arc::of_box(Vec2::new(0.0, 1.0), Vec2::new(3.0, 2.0)).is_full());
    assert!(Arc::of_box(Vec2::new(0.0, 0.0), Vec2::new(3.0, 2.0)).is_full());
    assert!(Arc::of_box(Vec2::new(-1.0, 0.0), Vec2::new(3.0, 2.0)).is_full());
    assert!(cone_of_box(Vec3::splat(-1.0), Vec3::ONE) == FULL_CONE);
}

fn random_arc(r: &mut impl FnMut() -> f32) -> Arc {
    let scale = [30.0, 3000.0, 32767.0][(r() * 3.0) as usize % 3];
    Arc { lo: (r() * 65536.0) as u16, len: (r() * scale) as u16 }
}

/// Meet, hull and covers against every step of the circle.
#[test]
fn meet_and_hull_are_exact() {
    let mut r = rng(6);
    for round in 0..300 {
        let a = random_arc(&mut r);
        let b = if round % 10 == 0 { Arc::FULL } else { random_arc(&mut r) };
        let m = a.meet(b);
        let h = a.hull(b);
        let mut covered = vec![false; STEPS as usize];
        let mut both_any = false;
        for q in 0..STEPS {
            let q = q as u16;
            let (ia, ib) = (a.contains(q), b.contains(q));
            covered[q as usize] = ia || ib;
            both_any |= ia && ib;
            assert_eq!(m.is_some_and(|m| m.contains(q)), ia && ib, "{a:?} ∩ {b:?} at {q}: {m:?}");
            if ia || ib {
                assert!(h.contains(q), "{a:?} ∪ {b:?} at {q}: {h:?}");
            }
        }
        assert_eq!(m.is_some(), both_any);
        // The hull is the circle less the largest gap: the smallest arc.
        let mut gap = 0;
        if !covered.iter().all(|&c| c) {
            let start = covered.iter().position(|&c| c).unwrap();
            let mut run = 0;
            for k in 0..STEPS as usize {
                if covered[(start + k) % STEPS as usize] {
                    run = 0;
                } else {
                    run += 1;
                    gap = gap.max(run);
                }
            }
        }
        let want = STEPS as usize - gap - 1;
        if want >= HALF as usize {
            assert!(h.is_full(), "{a:?} ∪ {b:?}: {h:?}, smallest {want}");
        } else {
            assert_eq!(h.len as usize, want, "{a:?} ∪ {b:?}");
        }
        assert!(h.covers(a) && h.covers(b));
        assert_eq!(a.covers(b), (0..STEPS).all(|q| !b.contains(q as u16) || a.contains(q as u16)), "{a:?} ⊇ {b:?}");
    }
}

// ---------------------------------------------------------------- scenes

fn tube(p: Vec3, a: Vec3, b: Vec3) -> f32 {
    let ab = b - a;
    let h = ((p - a).dot(ab) / ab.length_squared()).clamp(0.0, 1.0);
    p.distance(a + ab * h)
}

/// Whether every sample of the cells holding the box `lo..hi` is empty.
fn open(rock: &impl Fn(Vec3) -> f32, lo: Vec3, hi: Vec3) -> bool {
    let (a, b) = (lo.floor().as_ivec3(), hi.floor().as_ivec3() + 1);
    (a.z..=b.z).all(|z| (a.y..=b.y).all(|y| (a.x..=b.x).all(|x| rock(IVec3::new(x, y, z).as_vec3()) <= 0.0)))
}

/// The eye box's corners and middle.
fn eyes_of(eye: Vec3, slack: f32) -> Vec<Vec3> {
    let mut out: Vec<Vec3> = (0..8).map(|c| eye + Vec3::new([-slack, slack][c & 1], [-slack, slack][c >> 1 & 1], [-slack, slack][c >> 2])).collect();
    out.push(eye);
    out
}

/// A scene's culling data, by samples: per leaf its data, its spaces by
/// samples and the spaces its mesh lies in.
struct Culled {
    data: HashMap<NodeKey, CullData>,
    samples: HashMap<NodeKey, (SampleSpaces, Box<[u16]>)>,
}

impl Culled {
    fn of(scene: &Scene) -> Culled {
        let samples: HashMap<NodeKey, (SampleSpaces, Box<[u16]>)> = scene
            .nodes
            .iter()
            .map(|(k, b)| {
                let masks = Masks::of_buffer(b);
                let s = SampleSpaces::of_masks(&masks);
                let m = s.meshed(&masks, ALL_PIECES);
                (*k, (s, m))
            })
            .collect();
        Culled { data: scene.data.clone(), samples }
    }

    /// The same with every node's inside kept, as if all were dug.
    fn dug(scene: &Scene) -> Culled {
        let mut out = Culled::of(scene);
        for (k, b) in &scene.nodes {
            out.data.get_mut(k).unwrap().inside = Some(std::sync::Arc::new(SampleSpaces::of_masks(&Masks::of_buffer(b))));
        }
        out
    }

    /// The eye's space, and the squares lines from `eyes` leave it by.
    fn exits(&self, tree: &Tree, eye: Vec3, eyes: &EyeBox) -> Option<Space> {
        let home = tree.leaf_at(eye.floor().as_ivec3())?;
        let cell = |p: IVec3| (p - home.min()).div_euclid(IVec3::splat(home.step()));
        let (lo, hi) = eyes.cells();
        self.samples.get(&home).and_then(|s| s.0.exits_from(cell(eye.floor().as_ivec3()).as_uvec3(), cell(lo), cell(hi)))
    }

    fn start(&self, tree: &Tree, eye: Vec3) -> Option<Space> {
        let home = tree.leaf_at(eye.floor().as_ivec3())?;
        self.samples.get(&home).and_then(|s| s.0.space_at(((eye.floor().as_ivec3() - home.min()) / home.step()).as_uvec3()))
    }
}

/// Brute force: from eyes in open space (the eye box too), every ground
/// triangle of a node the sight walk hides (and the walk doesn't) is behind
/// another triangle from every corner of the eye box; so is every triangle
/// in a piece the walk counts seen and the sight walk doesn't. And every
/// crossing of a node face by a line in sight lies in a portal of a link
/// between the two leaves. Returns (triangles checked, failures).
fn hidden_is_hidden(scene: &Scene, tree: &Tree, eyes: &[(Vec3, f32)], brk: Break) -> (usize, usize, Vec<String>) {
    let culled = Culled::dug(scene);
    let mut graph = SpaceGraph::breaking(brk);
    graph.update(tree, &culled.data);
    let (mut checked, mut crossings, mut bad) = (0, 0, Vec::new());
    let node_of: HashMap<NodeKey, u32> = scene.nodes.iter().enumerate().map(|(i, (k, _))| (*k, i as u32)).collect();
    for &(eye, slack) in eyes {
        let start = culled.start(tree, eye);
        let walk = graph.cave_walk(eye, start).expect("in the tree");
        let eyes = EyeBox::new(eye, slack);
        let sight = graph.sight_walk_out(eye, eyes, start, culled.exits(tree, eye, &eyes).as_ref()).expect("in the tree");
        let corners = eyes_of(eye, slack);
        for (k, (_, meshed)) in &culled.samples {
            let bounds = culled.data[k].bounds;
            let part_new = !sight.sees(&graph, *k, meshed, bounds) && graph.sees_any(&walk, *k, meshed);
            let walk_pieces = graph.pieces_reached(&walk, *k);
            let sight_pieces = sight.pieces_seen(&graph, *k, ALL_PIECES);
            let n = node_of[k];
            for (i, t) in scene.triangles.iter().enumerate() {
                if scene.owner[i] != (n, false) || i % 3 != 0 {
                    continue;
                }
                let centre = (t[0] + t[1] + t[2]) / 3.0;
                let piece_new = piece_at(*k, centre).is_some_and(|p| {
                    let b = crate::pieces::piece_bit(p);
                    walk_pieces & b != 0 && sight_pieces & b == 0
                });
                if !(part_new || piece_new) {
                    continue;
                }
                checked += 1;
                for &e in &corners {
                    if !scene.blocked(e, centre, i as u32) {
                        bad.push(format!("{k:?} {} hidden, but its triangle at {centre} is in sight from {e} (eye {eye}, slack {slack})", if part_new { "part" } else { "piece" }));
                    }
                }
            }
        }
        // Crossings: lines in sight from the eye to every 17th triangle.
        for (i, t) in scene.triangles.iter().enumerate().filter(|(i, _)| i % 17 == 0) {
            let centre = (t[0] + t[1] + t[2]) / 3.0;
            if scene.blocked(eye, centre, i as u32) {
                continue;
            }
            for axis in 0..3 {
                let (a, b) = (eye[axis].min(centre[axis]), eye[axis].max(centre[axis]));
                // Level-0 face planes: 2 + 60 k.
                let mut plane = ((a - 2.0) / 60.0).ceil() * 60.0 + 2.0;
                while plane < b {
                    let s = (plane - eye[axis]) / (centre[axis] - eye[axis]);
                    let q = eye + (centre - eye) * s;
                    plane += 60.0;
                    let d = (centre - eye).normalize() * 0.01;
                    let (Some(n), Some(m)) = (tree.leaf_at((q - d).floor().as_ivec3()), tree.leaf_at((q + d).floor().as_ivec3())) else { continue };
                    if n == m || (0..3).any(|o| o != axis && ((q[o] - 2.0).rem_euclid(60.0) < 1e-2 || (q[o] - 2.0).rem_euclid(60.0) > 60.0 - 1e-2)) {
                        continue;
                    }
                    let f = 2 * axis + (centre[axis] > eye[axis]) as usize;
                    crossings += 1;
                    if !portal_holds(&graph, n, f, m, q) {
                        bad.push(format!("a line from {eye} to {centre} crosses from {n:?} to {m:?} at {q}, in no portal"));
                    }
                }
            }
        }
    }
    (checked, crossings, bad)
}

/// Whether a link from a space of leaf `n` across face `f` to a space of
/// leaf `m` has a portal holding `q`.
fn portal_holds(graph: &SpaceGraph, n: NodeKey, f: usize, m: NodeKey, q: Vec3) -> bool {
    let (Some(&i), Some(&j)) = (graph.index.get(&n), graph.index.get(&m)) else { return false };
    let theirs = graph.slot_first(j)..graph.slot_first(j) + graph.slot_count(j);
    (graph.slot_first(i)..graph.slot_first(i) + graph.slot_count(i)).any(|s| {
        let rec = graph.recs[s as usize];
        let lo = rec.start as usize + if f == 0 { 0 } else { rec.end[f - 1] as usize };
        let hi = rec.start as usize + rec.end[f] as usize;
        (lo..hi).any(|l| {
            let (a, b) = graph.portals[l].to_box(f);
            theirs.contains(&(graph.links[l] & !DEAD)) && (a.as_vec3() - 1e-3).cmple(q).all() && (b.as_vec3() + 1e-3).cmpge(q).all()
        })
    })
}

/// Eyes in open space in a scene, the slack box open too.
fn eyes_in(rock: &impl Fn(Vec3) -> f32, lo: Vec3, hi: Vec3, count: usize, seed: u64, slacks: &[f32]) -> Vec<(Vec3, f32)> {
    let mut r = rng(seed);
    let mut out = Vec::new();
    for k in 0..count * 50 {
        if out.len() == count {
            break;
        }
        let slack = slacks[k % slacks.len()];
        let e = lo + (hi - lo) * Vec3::new(r(), r(), r());
        if open(rock, e - slack, e + slack) {
            out.push((e, slack));
        }
    }
    out
}

/// Ground at 30, and a ridge to 110 over the face x = 122.
fn ridge(p: Vec3) -> f32 {
    if (110.0..134.0).contains(&p.x) { 110.0 - p.y } else { 30.0 - p.y }
}

/// Rock up to 100, a chamber at 20–40 and a shaft at (90, 90) from it to
/// the sky.
fn shaft(p: Vec3) -> f32 {
    let chamber = (Vec3::new(10.0, 20.0, 10.0) - p).max(p - Vec3::new(170.0, 40.0, 170.0)).max_element();
    let hole = Vec2::new(p.x - 90.0, p.z - 90.0).length() - 4.0;
    (100.0 - p.y).min(chamber).min(hole.max(30.0 - p.y))
}

/// A corridor along x with a hole to the right (+z) at x = 100, leading
/// to a room.
fn corridor(p: Vec3) -> f32 {
    let c = tube(p, Vec3::new(10.0, 30.0, 30.0), Vec3::new(170.0, 30.0, 30.0)) - 3.0;
    let side = tube(p, Vec3::new(100.0, 30.0, 30.0), Vec3::new(100.0, 30.0, 130.0)) - 3.0;
    let room = (Vec3::new(60.0, 15.0, 125.0) - p).max(p - Vec3::new(170.0, 50.0, 170.0)).max_element();
    c.min(side).min(room)
}

/// The level-0 scenes: a ridge across a face between valleys, a cave with a
/// shaft to the sky, a corridor with a hole to the right, and noise (thin
/// tunnels that pinch diagonally, rooms, ground over thick tunnels).
fn level0_scenes(brk: Break, quick: bool) -> (usize, usize, Vec<String>) {
    let (lo, hi) = (IVec3::ZERO, IVec3::new(3, 2, 3));
    let (split, leaves) = flat(lo, hi);
    let tree = Tree { split: &split, leaves: &leaves };
    let mut r = rng(91);
    let extent = (hi * 60).as_vec3();
    let mut total = (0, 0, Vec::new());
    let mut run = |rock: &dyn Fn(Vec3) -> f32, eyes: Vec<(Vec3, f32)>| {
        let scene = Scene::new(lo, hi, &rock);
        let (c, x, b) = hidden_is_hidden(&scene, &tree, &eyes, brk);
        total.0 += c;
        total.1 += x;
        total.2.extend(b);
    };
    run(&ridge as &dyn Fn(Vec3) -> f32, vec![(Vec3::new(40.0, 70.0, 30.0), 0.25), (Vec3::new(40.0, 70.0, 95.0), 2.0), (Vec3::new(30.0, 40.0, 150.0), 0.25)]);
    run(&shaft as &dyn Fn(Vec3) -> f32, vec![(Vec3::new(90.0, 30.0, 90.0), 0.25), (Vec3::new(40.0, 30.0, 140.0), 0.25), (Vec3::new(120.0, 25.0, 60.0), 2.0)]);
    run(&corridor as &dyn Fn(Vec3) -> f32, vec![(Vec3::new(20.0, 30.0, 30.0), 0.25), (Vec3::new(40.0, 31.0, 29.0), 1.0), (Vec3::new(150.0, 30.0, 30.0), 0.25)]);
    if quick {
        return total;
    }
    for kind in 0..3 {
        let tubes: Vec<(Vec3, Vec3, f32)> = (0..40).map(|_| (Vec3::new(r(), r(), r()) * extent, Vec3::new(r(), r(), r()) * extent, if kind == 0 { 0.6 + 0.6 * r() } else { 2.0 + 3.0 * r() })).collect();
        let balls: Vec<(Vec3, f32)> = (0..25).map(|_| (Vec3::new(r(), r(), r()) * extent, r() * 8.0 + 3.0)).collect();
        let rock = move |p: Vec3| {
            let t = tubes.iter().map(|(a, b, r)| tube(p, *a, *b) - r).fold(f32::INFINITY, f32::min);
            let b = balls.iter().map(|(c, r)| p.distance(*c) - r).fold(f32::INFINITY, f32::min);
            match kind {
                0 => t.min(b).min(95.0 - p.y),
                1 => t.min(70.0 + 20.0 * (p.x * 0.03).sin() * (p.z * 0.02).cos() - p.y),
                _ => t.min(b),
            }
        };
        let eyes = eyes_in(&rock, Vec3::splat(10.0), extent - 10.0, 8, 100 + kind, &[0.25, 0.25, 1.5]);
        run(&rock, eyes);
    }
    total
}

#[test]
fn hidden_parts_and_pieces_are_out_of_sight() {
    let (checked, crossings, bad) = level0_scenes(Break::None, false);
    println!("{checked} triangles checked, {crossings} crossings");
    assert!(bad.is_empty(), "{} failures: {:#?}", bad.len(), &bad[..bad.len().min(8)]);
    assert!(checked > 1000 && crossings > 500, "{checked} triangles, {crossings} crossings checked: the test proves little");
}

/// The ridge, the shaft and the corridor: the sight walk hides what the
/// walk can't.
#[test]
fn the_sight_walk_hides_over_ridges_out_of_shafts_and_round_corners() {
    let (lo, hi) = (IVec3::ZERO, IVec3::new(3, 2, 3));
    let (split, leaves) = flat(lo, hi);
    let tree = Tree { split: &split, leaves: &leaves };
    let count = |rock: &dyn Fn(Vec3) -> f32, eye: Vec3| {
        let scene = Scene::new(lo, hi, &rock);
        let culled = Culled::of(&scene);
        let g = SpaceGraph::new(&tree, &culled.data);
        let start = culled.start(&tree, eye);
        let walk = g.cave_walk(eye, start).unwrap();
        let sight = g.sight_walk(eye, EyeBox::new(eye, 0.25), start).unwrap();
        let hidden = |seen: &dyn Fn(NodeKey, &[u16]) -> bool| culled.samples.iter().filter(|(k, (_, m))| !m.is_empty() && !seen(**k, m)).map(|(k, _)| *k).collect::<HashSet<NodeKey>>();
        (hidden(&|k, m| g.sees_any(&walk, k, m)), hidden(&|k, m| sight.sees(&g, k, m, culled.data[&k].bounds)))
    };
    let (walk, sight) = count(&ridge, Vec3::new(40.0, 70.0, 30.0));
    let valley = NodeKey { level: 0, index: IVec3::new(2, 0, 0) };
    assert!(!walk.contains(&valley) && sight.contains(&valley), "ridge: walk {walk:?}, sight {sight:?}");
    let (walk, sight) = count(&shaft, Vec3::new(90.0, 30.0, 90.0));
    let surface = NodeKey { level: 0, index: IVec3::new(0, 1, 0) };
    assert!(!walk.contains(&surface) && sight.contains(&surface), "shaft: walk {walk:?}, sight {sight:?}");
    let (walk, sight) = count(&corridor, Vec3::new(20.0, 30.0, 30.0));
    let room = NodeKey { level: 0, index: IVec3::new(2, 0, 2) };
    assert!(!walk.contains(&room) && sight.contains(&room), "corridor: walk {walk:?}, sight {sight:?}");
}

// ---------------------------------------------------------------- walks

/// With every direction let through (an eye box bigger than the world),
/// the sight walk enters exactly what the graph walk enters on one level,
/// and at least that across levels (routes merge their exits there).
#[test]
fn with_every_direction_it_is_the_walk() {
    let mut r = rng(12);
    // One level, noise.
    let (split, leaves) = flat(IVec3::ZERO, IVec3::new(3, 2, 3));
    let tree = Tree { split: &split, leaves: &leaves };
    let blobs: Vec<(Vec3, f32)> = (0..400).map(|_| (Vec3::new(r() * 180.0, r() * 120.0, r() * 180.0), 1.0 + r() * 5.0)).collect();
    let rock = |p: Vec3| -blobs.iter().map(|(c, r)| r - p.distance(*c)).fold(f32::NEG_INFINITY, f32::max).max(1.5 - (p.y - 60.0).abs());
    let scene = Scene::new(IVec3::ZERO, IVec3::new(3, 2, 3), &rock);
    let culled = Culled::of(&scene);
    // Eyes everywhere lie on both sides of every face: the directions
    // are kept all the same here, as the walk from one eye keeps them.
    let mut g = SpaceGraph::breaking(Break::BothSides);
    g.update(&tree, &culled.data);
    for _ in 0..30 {
        let eye = Vec3::new(r() * 172.0 + 4.0, r() * 112.0 + 4.0, r() * 172.0 + 4.0);
        let start = culled.start(&tree, eye);
        let want = g.to_reached(&g.cave_walk(eye, start).unwrap());
        let got = g.sight_walk(eye, EyeBox::new(eye, 1e7), start).unwrap();
        let got = g.to_reached(&got.reach);
        assert_eq!(got.spaces, want.spaces, "eye {eye}");
        assert_eq!(got.nodes, want.nodes, "eye {eye}");
    }
    // Mixed levels.
    let (split, leaves) = mixed_tree();
    let tree = Tree { split: &split, leaves: &leaves };
    let extent = Vec3::new(480.0, 240.0, 240.0);
    let tubes: Vec<(Vec3, Vec3, f32)> = (0..24).map(|_| (Vec3::new(r(), r(), r()) * extent, Vec3::new(r(), r(), r()) * extent, 1.0 + 4.0 * r())).collect();
    let rock = |p: Vec3| tubes.iter().map(|(a, b, r)| tube(p, *a, *b) - r).fold(f32::INFINITY, f32::min).min(150.0 + 25.0 * (p.x * 0.02).sin() * (p.z * 0.03).cos() - p.y);
    let (data, samples) = crate::packed::tests::mixed_scene(&rock, &leaves);
    let mut g = SpaceGraph::breaking(Break::BothSides);
    g.update(&tree, &data);
    let mut more = 0;
    for _ in 0..40 {
        let eye = Vec3::new(r(), r(), r()) * (extent - 8.0) + 4.0;
        let home = tree.leaf_at(eye.floor().as_ivec3()).unwrap();
        let start = samples.get(&home).and_then(|s| s.space_at(((eye.floor().as_ivec3() - home.min()) / home.step()).as_uvec3()));
        let want = g.to_reached(&g.cave_walk(eye, start).unwrap());
        let got = g.to_reached(&g.sight_walk(eye, EyeBox::new(eye, 1e7), start).unwrap().reach);
        assert!(want.spaces.is_subset(&got.spaces) && want.nodes.is_subset(&got.nodes), "eye {eye}");
        more += got.spaces.len() - want.spaces.len();
    }
    println!("across levels, merged exits entered {more} more spaces");
}

/// Leaves `lo..hi` of level 0 with the level-1 leaves `merged` in place of
/// their children.
fn tree_with(lo: IVec3, hi: IVec3, merged: &[NodeKey]) -> (HashSet<NodeKey>, HashSet<NodeKey>) {
    let (mut split, mut leaves) = flat(lo, hi);
    for &p in merged {
        let inside = |k: &NodeKey| k.level < p.level && ancestor(*k, p.level) == p;
        leaves.retain(|k| !inside(k));
        split.retain(|k| !inside(k) && *k != p);
        leaves.insert(p);
    }
    (split, leaves)
}

/// Brute force across levels (gaps of one and two, patches closing the
/// seams): every ground triangle of a node the sight walk hides and the
/// walk doesn't is behind another from every corner of the eye box.
#[test]
fn across_levels_it_hides_nothing_in_sight() {
    let (split, leaves) = mixed_tree();
    let tree = Tree { split: &split, leaves: &leaves };
    let mut r = rng(44);
    let extent = Vec3::new(480.0, 240.0, 240.0);
    let (mut checked, mut bad) = (0, Vec::new());
    for kind in 0..2 {
        let tubes: Vec<(Vec3, Vec3, f32)> = (0..30).map(|_| (Vec3::new(r(), r(), r()) * extent, Vec3::new(r(), r(), r()) * extent, 3.0 + 4.0 * r())).collect();
        let rock = move |p: Vec3| {
            let t = tubes.iter().map(|(a, b, r)| tube(p, *a, *b) - r).fold(f32::INFINITY, f32::min);
            if kind == 0 { t.min(130.0 + 30.0 * (p.x * 0.02).sin() * (p.z * 0.03).cos() - p.y) } else { t }
        };
        let scene = Scene::of_leaves(leaves.iter().copied(), &rock, true);
        let culled = Culled::dug(&scene);
        let g = SpaceGraph::new(&tree, &culled.data);
        let node_of: HashMap<NodeKey, u32> = scene.nodes.iter().enumerate().map(|(i, (k, _))| (*k, i as u32)).collect();
        let eyes: Vec<(Vec3, f32)> = eyes_in(&rock, Vec3::splat(10.0), extent - 10.0, 400, 300 + kind, &[0.25, 1.0]).into_iter().filter(|(e, _)| tree.leaf_at(e.floor().as_ivec3()).is_some_and(|k| k.level == 0)).take(10).collect();
        for (eye, slack) in eyes {
            let start = culled.start(&tree, eye);
            let walk = g.cave_walk(eye, start).unwrap();
            let eyes = EyeBox::new(eye, slack);
            let sight = g.sight_walk_out(eye, eyes, start, culled.exits(&tree, eye, &eyes).as_ref()).unwrap();
            for (k, (_, meshed)) in &culled.samples {
                if sight.sees(&g, *k, meshed, culled.data[k].bounds) || !g.sees_any(&walk, *k, meshed) {
                    continue;
                }
                for (i, t) in scene.triangles.iter().enumerate() {
                    if scene.owner[i] != (node_of[k], false) || i % 3 != 0 {
                        continue;
                    }
                    checked += 1;
                    let centre = (t[0] + t[1] + t[2]) / 3.0;
                    for e in eyes_of(eye, slack) {
                        if !scene.blocked(e, centre, i as u32) {
                            bad.push(format!("{k:?} hidden, its triangle at {centre} in sight from {e}"));
                        }
                    }
                }
            }
        }
    }
    println!("{checked} triangles checked");
    assert!(bad.is_empty(), "{} failures: {:#?}", bad.len(), &bad[..bad.len().min(8)]);
    assert!(checked > 300, "{checked} triangles checked: the test proves little");
}

/// Two routes into one space: a straight tube along +x and one climbing at
/// a slope of ½, both into a chamber in a level-1 leaf; the climbing one
/// goes on to the target. Its route is a leaf longer, so it arrives after
/// the chamber was walked with the first route's cone: the chamber must
/// take the hull and be walked again. Failures, and the requeues.
fn two_routes(brk: Break) -> (Vec<String>, usize) {
    let c = NodeKey { level: 1, index: IVec3::new(1, 0, 0) };
    let (split, leaves) = tree_with(IVec3::ZERO, IVec3::new(6, 3, 2), &[c]);
    let tree = Tree { split: &split, leaves: &leaves };
    let eye = Vec3::new(30.0, 20.0, 30.0);
    let end = Vec3::new(270.0, 140.0, 30.0);
    let rock = |p: Vec3| {
        let a = tube(p, eye, Vec3::new(170.0, 20.0, 30.0)) - 4.0;
        let b = tube(p, eye, end) - 4.0;
        let chamber = tube(p, Vec3::new(150.0, 20.0, 30.0), Vec3::new(150.0, 85.0, 30.0)) - 6.0;
        a.min(b).min(chamber)
    };
    let mut graph = SpaceGraph::breaking(brk);
    let scene = Scene::of_leaves(leaves.iter().copied(), &rock, true);
    let culled = Culled::of(&scene);
    graph.update(&tree, &culled.data);
    let target = NodeKey { level: 0, index: IVec3::new(4, 2, 0) };
    let mut bad = Vec::new();
    // The target is in sight: a triangle of it no other hides.
    let n = scene.nodes.iter().position(|(k, _)| *k == target).unwrap() as u32;
    let in_sight = scene.triangles.iter().enumerate().any(|(i, t)| scene.owner[i] == (n, false) && !scene.blocked(eye, (t[0] + t[1] + t[2]) / 3.0, i as u32));
    assert!(in_sight, "the scene is wrong: the target is out of sight");
    let sight = graph.sight_walk(eye, EyeBox::new(eye, 0.25), culled.start(&tree, eye)).unwrap();
    if !sight.sees(&graph, target, &culled.samples[&target].1, culled.data[&target].bounds) {
        bad.push("the target is hidden".into());
    }
    (bad, sight.stats.requeued)
}

#[test]
fn a_space_reached_twice_takes_both_routes() {
    let (bad, requeued) = two_routes(Break::None);
    assert!(bad.is_empty(), "{bad:?}");
    assert!(requeued > 0, "no space walked again: the test proves little");
}

/// Each portal is the rectangle of the AND of its two spaces' face masks,
/// worked out here square by square on the coarser leaf's cells, on one
/// level and across levels (gaps 1 and 2).
fn portals_exact(brk: Break) -> Vec<String> {
    let mut r = rng(17);
    let (split, leaves) = mixed_tree();
    let tree = Tree { split: &split, leaves: &leaves };
    let extent = Vec3::new(480.0, 240.0, 240.0);
    let tubes: Vec<(Vec3, Vec3, f32)> = (0..80).map(|_| (Vec3::new(r(), r(), r()) * extent, Vec3::new(r(), r(), r()) * extent, 1.0 + 4.0 * r())).collect();
    let rock = |p: Vec3| tubes.iter().map(|(a, b, r)| tube(p, *a, *b) - r).fold(f32::INFINITY, f32::min).min(150.0 + 25.0 * (p.x * 0.02).sin() * (p.z * 0.03).cos() - p.y);
    let (data, _) = crate::packed::tests::mixed_scene(&rock, &leaves);
    let mut graph = SpaceGraph::breaking(brk);
    graph.update(&tree, &data);
    let dense = dense_spaces(&data);
    let open: std::sync::Arc<[Space]> = std::sync::Arc::from(vec![Space::ALL]);
    let spaces = |k: &NodeKey| dense.get(k).cloned().unwrap_or_else(|| open.clone());
    // Space id to (leaf, index).
    let mut of_id: HashMap<u32, (NodeKey, usize)> = HashMap::default();
    for (&k, &i) in &graph.index {
        for s in 0..graph.slot_count(i) {
            of_id.insert(graph.slot_first(i) + s, (k, s as usize));
        }
    }
    let mut bad = Vec::new();
    let (mut checked, mut across) = (0, 0);
    for (&k, &i) in &graph.index {
        for s in 0..graph.slot_count(i) {
            let id = graph.slot_first(i) + s;
            let rec = graph.recs[id as usize];
            for f in 0..FACES {
                let lo = rec.start as usize + if f == 0 { 0 } else { rec.end[f - 1] as usize };
                let hi = rec.start as usize + rec.end[f] as usize;
                for l in lo..hi {
                    let (m, t) = of_id[&(graph.links[l] & !DEAD)];
                    let frame = if m.level > k.level { m } else { k };
                    let (u, v) = face_axes(f);
                    // Each side's squares on the frame's cells.
                    let cells = |key: NodeKey, face: &[u64; CELLS]| {
                        let mut out: HashSet<(i32, i32)> = HashSet::default();
                        for (row, &bits) in face.iter().enumerate() {
                            for j in 0..CELLS {
                                if bits >> j & 1 != 0 {
                                    let cu = (key.min()[u] + j as i32 * key.step() - frame.min()[u]).div_euclid(frame.step());
                                    let cv = (key.min()[v] + row as i32 * key.step() - frame.min()[v]).div_euclid(frame.step());
                                    out.insert((cu, cv));
                                }
                            }
                        }
                        out
                    };
                    let ours = cells(k, &spaces(&k)[s as usize].faces[f]);
                    let theirs = cells(m, &spaces(&m)[t].faces[crate::occlusion::opposite(f)]);
                    let and: Vec<(i32, i32)> = ours.intersection(&theirs).copied().collect();
                    if and.is_empty() {
                        bad.push(format!("{k:?} {s} face {f} → {m:?} {t}: linked, but they don't meet"));
                        continue;
                    }
                    let (u0, u1) = (and.iter().map(|a| a.0).min().unwrap(), and.iter().map(|a| a.0).max().unwrap());
                    let (v0, v1) = (and.iter().map(|a| a.1).min().unwrap(), and.iter().map(|a| a.1).max().unwrap());
                    let (fm, st) = (frame.min(), frame.step());
                    let want = Portal { plane: if f % 2 == 0 { k.min()[f / 2] } else { k.max()[f / 2] }, u: [fm[u] + u0 * st, fm[u] + (u1 + 1) * st], v: [fm[v] + v0 * st, fm[v] + (v1 + 1) * st] };
                    checked += 1;
                    across += (m.level != k.level) as usize;
                    if graph.portals[l] != want {
                        bad.push(format!("{k:?} {s} face {f} → {m:?} {t}: portal {:?}, the AND's rectangle {want:?}", graph.portals[l]));
                    }
                }
            }
        }
    }
    assert!(checked > 250 && across > 30, "{checked} portals checked, {across} across levels: the test proves little");
    bad
}

#[test]
fn portals_are_the_rectangles_of_the_and() {
    let bad = portals_exact(Break::None);
    assert!(bad.is_empty(), "{} failures: {:#?}", bad.len(), &bad[..bad.len().min(8)]);
}

/// A hole dug from the ground into a cave: from its foot the cave goes
/// aside, on, and back in line with the eye before it drops into the chunk
/// below. One space with the air, and its last drop lies where the eye looks,
/// so the walk draws what is below; but no line turns twice.
#[test]
fn a_hole_dug_into_a_cave_shows_only_what_lies_ahead() {
    let (lo, hi) = (IVec3::ZERO, IVec3::new(4, 2, 2));
    let (split, leaves) = flat(lo, hi);
    let tree = Tree { split: &split, leaves: &leaves };
    let way = [Vec3::new(135.0, 100.0, 30.0), Vec3::new(135.0, 76.0, 30.0), Vec3::new(135.0, 76.0, 50.0), Vec3::new(165.0, 76.0, 50.0), Vec3::new(165.0, 76.0, 30.0), Vec3::new(165.0, 25.0, 30.0)];
    let rock = |p: Vec3| way.windows(2).map(|w| tube(p, w[0], w[1]) - 4.0).fold(90.0 - p.y, f32::min);
    let eye = Vec3::new(110.0, 100.0, 30.0);
    let scene = Scene::new(lo, hi, &rock);
    let under = NodeKey { level: 0, index: IVec3::new(2, 0, 0) };
    let sees = |culled: &Culled| {
        let g = SpaceGraph::new(&tree, &culled.data);
        let eyes = EyeBox::new(eye, 0.25);
        let sight = g.sight_walk_out(eye, eyes, culled.start(&tree, eye), culled.exits(&tree, eye, &eyes).as_ref()).unwrap();
        (sight.sees(&g, under, &culled.samples[&under].1, culled.data[&under].bounds), sight.stats.inside)
    };
    assert_eq!(sees(&Culled::of(&scene)), (true, 0), "without the insides the chunk below is drawn: the scene proves nothing");
    let (seen, inside) = sees(&Culled::dug(&scene));
    assert!(!seen && inside > 0, "drawn: {seen}, {inside} insides followed");
}

/// Eyes on both sides of a face: one of them looks back across it. Air goes
/// from the eye's leaf +x into the next, up, and back âˆ’x over the first's
/// solid ceiling. An eye a step into the next leaf sees up into that.
fn looking_back(brk: Break) -> bool {
    let (lo, hi) = (IVec3::ZERO, IVec3::new(2, 2, 1));
    let (split, leaves) = flat(lo, hi);
    let tree = Tree { split: &split, leaves: &leaves };
    // A hall over the plane x = 62, its ceiling open to one side only.
    let rock = |p: Vec3| {
        let low = (Vec3::new(40.0, 30.0, 20.0) - p).max(p - Vec3::new(80.0, 45.0, 40.0)).max_element();
        let up = (Vec3::new(64.0, 40.0, 20.0) - p).max(p - Vec3::new(80.0, 90.0, 40.0)).max_element();
        let back = (Vec3::new(20.0, 55.0, 20.0) - p).max(p - Vec3::new(80.0, 90.0, 40.0)).max_element();
        low.min(up).min(back)
    };
    let scene = Scene::new(lo, hi, &rock);
    let culled = Culled::of(&scene);
    let mut g = SpaceGraph::breaking(brk);
    g.update(&tree, &culled.data);
    let (eye, slack) = (Vec3::new(58.0, 34.0, 30.0), 10.0);
    let over = NodeKey { level: 0, index: IVec3::new(0, 1, 0) };
    // It is in sight from the box's far side.
    let n = scene.nodes.iter().position(|(k, _)| *k == over).unwrap() as u32;
    let from = Vec3::new(eye.x + slack, eye.y, eye.z);
    assert!(scene.triangles.iter().enumerate().any(|(i, t)| scene.owner[i] == (n, false) && !scene.blocked(from, (t[0] + t[1] + t[2]) / 3.0, i as u32)), "the scene is wrong: nothing over the ceiling is in sight");
    let sight = g.sight_walk(eye, EyeBox::new(eye, slack), culled.start(&tree, eye)).unwrap();
    sight.sees(&g, over, &culled.samples[&over].1, culled.data[&over].bounds)
}

#[test]
fn eyes_past_a_face_may_look_back() {
    assert!(looking_back(Break::None));
}

/// Each rule broken on purpose is caught by a test above.
#[test]
fn each_broken_rule_is_caught() {
    assert!(!looking_back(Break::BothSides), "a direction taken for eyes on both sides went unnoticed");
    assert!(!two_routes(Break::Intersect).0.is_empty(), "intersecting routes went unnoticed");
    assert!(!two_routes(Break::NoRequeue).0.is_empty(), "dropping the requeue went unnoticed");
    assert!(!arcs_hold(-2).is_empty(), "rounding inward went unnoticed");
    assert!(!portals_exact(Break::OneSide).is_empty(), "portals from one side went unnoticed");
}

/// The census counts patches and areas: two squares apart are two patches.
#[test]
fn the_census_counts_patches() {
    let mut c = crate::graph::PortalCensus::default();
    let mut and = [0u64; CELLS];
    and[3] = 0b1001;
    c.add(&and, 0, CELLS, [0, 3, 3, 3]);
    and[4] = 0b0110;
    c.add(&and, 0, CELLS, [0, 3, 3, 4]);
    assert_eq!((c.links, c.several, c.and_area, c.rect_area, c.patch_rect_area), (2, 1, 6, 12, 2 + 8));
}

