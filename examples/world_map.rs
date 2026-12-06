//! A top-down shaded map of the generated world, for tuning the generator
//! without the renderer: `cargo run --release --example world_map -- out.ppm
//! [size] [step]`. The window is outlined in red; the sea is blue.

use bevy::math::{IVec2, Vec2};
use bevy_verse::voxel_terrain::world::generator::WorldGen;
use std::io::Write;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let out = args.get(1).map_or("world.ppm", |s| s.as_str());
    let size: usize = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(1024);
    let step: i32 = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(6);
    let gen = WorldGen::default();
    let centre = gen.window_centre();
    let origin = IVec2::new(centre.x as i32 - size as i32 * step / 2, centre.y as i32 - size as i32 * step / 2);
    let shapes: Vec<_> = (0..size * size)
        .map(|i| {
            let p = origin + IVec2::new((i % size) as i32, (i / size) as i32) * step;
            gen.shape(p.x as f32, p.y as f32)
        })
        .collect();
    let (mut lo, mut hi) = (f32::MAX, f32::MIN);
    for s in &shapes {
        lo = lo.min(s.height);
        hi = hi.max(s.height);
    }
    eprintln!("heights {lo:.1}..{hi:.1}");
    let land: Vec<_> = shapes.iter().filter(|s| s.height >= s.water).collect();
    let share = |f: &dyn Fn(&bevy_verse::voxel_terrain::world::generator::Biome) -> f32| land.iter().filter(|s| f(&s.biome) > 0.5).count() as f32 / land.len().max(1) as f32 * 100.0;
    eprintln!(
        "land biomes: desert {:.0}%, savanna {:.0}%, tundra {:.0}%, lush {:.0}%, plains {:.0}%",
        share(&|b| b.desert),
        share(&|b| b.savanna),
        share(&|b| b.tundra),
        share(&|b| b.lush),
        share(&|b| b.plains)
    );
    // The nearest land column of each biome to the start, to go and look.
    let names = ["desert", "savanna", "tundra", "lush", "plains", "autumn"];
    for (j, name) in names.iter().enumerate() {
        let near = (0..size * size)
            .filter(|&i| {
                let (s, b) = (&shapes[i], &shapes[i].biome);
                s.height >= s.water + 2.0 && s.rock < 0.5 && [b.desert, b.savanna, b.tundra, b.lush, b.plains, b.autumn][j] > 0.9
            })
            .map(|i| origin + IVec2::new((i % size) as i32, (i / size) as i32) * step)
            .min_by_key(|p| (p.as_vec2() - centre).length() as i32);
        if let Some(p) = near {
            eprintln!("nearest {name}: {} {} (height {:.0})", p.x, p.y, gen.shape(p.x as f32, p.y as f32).height);
        }
    }
    // Badlands: hot, dry rock (terracotta bands in `terrain.wgsl`).
    let bad = (0..size * size)
        .filter(|&i| {
            let (s, b) = (&shapes[i], &shapes[i].biome);
            s.rock > 0.6 && s.height > s.water + 20.0 && b.desert + 0.5 * b.savanna > 0.8
        })
        .map(|i| origin + IVec2::new((i % size) as i32, (i / size) as i32) * step)
        .min_by_key(|p| (p.as_vec2() - centre).length() as i32);
    if let Some(p) = bad {
        eprintln!("nearest badlands: {} {} (height {:.0})", p.x, p.y, gen.shape(p.x as f32, p.y as f32).height);
    }
    let mut f = std::fs::File::create(out).unwrap();
    writeln!(f, "P6 {size} {size} 255").unwrap();
    let light = Vec2::new(-0.6, -0.8);
    for i in 0..size * size {
        let (x, z) = (i % size, i / size);
        let s = shapes[i];
        let h = |dx: i32, dz: i32| {
            let (x, z) = ((x as i32 + dx).clamp(0, size as i32 - 1), (z as i32 + dz).clamp(0, size as i32 - 1));
            shapes[x as usize + size * z as usize].height
        };
        let g = Vec2::new(h(1, 0) - h(-1, 0), h(0, 1) - h(0, -1)) / (2.0 * step as f32);
        let shade = (0.75 + 0.6 * g.dot(light) / (1.0 + g.length())).clamp(0.2, 1.3);
        let p = origin + IVec2::new(x as i32, z as i32) * step;
        let in_window = |v: i32, w: f32| v >= 0 && (v as f32) < w;
        let edge = (in_window(p.x, gen.window.x) && in_window(p.y, gen.window.y))
            && (p.x < step || p.y < step || p.x as f32 >= gen.window.x - step as f32 || p.y as f32 >= gen.window.y - step as f32);
        let c: [f32; 3] = if edge {
            [255.0, 0.0, 0.0]
        } else if s.height < s.water {
            let d = ((s.water - s.height) / 20.0).min(1.0);
            [40.0 - 20.0 * d, 120.0 - 50.0 * d, 170.0 - 40.0 * d]
        } else if s.rock > 0.5 {
            let v = 120.0 + 60.0 * ((s.height - 60.0) / 300.0).clamp(0.0, 1.0);
            [v * shade, v * shade, (v + 6.0) * shade]
        } else if s.height < s.water + 1.2 {
            [214.0 * shade, 196.0 * shade, 140.0 * shade]
        } else {
            // Biomes: desert sand, tundra snow, savanna straw, lush deep
            // green, plains pale green, over the temperate green.
            let t = ((s.height - 20.0) / 120.0).clamp(0.0, 1.0);
            let b = s.biome;
            let mut c = [80.0 + 60.0 * t, 140.0 + 10.0 * t, 60.0 + 40.0 * t];
            for (w, k) in [(b.plains, [140.0, 180.0, 80.0]), (b.lush, [40.0, 100.0, 40.0]), (b.savanna, [190.0, 170.0, 80.0]), (b.tundra, [235.0, 240.0, 245.0]), (b.desert, [225.0, 200.0, 130.0])] {
                for j in 0..3 {
                    c[j] += (k[j] - c[j]) * w.min(1.0);
                }
            }
            c.map(|v| v * shade)
        };
        f.write_all(&c.map(|v| v.clamp(0.0, 255.0) as u8)).unwrap();
    }
    // Regional variety: the map cut into tiles of about 4 km, each tile's
    // water, rock and mean height; a world with regions varies between
    // tiles, one stamped with the same mix everywhere doesn't.
    let tile = (4000 / step).max(1) as usize;
    let n = size / tile;
    if n >= 2 {
        let (mut water, mut rock, mut height) = (Vec::new(), Vec::new(), Vec::new());
        for tz in 0..n {
            for tx in 0..n {
                let (mut w, mut r, mut h, mut c) = (0.0, 0.0, 0.0, 0.0);
                for z in tz * tile..(tz + 1) * tile {
                    for x in tx * tile..(tx + 1) * tile {
                        let s = shapes[x + size * z];
                        w += (s.height < s.water) as u8 as f32;
                        r += (s.rock > 0.5 && s.height >= s.water) as u8 as f32;
                        h += s.height;
                        c += 1.0;
                    }
                }
                water.push(w / c);
                rock.push(r / c);
                height.push(h / c);
            }
        }
        let spread = |v: &[f32]| {
            let m = v.iter().sum::<f32>() / v.len() as f32;
            (m, (v.iter().map(|x| (x - m) * (x - m)).sum::<f32>() / v.len() as f32).sqrt())
        };
        let ((wm, ws), (rm, rs), (hm, hs)) = (spread(&water), spread(&rock), spread(&height));
        eprintln!("{n}×{n} tiles of {} units: water {wm:.2} ± {ws:.2}, rock {rm:.2} ± {rs:.2}, mean height {hm:.1} ± {hs:.1}", tile as i32 * step);
    }
}
