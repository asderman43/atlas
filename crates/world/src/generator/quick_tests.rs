//! The quick ways give what the plain ones give, bit for bit; and the noises read a row at a
//! time are as near as `fill` takes them to be.

use super::{fill::fill_on, rows::{Block, NEAR}, *};
use crate::{lanes::Eight, noise::perlin3};

/// Blocks at the start (shallow tunnels), over deep caves, ravines and mountains, at every step.
fn blocks() -> Vec<(IVec2, i32, [usize; 2], i32, usize)> {
    vec![
        (IVec2::new(40, 60), 1, [24, 24], -10, 70),
        (IVec2::new(1437, 1203), 1, [31, 9], -117, 140),
        (IVec2::new(302, 1563), 2, [16, 16], -120, 100),
        (IVec2::new(-2611, 395), 4, [17, 12], -124, 70),
        (IVec2::new(1078, 1951), 8, [16, 16], -140, 60),
        (IVec2::new(3891, 2824), 16, [16, 16], -140, 50),
        (IVec2::new(-9000, 4100), 64, [16, 16], -200, 20),
        // Thin ones: the faces a transition patch meets.
        (IVec2::new(1437, 1203), 2, [1, 31], -116, 31),
        (IVec2::new(1437, 1203), 2, [31, 31], 12, 1),
    ]
}

#[test]
fn quick_blocks_are_the_plain_ones() {
    are_alike(&WorldGen::default());
}

/// Worlds of values anywhere in their ranges: every quick way still gives what the plain one
/// gives, and no ground leaves the heights the rest counts on.
#[test]
fn worlds_of_other_values_hold_too() {
    let mut rng = 0x2545_f491u32;
    let mut next = |n: u32| {
        rng ^= rng << 13;
        rng ^= rng >> 17;
        rng ^= rng << 5;
        rng % n
    };
    for world in 0..12 {
        let mut params = Params::default();
        for row in params::ROWS {
            // Each value as it is, or somewhere the row takes: tried until one will do.
            for _ in 0..200 {
                let size = [1.0, 10.0, 100.0, 1000.0][next(4) as usize];
                let mut value = || (next(2001) as f32 - 600.0) / 1000.0 * size;
                let (a, b) = (value(), value());
                if (row.set)(&mut params, &a.to_string()).is_ok() || (row.set)(&mut params, &a.round().to_string()).is_ok() || (row.set)(&mut params, &format!("{a}, {b}")).is_ok() {
                    break;
                }
            }
        }
        // Layers of any kind anywhere, and half of the worlds without some of the land's terms.
        for i in 0..next(4) {
            let mut layer = params::Layer::new(&format!("layer {i}"));
            (layer.kind, layer.place) = (params::Noise::ALL[next(4) as usize].0, params::Where::ALL[next(11) as usize].0);
            (layer.size, layer.height, layer.pattern) = (12.0 + next(900) as f32, next(401) as f32 - 200.0, next(1001));
            // Most with a curve of 2 to 9 points, some wobbled, some rocky.
            if next(4) > 0 {
                let count = 2 + next(8);
                let points: Vec<Vec2> = (0..count).map(|k| Vec2::new(-1.0 + (2 * k) as f32 / count as f32 + next(100) as f32 / 1000.0, next(2001) as f32 / 1000.0 - 1.0)).collect();
                layer.curve = Curve::new(&points).unwrap();
            }
            (layer.wobble, layer.rock) = (next(3) as f32 / 2.0, next(3) as f32 / 2.0);
            params.layers.push(layer);
        }
        for row in params::ROWS.iter().filter(|r| r.section == "terms") {
            (row.set)(&mut params, if next(4) == 0 { "off" } else { "on" }).unwrap();
        }
        let gen = WorldGen::new(params.clone());
        assert_ne!(gen.fingerprint(), WorldGen::default().fingerprint());
        for i in 0..4000 {
            let p = Vec2::new((i * 7919 % 40_009) as f32 - 20_000.0, (i * 104_729 % 40_013) as f32 - 20_000.0);
            let h = gen.shape(p.x, p.y).height;
            assert!((LOWEST..crate::lod::WORLD_TOP as f32 - 20.0).contains(&h), "world {world}: ground at {h}, {p}: {params:?}");
        }
        are_alike(&gen);
        for i in 0..400 {
            let cell = IVec2::new(120 + i % 20 * 3, 90 - i / 20 * 5);
            assert_eq!(gen.formations(cell), gen.place_formations(cell), "world {world}, cell {cell}: {params:?}");
        }
    }
}

/// What a block's bounds call all rock or all air is, on steep cliffs as rough as they get.
#[test]
fn bounds_hold_on_the_roughest_cliffs() {
    let mut params = Params::default();
    params.ground.cliff_roughness = 8.0;
    bounds_hold(params);
}

/// The same with layers steeper than any land of its own, with curves and without.
#[test]
fn bounds_hold_with_steep_layers() {
    let mut params = Params::default();
    for (name, kind, size, height) in [("crags", params::Noise::Ridges, 60.0, 120.0), ("pits", params::Noise::Plateaus, 90.0, -80.0)] {
        params.layers.push(params::Layer { kind, size, height, ..params::Layer::new(name) });
    }
    bounds_hold(params.clone());
    params.ground.cliff_roughness = 8.0;
    params.layers.push(params::Layer { size: 110.0, height: 150.0, curve: cliffs(), wobble: 1.0, rock: 1.0, ..params::Layer::new("cliffs") });
    bounds_hold(params);
}

/// Flat, a wall, flat.
fn cliffs() -> Curve {
    Curve::new(&[Vec2::new(-1.0, 0.0), Vec2::new(0.0, 0.05), Vec2::new(0.06, 0.95), Vec2::new(1.0, 1.0)]).unwrap()
}

/// A layer's rock is where the ground is steep and the layer applies, and nowhere else; the
/// land stays as high.
#[test]
fn a_layers_rock_marks_steep_places_only() {
    let layer = params::Layer { size: 300.0, height: 80.0, curve: cliffs(), wobble: 0.5, ..params::Layer::new("cliffs") };
    let with = |rock: f32| WorldGen::new(Params { layers: vec![params::Layer { rock, ..layer.clone() }], ..Params::default() });
    let at: Vec<Vec2> = (0..20_000).map(|i| Vec2::new((i * 7919 % 40_009) as f32 / 10.0 - 2000.0, (i * 104_729 % 40_013) as f32 / 10.0 - 2000.0)).collect();
    let (soft, hard) = (with(0.0).surfaces_at(&at), with(1.0).surfaces_at(&at));
    let (mut marked, mut gentle) = (0, 0);
    for (a, b) in soft.iter().zip(&hard) {
        assert_eq!((a.shape.height, a.shape.crag, b.shape.crag), (b.shape.height, 0.0, 1.0));
        let slope = b.rise.length();
        // (A wall too steep to hold its roughness gets less: `REACH`.)
        let reach = super::layers::REACH / (3.0 * (1.0 + slope * slope).sqrt());
        let expected = a.shape.rock.max(smoothstep_between(0.9, 1.5, slope).min(reach));
        assert!((b.shape.rock - expected).abs() < 1e-5, "rock {} and {expected} at slope {slope}", b.shape.rock);
        marked += (b.shape.rock > a.shape.rock + 0.2) as usize;
        gentle += (slope < 0.9 && b.shape.rock == a.shape.rock) as usize;
    }
    assert!(marked > 100 && gentle > 10_000, "{marked} marked, {gentle} gentle");
}

/// Roughness stays with the ground it is on, however steep layers make it: in a world with
/// layers no rock stands more than a rough rim over all ground within 8 units, the land's
/// mountains and coarse columns too.
#[test]
fn tall_layer_cliffs_leave_no_loose_rock() {
    let layer = |size, height, curve, wobble, rock| params::Layer { size, height, curve, wobble, rock, ..params::Layer::new("cliffs") };
    let plan = Curve::new(&[[-1.0, 0.0], [-0.1, 0.1], [0.0, 0.35], [0.3, 0.4], [0.35, 0.8], [1.0, 1.0]].map(Vec2::from)).unwrap();
    let rows = [
        (3.0, vec![layer(110.0, 150.0, cliffs(), 1.0, 1.0)]),
        (3.0, vec![layer(420.0, 200.0, cliffs(), 0.4, 1.0)]),
        (8.0, vec![layer(420.0, 100.0, cliffs(), 0.4, 1.0)]),
        (3.0, vec![layer(420.0, 260.0, plan.clone(), 0.4, 1.0)]),
        (8.0, vec![layer(420.0, 260.0, plan, 0.4, 1.0)]),
        (8.0, vec![layer(110.0, 150.0, cliffs(), 1.0, 1.0)]),
        (8.0, vec![layer(110.0, 200.0, cliffs(), 1.0, 1.0)]),
        // The land's own rock on a layer's wall.
        (3.0, vec![layer(110.0, 150.0, cliffs(), 1.0, 0.0)]),
        (3.0, vec![layer(300.0, 120.0, Curve::default(), 0.0, 1.0), params::Layer { pattern: 3, ..layer(110.0, 150.0, cliffs(), 1.0, 0.0) }]),
    ];
    for (roughness, layers) in rows {
        let mut params = Params::default();
        params.ground.cliff_roughness = roughness;
        params.layers = layers;
        let gen = WorldGen::new(params);
        for step in [1, 2, 4] {
            let (mut rocky, r) = (0, (8 / step) as usize);
            for i in 0..30 {
                let from = if i % 2 == 0 { IVec2::new(1000, 1000) } else { IVec2::new(-9000, 4000) };
                let origin = from + IVec2::new(i % 6 * 397, i / 6 * 389);
                let columns = gen.columns(origin - 8, step, [48, 48]);
                let y0 = columns.min as i32 - 4 * step;
                let ny = ((columns.max as i32 + 40 - y0) / step) as usize;
                let block = gen.fill(&columns, y0, ny);
                for z in 8..40 {
                    for x in 8..40 {
                        let near = (z - r..=z + r).flat_map(|b| (x - r..=x + r).map(move |a| (a, b))).map(|(a, b)| columns.columns[a + 48 * b].height).fold(f32::MIN, f32::max);
                        let top = (0..ny).rev().find(|j| block[x + 48 * (j + ny * z)].is_solid()).map_or(f32::MIN, |j| (y0 + j as i32 * step) as f32);
                        assert!(top - near <= 3.5 * step as f32, "rock {} over the ground round column {x}, {z} of {origin} step {step}: {:?}", top - near, gen.params());
                        rocky += (columns.columns[x + 48 * z].rock > 0.1) as u32;
                    }
                }
            }
            assert!(rocky > 100, "{rocky} rocky columns at step {step}: {:?}", gen.params());
        }
    }
}

/// What [`WorldGen::layer_at`] says is what the layer adds to the land.
#[test]
fn a_layer_alone_is_what_it_adds() {
    let layer = params::Layer { height: 50.0, curve: cliffs(), wobble: 1.0, ..params::Layer::new("cliffs") };
    let gen = WorldGen::new(Params { layers: vec![layer.clone()], ..Params::default() });
    let at: Vec<Vec2> = (0..1003).map(|i| Vec2::new((i * 37) as f32 - 500.0, (i * 91 % 977) as f32)).collect();
    let (before, after) = (WorldGen::default().shapes_at(&at), gen.shapes_at(&at));
    let mut inputs = (f32::MAX, f32::MIN);
    for ((a, b), l) in before.iter().zip(&after).zip(gen.layer_at(&layer, &at)) {
        assert!((b.height - a.height - l.height).abs() < 1e-3, "{} and {}", b.height - a.height, l.height);
        assert_eq!(l.height, 50.0 * layer.curve.value(l.input));
        inputs = (inputs.0.min(l.input), inputs.1.max(l.input));
    }
    assert!(inputs.0 < -0.2 && inputs.1 > 0.2, "{inputs:?}");
}

fn bounds_hold(params: Params) {
    // Rough rock: half of it, or with layers, which get no more than keeps within `REACH`, as
    // much as pushes the surface 1.5 units.
    let rocky = if params.layers.is_empty() { 0.5 } else { 1.5 / params.ground.cliff_roughness.max(3.0) };
    let gen = WorldGen::new(params);
    let mut steep = 0;
    // Footprints among the great mountains, and the few samples next to what is not known uniform.
    for i in 0..2500 {
        let origin = IVec2::new(-9000 + i % 50 * 364, -9000 + i / 50 * 364);
        let columns = gen.columns(origin, 1, [32, 32]);
        steep += columns.columns.iter().any(|c| c.scale < 0.5 && c.rock > rocky) as usize;
        let (over, under) = (columns.max.ceil() as i32, columns.min.floor() as i32);
        let first = (over..over + 400).find(|y| WorldGen::uniform(&columns, *y, 8) == Some(false)).unwrap();
        assert!(gen.fill(&columns, first, 8).iter().all(|s| !s.is_solid()), "rock over {first} at {origin}");
        if let Some(last) = (0..400).map(|d| under - d).find(|y| WorldGen::uniform(&columns, *y - 7, 8) == Some(true)) {
            assert!(gen.fill(&columns, last - 7, 8).iter().all(|s| s.is_solid()), "air under {last} at {origin}");
        }
    }
    assert!(steep > 200, "{steep}");
}

/// Whether blocks are the same made quickly, plainly, and as on any processor.
fn are_alike(gen: &WorldGen) {
    for (origin, step, n, y0, ny) in blocks() {
        let columns = gen.columns(origin, step, n);
        let plain = gen.fill_proving(&columns, y0, ny, false);
        let quick = gen.fill(&columns, y0, ny);
        // What a processor without AVX2 does.
        let portable = fill_on::<Eight>(gen, &columns, y0, ny);
        for (i, p) in plain.iter().enumerate() {
            assert_eq!((quick[i], portable[i]), (*p, *p), "sample {i} of the block at {origin} step {step}, {:?}", gen.params());
        }
    }
}

#[test]
fn eight_shapes_are_one_after_another() {
    let mut layered = Params::default();
    for (i, (kind, ..)) in params::Noise::ALL.iter().enumerate() {
        layered.layers.push(params::Layer { kind: *kind, place: params::Where::ALL[i * 2].0, ..params::Layer::new("one") });
    }
    let mut curved = layered.clone();
    for layer in &mut curved.layers {
        (layer.curve, layer.wobble, layer.rock, layer.height) = (cliffs(), 0.7, 0.8, 60.0);
    }
    for gen in [WorldGen::default(), WorldGen::new(layered), WorldGen::new(curved)] {
        eight_are_one_after_another(&gen);
    }
}

/// Layers do what they say: one under 0 digs, one that isn't active or is for other land does
/// nothing, and leaving out a term changes the world.
#[test]
fn layers_and_terms_change_the_land_they_are_for() {
    let plain = WorldGen::default();
    let at: Vec<Vec2> = (0..4000).map(|i| Vec2::new((i * 7919 % 40_009) as f32 - 20_000.0, (i * 104_729 % 40_013) as f32 - 20_000.0)).collect();
    let before = plain.shapes_at(&at);
    let with = |layer: params::Layer| WorldGen::new(Params { layers: vec![layer], ..Params::default() }).shapes_at(&at);
    let layer = params::Layer { kind: params::Noise::Ridges, height: -20.0, place: params::Where::Desert, ..params::Layer::new("pits") };
    let mut dug = 0;
    for (a, b) in with(layer.clone()).iter().zip(&before) {
        assert!(a.height <= b.height && a.height >= b.height - 20.01 && (b.biome.desert > 0.0 || a.height == b.height));
        dug += (a.height < b.height - 1.0) as usize;
    }
    assert!(dug > 50, "{dug}");
    // (Its limit on rock neither.)
    let off = WorldGen::new(Params { layers: vec![params::Layer { active: false, rock: 1.0, ..layer }], ..Params::default() });
    assert!(off.surfaces_at(&at).iter().zip(plain.surfaces_at(&at)).all(|(a, b)| (a.shape.height, a.shape.rock, a.top) == (b.shape.height, b.shape.rock, b.top)));
    for row in params::ROWS.iter().filter(|r| r.section == "terms") {
        let mut params = Params::default();
        (row.set)(&mut params, "off").unwrap();
        let changed = WorldGen::new(params).shapes_at(&at).iter().zip(&before).filter(|(a, b)| a.height != b.height).count();
        assert!(changed > 10, "{}: {changed}", row.name);
    }
}

fn eight_are_one_after_another(gen: &WorldGen) {
    for (origin, step) in [(IVec2::new(-40, -40), 9), (IVec2::new(-2000, 1000), 61), (IVec2::new(3500, 2500), 7), (IVec2::new(-60_000, 30_000), 997)] {
        let n = [21, 20];
        let (mut quick, mut portable) = (Vec::new(), Vec::new());
        shapes(gen, origin, step, n, &mut quick);
        shapes_on::<Eight>(gen, origin, step, n, &mut portable);
        for (i, s) in quick.iter().enumerate().take(n[0] * n[1]) {
            let p = (origin + IVec2::new((i % n[0]) as i32, (i / n[0]) as i32) * step).as_vec2();
            let one = gen.shape(p.x, p.y);
            assert_eq!(format!("{one:?}"), format!("{s:?}"), "at {p}");
            assert_eq!(format!("{one:?}"), format!("{:?}", portable[i]), "at {p}");
        }
    }
}

#[test]
fn quick_formations_are_the_plain_ones() {
    let gen = WorldGen::default();
    let mut some = 0;
    for z in 0..60 {
        for x in 0..60 {
            let cell = IVec2::new(120 + x * 3, 90 - z * 5);
            let plain = gen.place_formations(cell);
            assert_eq!(gen.formations(cell), plain, "cell {cell}");
            some += (plain.iter().count() > 0) as usize;
        }
    }
    assert!(some > 100, "{some}");
}

#[test]
fn rows_are_near_the_noise() {
    let gen = WorldGen::default();
    let (mut worst, mut n) = (0.0f32, 0);
    for (origin, step) in [(IVec3::new(1437, -117, 1203), 1), (IVec3::new(-2611, -60, 395), 2), (IVec3::new(9000, -124, -30_000), 4), (IVec3::new(700, -124, 900), 16)] {
        let ys: Vec<f32> = (0..40).map(|j| (origin.y + j * step) as f32).collect();
        let list: Vec<u32> = (0..40).collect();
        let mut block = Block::new(&gen, step, origin.x, origin.z, 40, 24, ys.clone(), 0..40);
        let mut to = [Eight([0.0; 8]); 40];
        for k in 0..24 {
            for g in 0..5 {
                block.at = [k, g];
                for (field, f) in gen.rules.fields.iter().enumerate() {
                    if !rows::read(&mut block, field, 0, &list, &mut to) {
                        continue;
                    }
                    for (y, v) in ys.iter().zip(&to) {
                        for (lane, v) in v.0.iter().enumerate() {
                            let p = [(origin.x + (8 * g + lane) as i32 * step) as f32, *y, (origin.z + k as i32 * step) as f32];
                            let exact = perlin3(f.along(0, p[0]), f.along(1, p[1]), f.along(2, p[2]), 7 + f.salt);
                            worst = worst.max((exact - v).abs());
                            n += 1;
                        }
                    }
                }
            }
        }
    }
    println!("{n} values, at the most {worst} off");
    assert!(n > 1_000_000 && worst < NEAR / 2.0, "{worst} of {n}");
}

/// What this processor needs at the least for the noises a chunk can't do without, against what
/// it takes now (`docs/research/chunk-speed.md`):
/// `cargo test --release -p atlas-world least -- --ignored --nocapture`.
#[test]
#[ignore]
fn the_least_a_chunk_costs() {
    let best = |runs: usize, f: &mut dyn FnMut()| {
        (0..runs).map(|_| { let t = std::time::Instant::now(); f(); t.elapsed().as_secs_f64() * 1e6 }).fold(f64::MAX, f64::min)
    };
    let gen = WorldGen::default();
    // One octave of the land's noise at every column of a node, eight at a time; nothing else.
    let mut sum = 0.0;
    let grid = 66 * 66;
    let octave = best(2000, &mut || sum += octaves(grid, 1));
    // The octaves a column asks with no term skipped that this one place needs.
    println!("columns: one octave at {grid} places {octave:.1} us");
    for (name, key) in [("hills", IVec3::new(6, 0, -7)), ("under them", IVec3::new(6, -1, -7)), ("deep caves", IVec3::new(24, -1, 20))] {
        let key = crate::lod::NodeKey { level: 0, index: key };
        let o = key.sample_origin();
        let columns = gen.columns(o.xz(), 1, [64, 64]);
        let block = gen.fill(&columns, o.y, 64);
        // Under the ground, a density that isn't full either way is a cave's distance: it rests
        // on two noise values or more.
        let partly = (0..block.len()).filter(|i| {
            let (x, y, z) = (i % 64, i / 64 % 64, i / 4096);
            let c = &columns.columns[x + 64 * z];
            c.height - (o.y + y as i32) as f32 > 6.0 && !matches!(block[*i].density(), 0 | 255)
        }).count();
        let mut read = [Eight([0.0; 8]); 64];
        let list: Vec<u32> = (0..64).collect();
        let mut rows = Block::new(&gen, 1, o.x, o.z, 64, 1, (0..64).map(|j| (o.y + j) as f32).collect(), 0..64);
        rows::read(&mut rows, 0, 0, &list, &mut read);
        let value = best(20_000, &mut || assert!(std::hint::black_box(rows::read(&mut rows, 0, 0, &list, &mut read)))) / 512.0;
        let whole = best(200, &mut || drop(std::hint::black_box(gen.fill(&columns, o.y, 64))));
        let shapes = best(200, &mut || drop(std::hint::black_box(gen.columns(o.xz(), 1, [64, 64]))));
        println!("{name}: columns {shapes:.0} us; samples {whole:.0} us; {partly} samples rest on 2 noise values or more, {:.4} us a value read: {:.0} us at the least", value, partly as f64 * 2.0 * value);
    }
    std::hint::black_box(sum);
}

on_lanes! {
    fn octaves(places: usize, count: u32) -> f32 = octaves_on
}

#[inline(always)]
fn octaves_on<V: Lanes>(places: usize, count: u32) -> f32 {
    let mut sum = V::all(0.0);
    let ahead = V::from_fn(|i| i as f32 * 0.01);
    for j in (0..places).step_by(V::N) {
        let x = ahead + V::all(j as f32 * 0.01);
        for o in 0..count {
            sum = sum + x.perlin2(x * V::all(0.7), o);
        }
    }
    let mut v = [0.0; 8];
    sum.store(&mut v);
    v[0]
}
