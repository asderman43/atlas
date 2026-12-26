//! What changes slowly over the land, in one small picture that wraps round:
//! `terrain.wgsl` reads it once a pixel instead of working noise out there.
//!
//! `SIDE`² texels over `UNITS` world units, plain 8-bit channels with mips:
//! - red: patches lighter and darker, some 30 units wide: `0.75 + 0.5 · red` times the colour;
//! - green: a ragged line, some 9 units: where steep grass turns to dirt, how strata waver;
//! - blue: how dry grass is;
//! - alpha: how badlands' bands wave.

use bevy::{
    asset::RenderAssetUsages,
    prelude::*,
    render::render_resource::{Extent3d, TextureDimension, TextureFormat},
};

use atlas_world::noise::hash;

/// Texels a side.
pub const SIDE: usize = 256;
/// World units one copy covers.
pub const UNITS: f32 = 512.0;

/// Bytes with every mip.
pub const BYTES: usize = {
    let (mut side, mut sum) = (SIDE, 0);
    while side > 0 {
        sum += side * side * 4;
        side /= 2;
    }
    sum
};

/// The texels, mips after one another.
pub fn make() -> Vec<u8> {
    // Cells a copy, over the old noise's: 32 units, 9, 42, and 55 with 13.
    let layers = [layer(16, 0.65, 33, 0.35, 1), layer(57, 0.65, 116, 0.35, 2), layer(12, 0.65, 25, 0.35, 3), layer(9, 0.714, 39, 0.286, 4)];
    let mut out = Vec::with_capacity(BYTES);
    for i in 0..SIDE * SIDE {
        let [patches, ragged, dry, bands] = layers.each_ref().map(|layer| layer[i]);
        // Stretched to fill the range, but for the bands'.
        let [patches, ragged, dry] = [patches, ragged, dry].map(|v| smoothstep(0.25, 0.75, v));
        let brightness = 0.79 + 0.26 * patches + 0.1 * ragged;
        for v in [(brightness - 0.75) / 0.5, ragged, smoothstep(0.55, 0.9, dry), bands] {
            out.push((v * 255.0).round() as u8);
        }
    }
    let (mut from, mut side) = (0, SIDE);
    while side > 1 {
        let half = side / 2;
        for i in 0..half * half {
            let at = from + (i / half * 2 * side + i % half * 2) * 4;
            for c in 0..4 {
                let sum: u32 = [at, at + 4, at + side * 4, at + side * 4 + 4].iter().map(|t| out[t + c] as u32).sum();
                out.push(((sum + 2) / 4) as u8);
            }
        }
        from += side * side * 4;
        side = half;
    }
    out
}

fn smoothstep(lo: f32, hi: f32, v: f32) -> f32 {
    let t = ((v - lo) / (hi - lo)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Two octaves of value noise, `a` and `b` cells across, weighted.
fn layer(a: usize, wa: f32, b: usize, wb: f32, seed: u32) -> Vec<f32> {
    let (a, b) = (octave(a, seed * 2), octave(b, seed * 2 + 1));
    a.iter().zip(&b).map(|(a, b)| a * wa + b * wb).collect()
}

fn octave(cells: usize, seed: u32) -> Vec<f32> {
    let lattice: Vec<f32> = (0..cells * cells).map(|i| (hash(hash(i as u32) ^ seed.wrapping_mul(2_654_435_761)) >> 8) as f32 / 16_777_215.0).collect();
    // The same along every row and column.
    let steps: Vec<(usize, usize, f32)> = (0..SIDE)
        .map(|i| {
            let p = (i as f32 + 0.5) * cells as f32 / SIDE as f32;
            let f = p.fract();
            (p as usize % cells, (p as usize + 1) % cells, f * f * f * (f * (f * 6.0 - 15.0) + 10.0))
        })
        .collect();
    let mut out = Vec::with_capacity(SIDE * SIDE);
    for &(j, k, v) in &steps {
        let row: Vec<f32> = (0..cells).map(|i| lattice[j * cells + i] * (1.0 - v) + lattice[k * cells + i] * v).collect();
        out.extend(steps.iter().map(|&(i, next, u)| row[i] * (1.0 - u) + row[next] * u));
    }
    out
}

/// The image, for the GPU alone. It is read with the materials' sampler, which wraps.
pub fn image(texels: Vec<u8>) -> Image {
    debug_assert_eq!(texels.len(), BYTES);
    let size = Extent3d { width: SIDE as u32, height: SIDE as u32, depth_or_array_layers: 1 };
    let mut image = Image::new_fill(size, TextureDimension::D2, &[0; 4], TextureFormat::Rgba8Unorm, RenderAssetUsages::RENDER_WORLD);
    image.texture_descriptor.mip_level_count = SIDE.ilog2() + 1;
    image.data = Some(texels);
    image
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_wraps_and_fills_its_range() {
        let texels = make();
        assert_eq!(texels.len(), BYTES);
        let at = |x: usize, y: usize, c: usize| texels[(x + y * SIDE) * 4 + c] as i32;
        for c in 0..4 {
            // Over the edge no more changes than between any two neighbours.
            let step = |a: i32, b: i32| (a - b).abs();
            let within = (1..SIDE).flat_map(|x| (0..SIDE).map(move |y| (x, y))).map(|(x, y)| step(at(x, y, c), at(x - 1, y, c))).max().unwrap();
            let over = (0..SIDE).map(|y| step(at(0, y, c), at(SIDE - 1, y, c))).max().unwrap();
            assert!(over <= within, "channel {c}: {over} over the edge, {within} within");
            let values: Vec<i32> = (0..SIDE * SIDE).map(|i| at(i % SIDE, i / SIDE, c)).collect();
            let [least, most] = [*values.iter().min().unwrap(), *values.iter().max().unwrap()];
            // Brightness: 0.79 to 1.15.
            let whole = if c == 0 { 35..=190 } else { 40..=215 };
            assert!(least <= *whole.start() + 5 && most >= *whole.end() - 5, "channel {c}: {least} to {most}");
        }
    }
}
