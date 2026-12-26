//! The terrain textures as the code makes them: 32×32 texels with a small
//! palette per material. The game drew these before it had files
//! (`sources.rs`); now a material is drawn so when its file is missing.
//!
//! Alpha is a **height map** (grass blades and pebbles high, stone joints
//! low). `terrain.wgsl` blends materials by it: where two meet, the taller
//! texel wins, so grass tufts poke through dirt instead of the two averaging
//! into mud.

use bevy::{
    asset::RenderAssetUsages,
    image::{ImageAddressMode, ImageFilterMode, ImageSampler, ImageSamplerDescriptor},
    prelude::*,
    render::render_resource::{Extent3d, TextureDimension, TextureFormat, TextureViewDescriptor, TextureViewDimension},
};

use atlas_world::noise::hash;

/// Texels per side.
pub const SIZE: u32 = 32;

/// Materials, in [`Material::channel`](atlas_voxel::Material::channel)
/// order.
pub const MATERIALS: u32 = 8;

/// Variants per material: the same palette and character, drawn with other
/// seeds (and, for grass, with or without flowers). `terrain.wgsl` picks one
/// per patch of ground, together with a rotation and an offset, so no two
/// neighbouring patches repeat.
pub const VARIANTS: u32 = 4;

/// Array layers: material `m`'s variant `v` is layer `m * VARIANTS + v`.
pub const LAYERS: u32 = MATERIALS * VARIANTS;

fn palette(material: u32) -> &'static [[u8; 3]] {
    match material {
        // Greens, a bright blade tip, then two flower colours.
        0 => &[[62, 122, 48], [78, 142, 56], [96, 160, 62], [52, 104, 44], [118, 176, 72], [236, 214, 92], [238, 236, 226]],
        1 => &[[112, 78, 50], [128, 92, 58], [96, 66, 44], [142, 108, 70], [84, 58, 40], [70, 52, 38]],
        2 => &[[214, 196, 140], [226, 210, 156], [200, 180, 126], [236, 222, 172], [188, 166, 116]],
        3 => &[[118, 118, 124], [132, 132, 138], [100, 100, 108], [148, 146, 150], [84, 84, 92], [126, 122, 116]],
        // Deep stone: the same slabs, darker and bluer.
        4 => &[[70, 72, 84], [80, 82, 96], [58, 60, 72], [92, 94, 108], [44, 46, 56], [74, 72, 80]],
        // Snow: white with blue shade and a glint.
        5 => &[[236, 240, 246], [246, 248, 252], [224, 230, 242], [214, 222, 238], [255, 255, 255]],
        // Gravel: mixed greys and browns, dark gaps.
        6 => &[[126, 120, 112], [146, 140, 130], [104, 98, 92], [160, 150, 134], [84, 78, 72], [116, 108, 96], [62, 58, 54]],
        // Moss: deep greens, a yellow-green highlight, dark soil.
        _ => &[[54, 92, 46], [66, 108, 50], [44, 78, 40], [96, 130, 58], [36, 58, 34], [58, 70, 44]],
    }
}

/// A hash of a texel position and a seed, in 0..100.
fn roll(x: u32, y: u32, seed: u32) -> u32 {
    (hash(x.wrapping_mul(73_856_093) ^ y.wrapping_mul(19_349_663) ^ seed.wrapping_mul(83_492_791)) >> 8) % 100
}

/// Tileable value noise over the texture, `cells` lattice cells across.
fn tile_noise(x: u32, y: u32, cells: u32, seed: u32) -> f32 {
    let lattice = |i: u32, j: u32| (hash((i % cells) * 31 + (j % cells) * 977 + seed * 7919) >> 8) as f32 / (1u32 << 24) as f32;
    let step = SIZE as f32 / cells as f32;
    let (u, v) = (x as f32 / step, y as f32 / step);
    let (i, j) = (u.floor() as u32, v.floor() as u32);
    let (tu, tv) = (u.fract(), v.fract());
    let (tu, tv) = (tu * tu * (3.0 - 2.0 * tu), tv * tv * (3.0 - 2.0 * tv));
    let top = lattice(i, j) * (1.0 - tu) + lattice(i + 1, j) * tu;
    let bottom = lattice(i, j + 1) * (1.0 - tu) + lattice(i + 1, j + 1) * tu;
    top * (1.0 - tv) + bottom * tv
}

/// Tileable cells around jittered points, `cells` across: the nearest
/// point's index, the next nearest's, and how far the texel is from the
/// border between them (in texels).
fn tile_cells(x: u32, y: u32, cells: u32, seed: u32) -> (u32, u32, f32) {
    let step = SIZE as f32 / cells as f32;
    let p = Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
    let (cx, cy) = ((p.x / step) as i32, (p.y / step) as i32);
    let (mut d1, mut d2, mut id, mut id2) = (f32::MAX, f32::MAX, 0, 0);
    for j in cy - 1..=cy + 1 {
        for i in cx - 1..=cx + 1 {
            let (wi, wj) = (i.rem_euclid(cells as i32) as u32, j.rem_euclid(cells as i32) as u32);
            let k = wi + wj * cells;
            let h = hash(k.wrapping_mul(2_654_435_761) ^ seed.wrapping_mul(40_503));
            let jitter = Vec2::new((h & 0xffff) as f32 / 65_535.0, (h >> 16) as f32 / 65_535.0);
            let q = (Vec2::new(i as f32, j as f32) + 0.15 + 0.7 * jitter) * step;
            let d = p.distance(q);
            if d < d1 {
                (d2, id2) = (d1, id);
                d1 = d;
                id = k;
            } else if d < d2 {
                (d2, id2) = (d, k);
            }
        }
    }
    (id, id2, (d2 - d1) * 0.5)
}

/// One texel of a material's variant: an index into its palette, and its
/// height in [0, 1].
fn texel(material: u32, variant: u32, x: u32, y: u32) -> (usize, f32) {
    let seed = material * 31 + variant * 1009 + 1;
    let rnd = roll(x, y, seed);
    let n = tile_noise(x, y, 8, seed);
    match material {
        // Grass: mottled greens with bright blade tips, which stand tallest.
        // Variants differ in clumping; the last has a few flowers.
        0 => {
            let clump = tile_noise(x, y, 4, seed + 7);
            let tips = 4 + (clump * 8.0) as u32;
            if variant == VARIANTS - 1 && rnd < 2 {
                (5 + (roll(y, x, seed) % 2) as usize, 1.0)
            } else if rnd < tips {
                (4, 1.0)
            } else if rnd < tips + 9 {
                (3, 0.8)
            } else if n > 0.6 {
                (2, 0.65)
            } else if n > 0.4 {
                (1, 0.5)
            } else {
                (0, 0.35)
            }
        }
        // Dirt: browns with pebbles standing out; darker damp patches.
        1 => {
            // Damp patches only a shade darker: the darkest brown made
            // blobs that repeated visibly from tile to tile.
            let damp = tile_noise(x, y, 4, seed + 3) > 0.66;
            if rnd < 3 + variant {
                (3, 0.75)
            } else if rnd < 8 + variant {
                (4, 0.6)
            } else if damp {
                (2, 0.2)
            } else if n > 0.55 {
                (1, 0.4)
            } else if n < 0.35 {
                (2, 0.15)
            } else {
                (0, 0.3)
            }
        }
        // Sand: pale, fine grain, low and flat, in faint ripples.
        2 => {
            let ripple = ((x as f32 + 6.0 * n) * std::f32::consts::TAU * 3.0 / SIZE as f32).sin() > 0.55;
            let h = 0.15 + 0.2 * n;
            if rnd < 10 {
                (4, h)
            } else if rnd < 22 || ripple {
                (3, h + 0.05)
            } else if n > 0.55 {
                (1, h)
            } else if n < 0.4 {
                (2, h)
            } else {
                (0, h)
            }
        }
        // Snow: soft drifts, low relief, a glint here and there. Stands
        // over what it meets only a little: it lies on, not in.
        5 => {
            let drift = tile_noise(x, y, 4, seed + 5);
            let h = 0.45 + 0.25 * drift;
            if rnd < 2 {
                (4, h + 0.1)
            } else if drift < 0.22 {
                (3, h)
            } else if n < 0.38 {
                (2, h)
            } else if n > 0.62 {
                (1, h)
            } else {
                (0, h)
            }
        }
        // Gravel: pebbles of a few tones around jittered points, dark
        // between them; pebbles high, gaps low.
        6 => {
            let (a, _, edge) = tile_cells(x, y, 6, seed);
            let tone = [0, 1, 2, 3, 5, 0, 1, 3][(hash(a ^ seed) % 8) as usize];
            if edge < 0.45 {
                (6, 0.1)
            } else if edge < 0.95 {
                (4, 0.45)
            } else {
                (tone, 0.6 + 0.25 * n)
            }
        }
        // Moss: a soft pile of greens with highlights, low soil between.
        7 => {
            let pile = tile_noise(x, y, 6, seed + 9);
            if rnd < 6 {
                (3, 0.9)
            } else if pile < 0.3 {
                (if rnd < 50 { 4 } else { 5 }, 0.2)
            } else if n > 0.6 {
                (1, 0.7)
            } else if n < 0.38 {
                (2, 0.55)
            } else {
                (0, 0.6)
            }
        }
        // Stone (and deep stone, in its own palette): rock between a few
        // cracks. Cells around jittered points,
        // but only some of their borders crack (each border by its own
        // hash), so cells merge into slabs of many sizes and shapes: a
        // uniform grid of cracked cells reads as cobbles, not rock. Shade
        // follows broad noise across the merged slabs, bevelled at a crack.
        _ => {
            let (a, b, edge) = tile_cells(x, y, if material == 4 { 3 } else { 4 + variant % 2 }, seed);
            let border = hash(a.min(b).wrapping_mul(2_246_822_519) ^ a.max(b).wrapping_mul(3_266_489_917) ^ seed);
            let cracked = border % 100 < 45;
            let edge = if cracked { edge } else { f32::MAX };
            let bevel = (edge / 2.5).min(1.0);
            let broad = tile_noise(x, y, 2, seed + 11);
            let h = (0.35 + 0.3 * n) + 0.3 * bevel;
            // A crack is a one-texel line, shaded on one side of it and
            // caught by light on the other (which side is fixed per border):
            // shading both sides made thick dark worms that read as camo.
            let shaded = (a < b) == (border & 0x100 == 0);
            // Slab faces take their tone from broad noise, with a speckle
            // only now and then: per-texel tones speckled every slab alike.
            let tone = if broad > 0.6 {
                1
            } else if broad < 0.38 {
                5
            } else {
                0
            };
            if edge < 0.36 {
                (4, 0.05)
            } else if edge < 1.0 {
                (if shaded { 2 } else { 3 }, h)
            } else if rnd < 3 {
                (2, h)
            } else if rnd < 6 || (n > 0.74 && tone != 1) {
                (3, h)
            } else {
                (tone, h)
            }
        }
    }
}

/// Material `material`'s first variant: `SIZE`² texels of RGBA8.
pub fn tile(material: u32) -> Vec<u8> {
    let pal = palette(material);
    (0..SIZE * SIZE)
        .flat_map(|i| {
            let (k, h) = texel(material, 0, i % SIZE, i / SIZE);
            let [r, g, b] = pal[k];
            [r, g, b, (h * 255.0).round() as u8]
        })
        .collect()
}

/// Builds the texture array, mipmapped.
pub fn terrain_textures() -> Image {
    let mips = SIZE.ilog2() + 1;
    let mut data = Vec::new();
    for layer in 0..LAYERS {
        let (material, variant) = (layer / VARIANTS, layer % VARIANTS);
        let pal = palette(material);
        let mut level: Vec<[f32; 4]> = (0..SIZE * SIZE)
            .map(|i| {
                let (k, h) = texel(material, variant, i % SIZE, i / SIZE);
                // Average mips in linear space; height is linear already.
                let c = pal[k].map(|v| (v as f32 / 255.0).powf(2.2));
                [c[0], c[1], c[2], h]
            })
            .collect();
        let mut size = SIZE;
        for _ in 0..mips {
            for c in &level {
                for v in &c[..3] {
                    data.push((v.powf(1.0 / 2.2) * 255.0).round() as u8);
                }
                data.push((c[3] * 255.0).round() as u8);
            }
            if size == 1 {
                break;
            }
            let half = size / 2;
            level = (0..half * half)
                .map(|i| {
                    let (x, y) = (i % half * 2, i / half * 2);
                    let at = |dx: u32, dy: u32| level[((y + dy) * size + x + dx) as usize];
                    let mut sum = [0.0; 4];
                    for c in [at(0, 0), at(1, 0), at(0, 1), at(1, 1)] {
                        for k in 0..4 {
                            sum[k] += c[k] / 4.0;
                        }
                    }
                    sum
                })
                .collect();
            size = half;
        }
    }

    // `Image::new` only takes the base level, so fill in the struct.
    let mut image = Image::new_fill(
        Extent3d { width: SIZE, height: SIZE, depth_or_array_layers: LAYERS },
        TextureDimension::D2,
        &[0, 0, 0, 255],
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.texture_descriptor.mip_level_count = mips;
    image.data = Some(data);
    image.texture_view_descriptor = Some(TextureViewDescriptor {
        dimension: Some(TextureViewDimension::D2Array),
        ..default()
    });
    image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::Repeat,
        address_mode_v: ImageAddressMode::Repeat,
        // Linear: `terrain.wgsl` keeps texels hard-edged itself (its `tap`),
        // without nearest filtering's shimmer.
        mag_filter: ImageFilterMode::Linear,
        min_filter: ImageFilterMode::Linear,
        mipmap_filter: ImageFilterMode::Linear,
        ..default()
    });
    image
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_array_has_every_layer_and_mip() {
        let image = terrain_textures();
        let mut texels = 0;
        let mut s = SIZE;
        loop {
            texels += s * s;
            if s == 1 {
                break;
            }
            s /= 2;
        }
        assert_eq!(image.data.as_ref().unwrap().len() as u32, texels * LAYERS * 4);
    }
}
