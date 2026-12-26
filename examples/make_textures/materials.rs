//! The eight materials. 32 texels are a unit; a person is about two units tall.

use crate::canvas::{cell, chance, layers, noise, smooth, Canvas, Ramp, SIDE};

type Draw = fn() -> Canvas;

pub const ALL: [(&str, Draw); 8] = [
    ("grass", grass),
    ("dirt", dirt),
    ("sand", sand),
    ("stone", stone),
    ("deep_stone", deep_stone),
    ("snow", snow),
    ("gravel", gravel),
    ("moss", moss),
];

const S: f32 = SIDE as f32;

/// Blades laid over one another, the later the lighter, and a flower now and then.
fn grass() -> Canvas {
    let ramp = Ramp(&[[46, 98, 40], [62, 122, 48], [78, 142, 56], [96, 160, 62], [122, 180, 74]]);
    let mut c = Canvas::new(|x, y| {
        let n = layers(x, y, 32, 3, 11);
        (ramp.at(0.1 + 0.4 * n), 0.2 + 0.2 * n)
    });
    let blades = 34_000;
    for k in 0..blades {
        let r = |what| chance(k, what, 21);
        let (x, y) = (r(1) * S, r(2) * S);
        // Clumps lean one way together.
        let lean = noise(x, y, 28, 5) * 9.0 + (r(3) - 0.5) * 1.6;
        let (sin, cos) = lean.sin_cos();
        let length = 7.0 + 9.0 * r(4);
        let width = 1.3 + 0.9 * r(5);
        let age = k as f32 / blades as f32;
        let clump = layers(x, y, 24, 2, 31);
        let tone = 0.12 + 0.4 * age + 0.38 * clump + 0.2 * (r(6) - 0.5);
        c.stamp(x, y, length, |dx, dy| {
            let along = (dx * cos + dy * sin) / length;
            let bend = 1.8 * along * along;
            let across = (dy * cos - dx * sin - bend).abs();
            let w = width * (1.0 - along.max(0.0)).sqrt();
            // Lighter to the tip.
            (along.abs() < 1.0).then(|| (ramp.at(tone + 0.16 * along), 0.35 + 0.35 * age + 0.25 * along.max(0.0), w - across + 0.5))
        });
    }
    for k in 0..46 {
        let r = |what| chance(k, what, 77);
        let petal = if r(3) < 0.55 { [238.0, 236.0, 226.0] } else { [236.0, 214.0, 92.0] };
        let size = 2.6 + 1.2 * r(4);
        c.stamp(r(1) * S, r(2) * S, size + 1.0, |dx, dy| {
            let d = dx.hypot(dy);
            let five = 0.75 + 0.25 * (dy.atan2(dx) * 5.0).cos();
            Some((if d < 1.1 { [214.0, 160.0, 48.0] } else { petal }, 1.0, size * five - d + 0.5))
        });
    }
    c
}

/// Lumps, crumbs and half-buried pebbles.
fn dirt() -> Canvas {
    let ramp = Ramp(&[[78, 54, 38], [96, 66, 44], [112, 78, 50], [128, 92, 58], [144, 108, 70]]);
    let mut c = Canvas::new(|x, y| {
        let lumps = layers(x, y, 44, 3, 3);
        let crumbs = noise(x, y, 256, 9);
        (ramp.at(0.12 + 0.62 * lumps + 0.12 * crumbs), 0.15 + 0.3 * lumps + 0.05 * crumbs)
    });
    pebbles(&mut c, 2600, 1.6, 5.5, 41, &Ramp(&[[102, 78, 58], [132, 104, 76], [156, 130, 98]]));
    c.light(3.0, 0.35)
}

/// Flat stones lying about, most of them small.
fn pebbles(c: &mut Canvas, count: u32, small: f32, large: f32, seed: u32, ramp: &Ramp) {
    for k in 0..count {
        let r = |what| chance(k, what, seed);
        let size = small + (large - small) * r(3).powi(4);
        let (sin, cos) = (r(4) * 6.3).sin_cos();
        let flat = 0.6 + 0.3 * r(5);
        let tone = r(6);
        let base = 0.4 + 0.02 * size;
        c.stamp(r(1) * S, r(2) * S, size + 1.5, |dx, dy| {
            let (u, v) = (dx * cos + dy * sin, (dy * cos - dx * sin) / flat);
            let d = u.hypot(v) / size;
            Some((ramp.at(tone), base + 0.25 * (1.0 - d * d).max(0.0), (1.0 - d) * size + 0.5))
        });
    }
}

/// Wind ripples, close and shallow, and grain.
fn sand() -> Canvas {
    let ramp = Ramp(&[[196, 174, 120], [208, 188, 132], [220, 202, 146], [230, 214, 160], [238, 226, 178]]);
    Canvas::new(|x, y| {
        let bend = 70.0 * layers(x, y, 7, 2, 5);
        // A whole number of ripples round the picture each way.
        let wave = ((x * 9.0 + y * 34.0 + bend * 18.0) / S * std::f32::consts::TAU).sin();
        let strong = smooth(0.3, 0.7, noise(x, y, 12, 8));
        let ripple = (0.5 + 0.5 * wave).powf(1.6) * (0.35 + 0.65 * strong);
        let grain = chance(x as u32, y as u32, 4);
        let n = layers(x, y, 40, 3, 6);
        (ramp.at(0.18 + 0.3 * ripple + 0.35 * n + 0.14 * grain), 0.12 + 0.12 * ripple + 0.1 * n)
    })
    .light(3.0, 0.3)
}

/// Rock broken into slabs of many sizes: how it is cut, and its tones.
struct Rock {
    ramp: Ramp,
    /// Slabs across the picture and down it: more down, as they lie flat.
    slabs: [u32; 2],
    seed: u32,
}

impl Rock {
    fn draw(self) -> Canvas {
        let Rock { ramp, slabs, seed } = self;
        Canvas::new(|x, y| {
            // Edges waver, so no slab is a polygon.
            let wx = x + 16.0 * (layers(x, y, 24, 3, seed) - 0.5);
            let wy = y + 16.0 * (layers(x, y, 24, 3, seed + 50) - 0.5);
            // Two cuts: the slabs, and in some of them smaller pieces.
            let big = cell(wx, wy, slabs, seed + 1);
            let small = cell(wx, wy, slabs.map(|n| n * 3), seed + 2);
            let broken = chance(big.id, 3, seed) < 0.45;
            // Only some borders open to a crack; the rest are a step in the face.
            let open = |a: u32, b: u32, share: f32| chance(a.min(b), a.max(b), seed + 7) < share;
            let crack = |edge: f32, wide: f32| 1.0 - smooth(wide * 0.4, wide, edge);
            let mut cut = crack(big.edge, 2.6) * if open(big.id, big.next, 0.42) { 1.0 } else { 0.12 };
            let mut lift = chance(big.id, 5, seed);
            // Each face tilts its own way: broad flat tones, as the low-poly shapes have.
            let tilt = |c: &crate::canvas::Cell, size: f32| {
                let a = chance(c.id, 6, seed) * 6.3;
                (c.from[0] * a.cos() + c.from[1] * a.sin()) / size
            };
            let size = S / slabs[0] as f32;
            let mut face = 0.10 * tilt(&big, size);
            if broken {
                cut = cut.max(crack(small.edge, 1.8) * if open(small.id, small.next, 0.35) { 0.7 } else { 0.08 });
                lift = 0.6 * lift + 0.4 * chance(small.id, 5, seed);
                face += 0.10 * tilt(&small, size / 3.0);
            }
            let bevel = smooth(0.0, 9.0, big.edge);
            let grain = layers(x, y, 90, 3, seed + 9);
            let tone = 0.32 + 0.24 * lift + face + 0.24 * (grain - 0.5) + 0.06 * bevel;
            let h = (0.35 + 0.25 * lift + 0.12 * bevel + 0.12 * grain) * (1.0 - 0.8 * cut);
            (ramp.at(tone * (1.0 - 0.6 * cut)), h)
        })
        .light(1.5, 0.35)
    }
}

fn stone() -> Canvas {
    Rock { ramp: Ramp(&[[72, 70, 74], [100, 98, 102], [122, 119, 120], [142, 138, 136], [164, 159, 152]]), slabs: [14, 21], seed: 200 }.draw()
}

fn deep_stone() -> Canvas {
    Rock { ramp: Ramp(&[[36, 38, 48], [56, 58, 70], [72, 74, 88], [88, 90, 106], [108, 110, 128]]), slabs: [18, 18], seed: 300 }.draw()
}

/// Soft drifts in blue shade, with a glint here and there.
fn snow() -> Canvas {
    let ramp = Ramp(&[[206, 217, 236], [220, 229, 242], [234, 239, 247], [245, 247, 252], [255, 255, 255]]);
    let mut c = Canvas::new(|x, y| {
        let drift = layers(x + 60.0 * noise(x, y, 6, 60), y, 16, 3, 61);
        let crust = layers(x, y, 128, 2, 65);
        (ramp.at(0.3 + 0.75 * (drift - 0.25) + 0.12 * crust), 0.45 + 0.3 * drift + 0.03 * crust)
    })
    .light(6.0, 0.4);
    for k in 0..900 {
        c.stamp(chance(k, 1, 68) * S, chance(k, 2, 68) * S, 2.0, |dx, dy| Some(([255.0; 3], 0.8, 1.3 - dx.abs() - dy.abs())));
    }
    c
}

/// Rounded stones of two sizes, packed.
fn gravel() -> Canvas {
    let ramp = Ramp(&[[88, 82, 76], [108, 101, 94], [126, 120, 111], [146, 139, 128], [168, 159, 143]]);
    Canvas::new(|x, y| {
        let wx = x + 5.0 * (noise(x, y, 90, 71) - 0.5);
        let wy = y + 5.0 * (noise(x, y, 90, 72) - 0.5);
        let large = cell(wx, wy, [60; 2], 73);
        let (stone, size) = if chance(large.id, 4, 74) < 0.6 { (large, 8.0) } else { (cell(wx, wy, [120; 2], 75), 4.0) };
        let dome = (stone.edge / size).clamp(0.0, 1.0);
        let gap = smooth(0.3, 1.8, stone.edge);
        let tone = 0.15 + 0.6 * chance(stone.id, 5, 76) + 0.2 * (noise(x, y, 200, 77) - 0.5);
        let round = (dome * (2.0 - dome)).sqrt();
        let c = ramp.at(tone);
        let dark = [58.0, 54.0, 50.0];
        (std::array::from_fn(|i| dark[i] + (c[i] - dark[i]) * gap), 0.1 + (0.35 + 0.25 * chance(stone.id, 6, 76)) * round)
    })
    .light(1.6, 0.4)
}

/// Cushions of moss, stippled, with darker gaps between.
fn moss() -> Canvas {
    let ramp = Ramp(&[[36, 60, 34], [46, 80, 40], [56, 96, 46], [70, 114, 52], [98, 136, 60]]);
    let mut c = Canvas::new(|x, y| {
        let wx = x + 14.0 * (layers(x, y, 40, 2, 81) - 0.5);
        let wy = y + 14.0 * (layers(x, y, 40, 2, 82) - 0.5);
        let cushion = cell(wx, wy, [34; 2], 83);
        let dome = smooth(0.0, 13.0, cushion.edge);
        let n = layers(x, y, 128, 2, 84);
        (ramp.at(0.1 + 0.42 * dome + 0.12 * chance(cushion.id, 3, 85) + 0.25 * (n - 0.4)), 0.25 + 0.4 * dome + 0.12 * n)
    })
    .light(2.2, 0.3);
    for k in 0..16_000 {
        let r = |what| chance(k, what, 88);
        let (x, y) = (r(1) * S, r(2) * S);
        let i = x as usize % SIDE + y as usize % SIDE * SIDE;
        let (under, h) = (c.rgb[i], c.h[i]);
        let lift = 1.12 + 0.2 * r(3);
        c.stamp(x, y, 2.5, |dx, dy| Some((under.map(|v| v * lift + 4.0), h + 0.1, 1.2 + 0.8 * r(4) - dx.hypot(dy))));
    }
    c
}
