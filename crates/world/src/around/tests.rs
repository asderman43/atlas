use super::*;
use crate::{generator::WorldGen, terrain::CHUNK};
use atlas_mesh::{sky::Sky as Built, Masks};
use atlas_voxel::{Material, Sample, VoxelBuffer};
use std::sync::Arc;

/// The samples of a chunk of a world that is rock where `rock` says.
fn masks(key: NodeKey, rock: impl Fn(IVec3) -> bool) -> Masks {
    let o = key.sample_origin();
    Masks::of_buffer(&VoxelBuffer::from_fn(CHUNK, |x, y, z| {
        if rock(o + IVec3::new(x as i32, y as i32, z as i32) * key.step()) { Sample::new(255, Material::Stone) } else { Sample::AIR }
    }))
}

fn shape(key: NodeKey, rock: impl Fn(IVec3) -> bool, open_top: bool) -> Shape {
    let masks = masks(key, rock);
    Shape::of(&masks, &Built::losing(&masks, open_top, loss(key.level)), loss(key.level))
}

fn level(level: u8, x: i32, y: i32, z: i32) -> NodeKey {
    NodeKey { level, index: IVec3::new(x, y, z) }
}

/// Ground up to y 100 (chunks from 62 to 121 hold it), a shaft in it, and a slab in the sky.
fn world(p: IVec3) -> bool {
    let shaft = (p.x - 95).abs() < 4 && (p.z - 90).abs() < 4 && p.y > 20;
    let slab = (200..204).contains(&p.y) && (100..140).contains(&p.x) && p.z < 100;
    p.y <= 100 && !shaft || slab
}

/// The columns of the region with open sky are those with nothing above, whichever levels the
/// chunks over it have, and however high the rock is.
#[test]
fn columns_have_the_sky_unless_something_lies_over_them() {
    // A flat world without a known chunk under it: no tile is prepared, so no ground.
    let ground = Ground::default();
    for (own, over) in [(level(0, 1, 0, 1), 0), (level(0, 1, 0, 1), 1), (level(1, 0, 0, 0), 0), (level(1, 0, 0, 0), 1)] {
        let mut known = Known::default();
        let n = 6 >> over;
        for i in 0..n * n * n {
            let key = level(over, i % n - 1, i / n % n, i / n / n - 1);
            known.insert(key, What::Shape(Arc::new(shape(key, world, true))));
        }
        known.insert(own, What::Shape(Arc::new(shape(own, world, true))));
        let around = Around::of(own, &known, &ground, u64::MAX);
        let (o, step) = (own.sample_origin(), own.step());
        for z in 0..SIDE as i32 {
            for x in 0..SIDE as i32 {
                let p = o + (IVec3::new(x, SIDE as i32, z) - REACH) * step;
                // A coarser chunk has every second sample.
                let at = |y: i32| if over == 1 { IVec3::new(p.x & !1, y & !1, p.z & !1) } else { IVec3::new(p.x, y, p.z) };
                let covered = (p.y - step + 1..300).any(|y| world(at(y)));
                let sky = around.sky[(x / 32 + 3 * z) as usize] >> (x % 32) & 1 == 1;
                assert_eq!(sky, !covered, "{own:?} under level {over}: column {} {}", p.x, p.z);
            }
        }
        assert!(around.saw.len() > 3 && around.saw.iter().all(|s| known.get(s.0).unwrap().hash() == s.1));
    }
}

/// What costs nothing: open land. What has to be asked: a hole that goes on over the border.
#[test]
fn open_land_takes_no_light_and_a_tunnel_does() {
    let key = level(0, 1, 1, 1);
    let hills = |p: IVec3| p.y <= 90 + (p.x / 7) % 5;
    let open = shape(key, hills, true);
    assert_eq!(open.takes, 0);
    // From x 80 over the border at 122.
    let tunnel = |p: IVec3| hills(p) && !(p.x > 80 && (p.y - 75).abs() < 3 && (p.z - 90).abs() < 3);
    let shape_ = shape(key, tunnel, true);
    let beyond = 1u64 << (3 + 4 + 16);
    assert!(shape_.takes & beyond != 0 && shape_.takes & 1 == 0, "{:064b}", shape_.takes);

    let ground = Ground::default();
    let mut known = Known::default();
    let next = level(0, 2, 1, 1);
    let ask = |known: &mut Known| comes_in(key, &shape_, known, &ground).0;
    known.insert(key, What::Shape(Arc::new(shape_.clone())));
    for x in 0..3 {
        // All rock round the ends of the hills, whose dents are lit from the next.
        known.insert(level(0, x, 1, 0), What::Shape(Arc::new(shape(level(0, x, 1, 0), tunnel, true))));
        known.insert(level(0, x, 1, 2), What::Shape(Arc::new(shape(level(0, x, 1, 2), tunnel, true))));
    }
    known.insert(level(0, 0, 1, 1), What::Shape(Arc::new(shape(level(0, 0, 1, 1), tunnel, true))));
    known.insert(next, What::All(true));
    assert_eq!(ask(&mut known), None, "all rock");
    // The tunnel goes on in the dark, then with a pit into it.
    known.insert(next, What::Shape(Arc::new(shape(next, tunnel, true))));
    assert_eq!(ask(&mut known), None, "no sky in it");
    let pit = |p: IVec3| tunnel(p) && !((p.x - 130).abs() < 4 && (p.z - 90).abs() < 4 && p.y > 70);
    assert!(known.insert(next, What::Shape(Arc::new(shape(next, pit, true)))), "news");
    let first = ask(&mut known);
    assert!(first.is_some(), "a pit");
    assert!(!known.insert(next, What::Shape(Arc::new(shape(next, pit, true)))), "the same again");
    known.insert(level(0, 2, 2, 1), What::Shape(Arc::new(shape(level(0, 2, 2, 1), |p| p.y == 140, true))));
    assert_eq!(ask(&mut known), first, "nothing else came to where it comes from");
    let wide = |p: IVec3| pit(p) && !((p.x - 128).abs() < 5 && (p.z - 90).abs() < 5 && p.y > 74);
    known.insert(next, What::Shape(Arc::new(shape(next, wide, true))));
    assert_ne!(ask(&mut known), first, "a wider pit");
    known.remove(next);
    assert_ne!(ask(&mut known), None, "nothing known there, nor any ground");
}

/// A build takes a chunk's open top for open sky; a slab over it says otherwise.
#[test]
fn a_cover_makes_a_chunk_other_than_it_was_built() {
    let ground = Ground::default();
    let (key, over) = (level(0, 1, 1, 1), level(0, 1, 3, 1));
    let land = |p: IVec3| p.y <= 90;
    let of = |top| shape(key, land, top);
    let mut known = Known::default();
    assert!(as_built(key, &of(true), &known, &ground) && !as_built(key, &of(false), &known, &ground));
    known.insert(over, What::Shape(Arc::new(shape(over, |p| p.y == 200 && p.x < 80, true))));
    assert!(!as_built(key, &of(true), &known, &ground) && !as_built(key, &of(false), &known, &ground));
}

/// The ground between the lattice's columns is near the generator's, and one for all levels' chunks.
#[test]
fn the_ground_is_nearly_the_generators() {
    let (gen, ground) = (WorldGen::default(), Ground::default());
    let mut far = 0;
    for key in [level(0, 3, 0, -2), level(1, -4, 0, 5)] {
        assert_eq!(ground.heights(key).highest(), i16::MIN as i32 / 16, "nobody asked for it");
        let heights = ground.prepare(&gen, key);
        assert_eq!(ground.heights(key).of, heights.of);
        for i in 0..400 {
            let p = key.sample_origin().xz() + (IVec2::new(i % 20, i / 20) * 5 - 16) * key.step();
            let want = gen.shape(p.x as f32, p.y as f32).height;
            let y = |h: f32| IVec3::new(p.x, h.floor() as i32, p.y);
            far += (!heights.solid(y(want - 2.0)) || heights.solid(y(want + 3.0))) as i32;
        }
    }
    assert!(far < 20, "{far} of 800 columns are off by more than 2");
}

/// What a chunk costs on the frame's thread: `cargo test --release -p atlas-world around -- --ignored --nocapture`.
#[test]
#[ignore = "a timing"]
fn asking_timed() {
    let (gen, cache) = (WorldGen::default(), crate::lod::BoundsCache::default());
    let mut known = Known::default();
    let keys: Vec<NodeKey> = (0..200).map(|i| level(0, 9 + i % 8, i / 8 % 5 - 2, i / 40)).collect();
    let ms = |t: std::time::Instant| t.elapsed().as_secs_f64() * 1000.0;
    let mut built = Vec::new();
    let mut making = 0.0;
    for key in keys {
        let Some(buffer) = crate::lod::node_buffer(key, &gen, &Default::default(), &cache) else { continue };
        let masks = Masks::of_buffer(&buffer);
        let sky = Built::of(&masks, key.index.y >= 0);
        cache.ground().prepare(&gen, key);
        let t = std::time::Instant::now();
        let shape = Arc::new(Shape::of(&masks, &sky, 1));
        making += ms(t);
        known.insert(key, What::Shape(shape.clone()));
        built.push((key, shape));
    }
    let n = built.len() as f64 * 10.0;
    let time = |what: &str, f: &mut dyn FnMut(NodeKey, &Shape)| {
        let t = std::time::Instant::now();
        (0..10).for_each(|_| built.iter().for_each(|(k, s)| f(*k, s)));
        eprintln!("{what}: {:.1} us", ms(t) * 1000.0 / n);
    };
    eprintln!("{} chunks, {:.1} us each to make a shape", built.len(), making * 1000.0 / n * 10.0);
    time("heights", &mut |k, _| _ = std::hint::black_box(cache.ground().heights(k)));
    time("as built", &mut |k, s| _ = std::hint::black_box(as_built(k, s, &known, cache.ground())));
    time("around", &mut |k, s| _ = std::hint::black_box(Around::of(k, &known, cache.ground(), s.takes)));
    let mut again = Known::default();
    built.iter().for_each(|(k, s)| _ = again.insert(*k, What::Shape(s.clone())));
    let t = std::time::Instant::now();
    let lit = built.iter().filter(|(k, s)| comes_in(*k, s, &mut again, cache.ground()).0.is_some()).count();
    eprintln!("comes in, first: {:.1} us, into {lit}", ms(t) * 10_000.0 / n);
    time("comes in, again", &mut |k, s| _ = std::hint::black_box(comes_in(k, s, &mut again, cache.ground())));
}
