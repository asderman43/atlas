use super::*;
use crate::land::rim::shade;
use atlas_mesh::Masks;
use atlas_voxel::{Material, Sample, VoxelBuffer};

const SUN: IVec3 = IVec3::new(-1, 1, 1);

/// Ground with caves at y 60, and slabs, balls and pillars in the air.
fn world(p: IVec3) -> bool {
    let ball = |c: [i32; 3], r: i32| (p - IVec3::from(c)).length_squared() < r * r;
    let slab = (90..94).contains(&p.y) && (40..75).contains(&p.x) && (30..90).contains(&p.z);
    let ground = p.y <= 60 + (p.x * 3 + p.z * 5).rem_euclid(17) / 6 && !ball([64, 56, 70], 9);
    ground || slab || ball([30, 118, 118], 10) || ball([118, 75, 20], 7) || ball([20, 70, 100], 6) || (p.x - 58).abs() < 3 && (p.z - 125).abs() < 3 && p.y < 150
}

fn rim(key: NodeKey, rock: impl Fn(IVec3) -> bool) -> (Masks, Arc<Rim>) {
    let o = key.sample_origin();
    let masks = Masks::of_buffer(&VoxelBuffer::from_fn(CHUNK, |x, y, z| {
        if rock(o + IVec3::new(x as i32, y as i32, z as i32) * key.step()) { Sample::new(255, Material::Stone) } else { Sample::AIR }
    }));
    // Land that shades nothing.
    let rim = Rim::of(&masks, &[-1000.0; 61 * 61], o.y, key.step());
    (masks, Arc::new(rim))
}

fn keys(level: u8, n: i32) -> Vec<NodeKey> {
    (0..n * n * n).map(|i| NodeKey { level, index: IVec3::new(i % n, i / n % n, i / n / n) }).collect()
}

/// Whether the ray from sample `q` of a chunk meets rock past its buffer, a sample at a time, in one
/// of `known`; `None` if its own rock stops it before.
fn march(key: NodeKey, own: &Masks, known: &[NodeKey], q: IVec3) -> Option<bool> {
    let inside = |p: IVec3| p.cmpge(IVec3::ZERO).all() && p.cmplt(IVec3::splat(CHUNK as i32)).all();
    let mut p = q + SUN;
    while inside(p) {
        if own.row(p.y as usize, p.z as usize) >> p.x & 1 == 1 {
            return None;
        }
        p += SUN;
    }
    // A unit at a time, for level 0; from its apron on where that is of the other level.
    let from = key.sample_origin() + (p - SUN) * key.step();
    Some((-key.step()..=EDIT_REACH as i32).any(|k| {
        let at = from + SUN * k;
        [key.level, 1 - key.level].into_iter().filter(|l| k > 0 || *l != key.level).any(|level| {
            // The sample of that level on the line of its own that this one rounds down to.
            let step = 1 << level;
            let (a, b, x) = ((at.x + at.y).div_euclid(step), (at.x + at.z).div_euclid(step), at.x.div_euclid(step));
            let sample = |x: i32| IVec3::new(x, a - x, b - x) * step;
            let is_known = |level| known.contains(&NodeKey::holding(sample(x), level));
            is_known(level) && (level == key.level || !is_known(key.level)) && world(sample(x)) && !world(sample(x + 1))
        })
    }))
}

/// Every open sample beside rock has the shade a march finds.
fn check(key: NodeKey, known: &[NodeKey], rims: &Rims) -> usize {
    let (own, rim) = rim(key, world);
    let planes = rims.beyond(key, &rim);
    let dark = planes.map_or(vec![0; CHUNK * CHUNK], |p| shade(&p));
    let mut shaded = 0;
    let rock = |p: IVec3| own.row(p.y as usize, p.z as usize) >> p.x & 1 == 1;
    for q in (0..61 * 61 * 61).map(|i| IVec3::new(i % 61, i / 61 % 61, i / 61 / 61) + 2) {
        let near = || [IVec3::X, IVec3::Y, IVec3::Z].into_iter().any(|d| rock(q - d) || rock(q + d));
        if rock(q) || !near() {
            continue;
        }
        let Some(want) = march(key, &own, known, q) else { continue };
        let got = dark[q.y as usize + CHUNK * q.z as usize] >> q.x & 1 == 1;
        shaded += want as usize;
        assert_eq!(got, want, "{key:?} at {q}: shade, and as a march finds it");
    }
    shaded
}

#[test]
fn shade_from_other_chunks_is_as_a_march_through_them_finds_it() {
    for (level, least) in [(0, 1000), (1, 50)] {
        let known = keys(level, 3 - level as i32);
        let mut rims = Rims::default();
        known.iter().for_each(|k| _ = rims.insert(*k, rim(*k, world).1));
        let shaded: usize = known.iter().filter(|k| k.index.y < 2).map(|k| check(*k, &known, &rims)).sum();
        assert!(shaded > least, "level {level}: {shaded} samples in shade from elsewhere");
    }
}

#[test]
fn shade_crosses_from_one_level_to_the_other() {
    for (own, other) in [(0, 1), (1, 0)] {
        let key = NodeKey { level: own, index: if own == 0 { IVec3::new(1, 1, 0) } else { IVec3::ZERO } };
        // Those of the other level that don't lie over it.
        let known: Vec<NodeKey> = keys(other, 3).into_iter().filter(|k| !k.overlaps(key)).collect();
        let mut rims = Rims::default();
        rims.insert(key, rim(key, world).1);
        known.iter().for_each(|k| _ = rims.insert(*k, rim(*k, world).1));
        let known: Vec<NodeKey> = known.into_iter().chain([key]).collect();
        eprintln!("level {own}: {} samples in shade from level {other}", check(key, &known, &rims));
    }
}

#[test]
fn shade_is_the_same_in_whatever_order_chunks_come() {
    let all: Vec<(NodeKey, Arc<Rim>)> = keys(0, 3).into_iter().map(|k| (k, rim(k, world).1)).collect();
    let at = NodeKey { level: 0, index: IVec3::new(1, 0, 1) };
    let own = all.iter().find(|a| a.0 == at).unwrap().1.clone();
    let mut last = None;
    for turn in [1, 5, 26] {
        let mut rims = Rims::default();
        let mut now = None;
        for i in 0..27 {
            let (key, rim) = &all[(i * turn + turn) % 27];
            let news = rims.insert(*key, rim.clone());
            // What doesn't say it reaches the chunk doesn't change it.
            let then = rims.beyond(at, &own);
            assert!(then == now || news.iter().any(|b| reaches(*b, at)), "{key:?} changed it unsaid");
            now = then;
            assert!(rims.insert(*key, rim.clone()).is_empty(), "the same again is no news");
        }
        assert!(now.is_some() && last.is_none_or(|last| last == now));
        last = Some(now);
    }
}

#[test]
fn a_chunk_that_goes_changes_nothing_and_an_edited_one_does() {
    let mut rims = Rims::default();
    let own = NodeKey { level: 0, index: IVec3::new(1, 0, 1) };
    let known = keys(0, 3);
    known.iter().for_each(|k| _ = rims.insert(*k, rim(*k, world).1));
    let mine = rim(own, world).1;
    let before = rims.beyond(own, &mine);
    known.iter().for_each(|k| rims.gone(*k));
    assert_eq!(rims.beyond(own, &mine), before, "by those remembered");
    // The slab dug away: its chunks are built again.
    let dug = |p: IVec3| world(p) && !(p.y > 80 && p.y < 100);
    let mut told = false;
    for k in &known {
        told |= rims.insert(*k, rim(*k, dug).1).iter().any(|b| reaches(*b, own));
    }
    assert!(told && rims.beyond(own, &mine) != before);
    // Dug at while out of sight, all is open.
    known.iter().for_each(|k| rims.gone(*k));
    rims.edited(IVec3::splat(-10), IVec3::splat(200));
    assert_eq!((rims.beyond(own, &mine), rims.keys().count()), (None, 0));
}
