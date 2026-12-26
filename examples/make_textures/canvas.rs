//! A square picture that wraps round: noise, cells and strokes on it, and the
//! light on its relief.

use atlas_world::noise::hash;

/// Texels a side.
pub const SIDE: usize = 1024;

pub type Rgb = [f32; 3];

/// Tones from dark to light (0 to 255 a channel), read by a number from 0 to 1.
pub struct Ramp(pub &'static [[u8; 3]]);

impl Ramp {
    /// In small steps, as if painted with a set of pots.
    pub fn at(&self, t: f32) -> Rgb {
        let t = (t.clamp(0.0, 1.0) * 20.0).round() / 20.0 * (self.0.len() - 1) as f32;
        let i = (t as usize).min(self.0.len() - 2);
        let f = t - i as f32;
        std::array::from_fn(|c| self.0[i][c] as f32 * (1.0 - f) + self.0[i + 1][c] as f32 * f)
    }
}

/// 0 to 1 from three numbers.
pub fn chance(a: u32, b: u32, seed: u32) -> f32 {
    let h = hash(a.wrapping_mul(73_856_093) ^ hash(b.wrapping_mul(19_349_663) ^ seed.wrapping_mul(83_492_791)));
    (h >> 8) as f32 / (1u32 << 24) as f32
}

pub fn smooth(lo: f32, hi: f32, v: f32) -> f32 {
    let t = ((v - lo) / (hi - lo)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Noise from 0 to 1 at `(x, y)` texels, `cells` of it across.
pub fn noise(x: f32, y: f32, cells: u32, seed: u32) -> f32 {
    let step = SIDE as f32 / cells as f32;
    let (u, v) = (x / step, y / step);
    let (i, j) = (u.floor(), v.floor());
    let (tu, tv) = (smooth(0.0, 1.0, u - i), smooth(0.0, 1.0, v - j));
    let at = |di: i32, dj: i32| {
        let n = cells as i32;
        chance((i as i32 + di).rem_euclid(n) as u32, (j as i32 + dj).rem_euclid(n) as u32, seed)
    };
    let top = at(0, 0) * (1.0 - tu) + at(1, 0) * tu;
    let low = at(0, 1) * (1.0 - tu) + at(1, 1) * tu;
    top * (1.0 - tv) + low * tv
}

/// `octaves` of [`noise`], each twice as fine and half as strong.
pub fn layers(x: f32, y: f32, cells: u32, octaves: u32, seed: u32) -> f32 {
    let (mut sum, mut all) = (0.0, 0.0);
    for o in 0..octaves {
        let w = 0.5f32.powi(o as i32);
        sum += w * noise(x, y, cells << o, seed + o * 101);
        all += w;
    }
    sum / all
}

/// The cell round `(x, y)`: `cells` across and down, each about a jittered point.
/// Lengths down are stretched to make the cells as tall as wide.
pub struct Cell {
    pub id: u32,
    /// Texels to the border with the next cell.
    pub edge: f32,
    /// From the cell's point, in texels.
    pub from: [f32; 2],
    /// The next cell over that border.
    pub next: u32,
}

pub fn cell(x: f32, y: f32, cells: [u32; 2], seed: u32) -> Cell {
    let [nx, ny] = cells.map(|n| n as i32);
    let step = SIDE as f32 / nx as f32;
    let y = y * ny as f32 / nx as f32;
    let (ci, cj) = ((x / step).floor() as i32, (y / step).floor() as i32);
    let mut near = [(f32::MAX, 0u32, [0.0f32; 2]); 2];
    for j in cj - 2..=cj + 2 {
        for i in ci - 2..=ci + 2 {
            let id = (i.rem_euclid(nx) + j.rem_euclid(ny) * nx) as u32;
            let at = [(i as f32 + 0.1 + 0.8 * chance(id, 1, seed)) * step, (j as f32 + 0.1 + 0.8 * chance(id, 2, seed)) * step];
            let from = [x - at[0], y - at[1]];
            let d = from[0].hypot(from[1]);
            if d < near[0].0 {
                near[1] = near[0];
                near[0] = (d, id, from);
            } else if d < near[1].0 {
                near[1] = (d, id, from);
            }
        }
    }
    // To the line between the two points, not half the difference: even all along.
    let [a, b] = [near[0].2, near[1].2];
    let gap = (a[0] - b[0]).hypot(a[1] - b[1]).max(1e-3);
    Cell { id: near[0].1, edge: (near[1].0 * near[1].0 - near[0].0 * near[0].0) / (2.0 * gap), from: a, next: near[1].1 }
}

/// The picture: a colour and a height a texel.
pub struct Canvas {
    pub rgb: Vec<Rgb>,
    /// 0 to 1.
    pub h: Vec<f32>,
}

impl Canvas {
    pub fn new(texel: impl Fn(f32, f32) -> (Rgb, f32) + Sync) -> Self {
        let mut out = vec![([0.0; 3], 0.0); SIDE * SIDE];
        std::thread::scope(|scope| {
            for (k, rows) in out.chunks_mut(SIDE * SIDE / 4).enumerate() {
                let texel = &texel;
                scope.spawn(move || {
                    for (i, t) in rows.iter_mut().enumerate() {
                        let i = i + k * SIDE * SIDE / 4;
                        *t = texel((i % SIDE) as f32 + 0.5, (i / SIDE) as f32 + 0.5);
                    }
                });
            }
        });
        let (rgb, h) = out.into_iter().unzip();
        Canvas { rgb, h }
    }

    /// The texels of a shape round `(x, y)` that reaches `reach`: `paint` gets the
    /// offset from its middle and says the colour, the height and how much it covers.
    pub fn stamp(&mut self, x: f32, y: f32, reach: f32, paint: impl Fn(f32, f32) -> Option<(Rgb, f32, f32)>) {
        let r = reach.ceil() as i32;
        for j in y as i32 - r..=y as i32 + r {
            for i in x as i32 - r..=x as i32 + r {
                let Some((rgb, h, cover)) = paint(i as f32 + 0.5 - x, j as f32 + 0.5 - y) else { continue };
                let n = SIDE as i32;
                let t = (i.rem_euclid(n) + j.rem_euclid(n) * n) as usize;
                let cover = cover.clamp(0.0, 1.0);
                for c in 0..3 {
                    self.rgb[t][c] += (rgb[c] - self.rgb[t][c]) * cover;
                }
                self.h[t] += (h - self.h[t]) * cover;
            }
        }
    }

    /// Light from the upper left on the relief, `strength` of it, and shade in what lies low.
    pub fn light(mut self, strength: f32, shade: f32) -> Self {
        let blurred = self.blurred(5);
        let at = |x: usize, y: usize| self.h[(x % SIDE) + (y % SIDE) * SIDE];
        let factor: Vec<f32> = (0..SIDE * SIDE)
            .map(|i| {
                let (x, y) = (i % SIDE, i / SIDE);
                let slope = [at(x + 1, y) - at(x + SIDE - 1, y), at(x, y + 1) - at(x, y + SIDE - 1)];
                // Falling to the lower right is away from the light.
                let lit = (0.6 * slope[0] + 0.8 * slope[1]) * strength;
                1.0 + lit.clamp(-0.35, 0.3) + (self.h[i] - blurred[i]).clamp(-0.4, 0.2) * shade
            })
            .collect();
        for (t, f) in self.rgb.iter_mut().zip(factor) {
            t.iter_mut().for_each(|v| *v *= f);
        }
        self
    }

    /// The height averaged over a square `r` texels each way.
    fn blurred(&self, r: usize) -> Vec<f32> {
        let mut out = self.h.clone();
        for (dx, dy) in [(1, 0), (0, 1)] {
            let from = out.clone();
            for (i, v) in out.iter_mut().enumerate() {
                let (x, y) = (i % SIDE, i / SIDE);
                let sum: f32 = (0..=2 * r).map(|k| from[(x + dx * (k + SIDE - r)) % SIDE + (y + dy * (k + SIDE - r)) % SIDE * SIDE]).sum();
                *v = sum / (2 * r + 1) as f32;
            }
        }
        out
    }

    /// In steps of 4 of 255: nobody sees them, and the file is a third the size.
    pub fn colour(&self) -> image::RgbImage {
        image::RgbImage::from_fn(SIDE as u32, SIDE as u32, |x, y| {
            image::Rgb(self.rgb[x as usize + y as usize * SIDE].map(|v| ((v / 4.0).round() * 4.0).clamp(0.0, 255.0) as u8))
        })
    }

    pub fn height(&self) -> image::GrayImage {
        image::GrayImage::from_fn(SIDE as u32, SIDE as u32, |x, y| image::Luma([((self.h[x as usize + y as usize * SIDE] * 32.0).round() * 8.0).clamp(0.0, 255.0) as u8]))
    }
}
