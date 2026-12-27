//! The leaf and bark pictures as one texture array, with mips that keep a cut-out's coverage:
//! averaged alone, leaves thin to nothing with distance. Sampled without smoothing.

use bevy::{
    asset::RenderAssetUsages,
    image::{ImageAddressMode, ImageFilterMode, ImageSampler, ImageSamplerDescriptor},
    prelude::*,
    render::render_resource::{Extent3d, TextureDimension, TextureFormat, TextureViewDescriptor, TextureViewDimension},
};

use super::library::{Library, SIDE};

/// The share of texels an alpha test at ½ keeps, with alpha scaled by `s`.
fn coverage(texels: &[[f32; 4]], s: f32) -> f32 {
    texels.iter().filter(|t| t[3] * s >= 0.5).count() as f32 / texels.len() as f32
}

/// The next mip down: colours averaged by their alpha (in linear light), then alpha scaled so
/// the test keeps the share it kept at mip 0.
fn halve(texels: &[[f32; 4]], size: usize, target: f32) -> Vec<[f32; 4]> {
    let half = size / 2;
    let mut out: Vec<[f32; 4]> = (0..half * half)
        .map(|i| {
            let (x, y) = (i % half * 2, i / half * 2);
            let four = [texels[y * size + x], texels[y * size + x + 1], texels[(y + 1) * size + x], texels[(y + 1) * size + x + 1]];
            let a: f32 = four.iter().map(|t| t[3]).sum();
            let weight = |t: &[f32; 4]| if a > 0.0 { t[3] / a } else { 0.25 };
            let channel = |c: usize| four.iter().map(|t| t[c] * weight(t)).sum::<f32>();
            [channel(0), channel(1), channel(2), a / 4.0]
        })
        .collect();
    // Opaque pictures stay so.
    if target < 1.0 {
        let (mut lo, mut hi) = (0.25f32, 4.0f32);
        for _ in 0..16 {
            let mid = 0.5 * (lo + hi);
            if coverage(&out, mid) < target {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        out.iter_mut().for_each(|t| t[3] = (t[3] * hi).min(1.0));
    }
    out
}

/// A picture's mips, one after another, as sRGB bytes.
fn mips(texels: &[u8]) -> Vec<u8> {
    let linear = |v: u8| Srgba::gamma_function(f32::from(v) / 255.0);
    let mut level: Vec<[f32; 4]> = texels.as_chunks::<4>().0.iter().map(|t| [linear(t[0]), linear(t[1]), linear(t[2]), f32::from(t[3]) / 255.0]).collect();
    let target = coverage(&level, 1.0);
    let mut out = texels.to_vec();
    let mut size = SIDE;
    while size > 1 {
        level = halve(&level, size, target);
        size /= 2;
        for t in &level {
            out.extend([t[0], t[1], t[2]].map(|v| (Srgba::gamma_function_inverse(v) * 255.0).round() as u8));
            out.push((t[3] * 255.0).round() as u8);
        }
    }
    out
}

/// The array the model material reads: a layer a picture.
pub fn array(library: &Library) -> Image {
    let mut image = Image::new_fill(
        Extent3d { width: SIDE as u32, height: SIDE as u32, depth_or_array_layers: library.texels.len() as u32 },
        TextureDimension::D2,
        &[0, 0, 0, 0],
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.texture_descriptor.mip_level_count = SIDE.ilog2() + 1;
    image.data = Some(library.texels.iter().flat_map(|t| mips(t)).collect());
    image.texture_view_descriptor = Some(TextureViewDescriptor { dimension: Some(TextureViewDimension::D2Array), ..default() });
    // Hard texels. Bark repeats round and up its trunk.
    image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::Repeat,
        address_mode_v: ImageAddressMode::Repeat,
        mag_filter: ImageFilterMode::Nearest,
        min_filter: ImageFilterMode::Nearest,
        mipmap_filter: ImageFilterMode::Nearest,
        ..default()
    });
    image
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::foliage::models::library::library;

    #[test]
    fn leaves_keep_their_share_of_texels_down_the_mips() {
        for (name, texels) in library().pictures.iter().zip(&library().texels) {
            let kept = |t: &[u8]| t.as_chunks::<4>().0.iter().filter(|t| t[3] >= 128).count() as f32 / (t.len() / 4) as f32;
            let all = mips(texels);
            assert_eq!(all.len(), (0..=SIDE.ilog2()).map(|m| (SIDE >> m).pow(2) * 4).sum::<usize>());
            // Mip 3 is 16 by 16.
            let at: usize = (0..3).map(|m| (SIDE >> m).pow(2) * 4).sum();
            let (whole, small) = (kept(texels), kept(&all[at..at + 16 * 16 * 4]));
            assert!((whole - small).abs() < 0.2, "{name}: {whole} to {small}");
        }
    }
}
