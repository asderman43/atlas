//! The far cards' atlas (`impostors.rs`): each kind's three habits, their full models with
//! their pictures, seen from [`VIEWS`] directions round them.
//!
//! The bake is a small CPU rasteriser, run at start-up on a thread a habit. It is
//! deterministic and testable, and its mips keep each view's alpha coverage, which mips
//! rendered on the GPU wouldn't.

use bevy::{
    asset::RenderAssetUsages,
    image::{ImageAddressMode, ImageFilterMode, ImageSampler, ImageSamplerDescriptor},
    prelude::*,
    render::render_resource::{Extent3d, TextureDimension, TextureFormat, TextureViewDescriptor, TextureViewDimension},
};

use super::{
    impostors::KINDS,
    models::library::{library, Library, Model, HABITS, LEAF, SEEDS, SIDE},
};

/// Directions each shape is baked from, evenly round it.
pub const VIEWS: usize = 8;
/// Texels per side of a view. Cards start past level 1 (about 240 units), where a tree is some
/// 35 px tall.
pub const TILE: usize = 64;
/// Samples per texel per axis in the bake: edges come out antialiased.
const SUPER: usize = 4;

/// The baked views: per layer ((kind × [`HABITS`] + habit) × [`VIEWS`] + view), mip 0 first,
/// RGBA8.
pub struct Atlas {
    /// Colour (stored as sRGB) and coverage.
    pub albedo: Vec<u8>,
    /// The face normal in card space (x right, y up, z toward the camera), as `n · ½ + ½`;
    /// alpha: the share of the texel that is leaf, which takes the tree's tint.
    pub normal: Vec<u8>,
    pub mips: u32,
    /// Per kind at scale 1: the card's half width and height. A view's texels span `−w..w`
    /// across and `0..h` up.
    pub extents: [Vec2; KINDS.len()],
}

/// One view's texel before packing: linear colour, coverage, leaf share, normal.
#[derive(Clone, Copy, Default)]
struct Texel {
    colour: Vec3,
    alpha: f32,
    leaf: f32,
    normal: Vec3,
}

/// A vertex turned toward a view.
#[derive(Clone, Copy)]
struct Corner {
    at: Vec3,
    uv: Vec2,
    occlusion: f32,
}

/// One view of a model: turned so the camera direction at azimuth `a` (from the tree,
/// `(sin a, 0, cos a)` in its frame) points along +z, then drawn looking down −z onto
/// `−e.x..e.x` × `0..e.y`, supersampled.
fn view(library: &Library, linear: &[f32; 256], model: &Model, a: f32, e: Vec2) -> Vec<Texel> {
    let n = TILE * SUPER;
    let turn = Quat::from_rotation_y(-a);
    let mut depth = vec![f32::NEG_INFINITY; n * n];
    let mut samples = vec![Texel::default(); n * n];
    let shape = &model.full;
    for t in shape.indices.as_chunks::<3>().0 {
        let v = t.map(|i| shape.vertices[usize::from(i)]);
        let q = v.map(|v| Corner { at: turn * v.position, uv: v.uv, occlusion: f32::from(v.ao) / 255.0 });
        let (picture, leaf) = (&library.texels[usize::from(v[0].layer)], v[0].flags & LEAF != 0);
        // Samples' centres: x across, y down from the top.
        let s = q.map(|c| Vec2::new((c.at.x + e.x) / (2.0 * e.x) * n as f32, (e.y - c.at.y) / e.y * n as f32));
        let mut face = (q[1].at - q[0].at).cross(q[2].at - q[0].at).normalize_or_zero();
        // Both sides are drawn: the one facing the camera.
        if face.z < 0.0 {
            face = -face;
        }
        let area = (s[1] - s[0]).perp_dot(s[2] - s[0]);
        if area.abs() < 1e-9 {
            continue;
        }
        let lo = s.iter().fold(Vec2::MAX, |m, v| m.min(*v)).floor().max(Vec2::ZERO);
        let hi = s.iter().fold(Vec2::MIN, |m, v| m.max(*v)).ceil().min(Vec2::splat(n as f32));
        for y in lo.y as usize..hi.y as usize {
            for x in lo.x as usize..hi.x as usize {
                let pt = Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
                let w0 = (s[2] - s[1]).perp_dot(pt - s[1]) / area;
                let w1 = (s[0] - s[2]).perp_dot(pt - s[2]) / area;
                let w2 = 1.0 - w0 - w1;
                if w0 < 0.0 || w1 < 0.0 || w2 < 0.0 {
                    continue;
                }
                let z = w0 * q[0].at.z + w1 * q[1].at.z + w2 * q[2].at.z;
                let i = y * n + x;
                if z <= depth[i] {
                    continue;
                }
                // The picture's texel there, repeated, not smoothed.
                let uv = q[0].uv * w0 + q[1].uv * w1 + q[2].uv * w2;
                let at = (uv.rem_euclid(Vec2::ONE) * SIDE as f32).as_uvec2().min(UVec2::splat(SIDE as u32 - 1));
                let texel = &picture[(at.y as usize * SIDE + at.x as usize) * 4..][..4];
                if texel[3] < 128 {
                    continue;
                }
                let occlusion = q[0].occlusion * w0 + q[1].occlusion * w1 + q[2].occlusion * w2;
                let colour = Vec3::new(linear[usize::from(texel[0])], linear[usize::from(texel[1])], linear[usize::from(texel[2])]) * occlusion;
                depth[i] = z;
                samples[i] = Texel { colour, alpha: 1.0, leaf: f32::from(u8::from(leaf)), normal: face };
            }
        }
    }
    // Down to texels: coverage, and the covered samples' mean.
    let mut out = vec![Texel::default(); TILE * TILE];
    for (i, t) in out.iter_mut().enumerate() {
        let (tx, ty) = (i % TILE, i / TILE);
        let mut sum = Texel::default();
        for sy in 0..SUPER {
            for sx in 0..SUPER {
                let s = samples[(ty * SUPER + sy) * n + tx * SUPER + sx];
                sum.colour += s.colour * s.alpha;
                sum.normal += s.normal * s.alpha;
                sum.leaf += s.leaf * s.alpha;
                sum.alpha += s.alpha;
            }
        }
        if sum.alpha > 0.0 {
            *t = Texel { colour: sum.colour / sum.alpha, alpha: sum.alpha / (SUPER * SUPER) as f32, leaf: sum.leaf / sum.alpha, normal: sum.normal.normalize_or_zero() };
        }
    }
    dilate(&mut out, TILE);
    out
}

/// Gives empty texels the colour and normal of a covered neighbour, a few rings out, so
/// filtering at the silhouette doesn't pull in black.
fn dilate(texels: &mut [Texel], size: usize) {
    for _ in 0..4 {
        let before = texels.to_vec();
        for y in 0..size {
            for x in 0..size {
                let i = y * size + x;
                if before[i].alpha > 0.0 || before[i].normal != Vec3::ZERO {
                    continue;
                }
                let mut sum = (Vec3::ZERO, Vec3::ZERO, 0.0, 0);
                for (dx, dy) in [(-1i32, 0i32), (1, 0), (0, -1), (0, 1)] {
                    let (nx, ny) = (x as i32 + dx, y as i32 + dy);
                    if nx < 0 || ny < 0 || nx >= size as i32 || ny >= size as i32 {
                        continue;
                    }
                    let t = before[ny as usize * size + nx as usize];
                    if t.alpha > 0.0 || t.normal != Vec3::ZERO {
                        sum = (sum.0 + t.colour, sum.1 + t.normal, sum.2 + t.leaf, sum.3 + 1);
                    }
                }
                if sum.3 > 0 {
                    texels[i].colour = sum.0 / sum.3 as f32;
                    texels[i].normal = sum.1.normalize_or_zero();
                    texels[i].leaf = sum.2 / sum.3 as f32;
                }
            }
        }
    }
}

/// The share of texels an alpha test at ½ keeps, with alpha scaled by `s`.
fn coverage(texels: &[Texel], s: f32) -> f32 {
    texels.iter().filter(|t| t.alpha * s >= 0.5).count() as f32 / texels.len() as f32
}

/// The next mip down: alpha-weighted means, then alpha scaled so the alpha test keeps the share
/// of texels it kept at mip 0 (`target`), or a far tree thins to nothing as its mips blur.
fn halve(texels: &[Texel], size: usize, target: f32) -> Vec<Texel> {
    let half = size / 2;
    let mut out: Vec<Texel> = (0..half * half)
        .map(|i| {
            let (x, y) = (i % half * 2, i / half * 2);
            let four = [texels[y * size + x], texels[y * size + x + 1], texels[(y + 1) * size + x], texels[(y + 1) * size + x + 1]];
            let a: f32 = four.iter().map(|t| t.alpha).sum();
            let weight = |t: &Texel| if a > 0.0 { t.alpha / a } else { 0.25 };
            Texel {
                colour: four.iter().map(|t| t.colour * weight(t)).sum(),
                alpha: a / 4.0,
                leaf: four.iter().map(|t| t.leaf * weight(t)).sum(),
                normal: four.iter().map(|t| t.normal * weight(t)).sum::<Vec3>().normalize_or_zero(),
            }
        })
        .collect();
    // Search the scale keeping the coverage (it grows with the scale).
    let (mut lo, mut hi) = (0.25f32, 4.0f32);
    for _ in 0..16 {
        let mid = 0.5 * (lo + hi);
        if coverage(&out, mid) < target {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    for t in &mut out {
        t.alpha = (t.alpha * hi).min(1.0);
    }
    out
}

/// One habit's views, with their mips: albedo, normal.
fn shape(library: &Library, linear: &[f32; 256], model: &Model, e: Vec2) -> (Vec<u8>, Vec<u8>) {
    let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    let (mut albedo, mut normal) = (Vec::new(), Vec::new());
    for v in 0..VIEWS {
        let a = v as f32 / VIEWS as f32 * std::f32::consts::TAU;
        let mut level = view(library, linear, model, a, e);
        let target = coverage(&level, 1.0);
        let mut size = TILE;
        loop {
            for t in &level {
                albedo.extend(t.colour.to_array().map(|v| byte(Srgba::gamma_function_inverse(v.clamp(0.0, 1.0)))));
                albedo.push(byte(t.alpha));
                normal.extend((t.normal * 0.5 + 0.5).to_array().map(byte));
                normal.push(byte(t.leaf));
            }
            if size == 1 {
                break;
            }
            level = halve(&level, size, target);
            size /= 2;
        }
    }
    (albedo, normal)
}

/// Bakes every kind's habits from every view, with mips. A habit shows as its first seed.
pub fn bake() -> Atlas {
    let library = library();
    let linear: [f32; 256] = std::array::from_fn(|i| Srgba::gamma_function(i as f32 / 255.0));
    // One card size a kind, whatever the habit: the widest and the tallest.
    let extents: [Vec2; KINDS.len()] = std::array::from_fn(|k| {
        (0..HABITS).map(|h| library.model(KINDS[k], h * SEEDS)).fold(Vec2::ZERO, |e, m| e.max(Vec2::new(m.radius, m.top) * 1.02))
    });
    let (mut albedo, mut normal) = (Vec::new(), Vec::new());
    std::thread::scope(|scope| {
        let linear = &linear;
        let jobs: Vec<_> = KINDS
            .iter()
            .enumerate()
            .flat_map(|(k, &kind)| (0..HABITS).map(move |h| (k, kind, h)))
            .map(|(k, kind, h)| scope.spawn(move || shape(library, linear, library.model(kind, h * SEEDS), extents[k])))
            .collect();
        for job in jobs {
            let (a, n) = job.join().expect("the card bake");
            albedo.extend(a);
            normal.extend(n);
        }
    });
    Atlas { albedo, normal, mips: TILE.ilog2() + 1, extents }
}

/// The atlas's two texture arrays (albedo, normal), mipped, clamped.
pub fn atlas_images(atlas: &Atlas) -> (Image, Image) {
    let make = |data: &[u8], format: TextureFormat| {
        let mut image = Image::new_fill(
            Extent3d { width: TILE as u32, height: TILE as u32, depth_or_array_layers: (KINDS.len() * HABITS * VIEWS) as u32 },
            TextureDimension::D2,
            &[0, 0, 0, 0],
            format,
            RenderAssetUsages::RENDER_WORLD,
        );
        image.texture_descriptor.mip_level_count = atlas.mips;
        image.data = Some(data.to_vec());
        image.texture_view_descriptor = Some(TextureViewDescriptor { dimension: Some(TextureViewDimension::D2Array), ..default() });
        // Hard texels near their own size, as the models'; smooth where they shrink.
        image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
            address_mode_u: ImageAddressMode::ClampToEdge,
            address_mode_v: ImageAddressMode::ClampToEdge,
            mag_filter: ImageFilterMode::Nearest,
            min_filter: ImageFilterMode::Linear,
            mipmap_filter: ImageFilterMode::Linear,
            ..default()
        });
        image
    };
    (make(&atlas.albedo, TextureFormat::Rgba8UnormSrgb), make(&atlas.normal, TextureFormat::Rgba8Unorm))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_atlas_holds_every_view_with_its_coverage() {
        let atlas = bake();
        let per_layer: usize = (0..atlas.mips).map(|m| (TILE >> m).pow(2) * 4).sum();
        assert_eq!(atlas.albedo.len(), per_layer * KINDS.len() * HABITS * VIEWS);
        assert_eq!(atlas.normal.len(), atlas.albedo.len());
        for (k, kind) in KINDS.iter().enumerate() {
            assert!(atlas.extents[k].x > 0.0 && atlas.extents[k].y > 0.0, "{kind:?}");
            for v in 0..HABITS * VIEWS {
                let layer = &atlas.albedo[(k * HABITS * VIEWS + v) * per_layer..][..per_layer];
                // Mip 0: the tree shows, and never fills the whole tile.
                let kept = |texels: &[u8]| texels.chunks(4).filter(|t| t[3] >= 128).count() as f32 / (texels.len() / 4) as f32;
                let base = kept(&layer[..TILE * TILE * 4]);
                assert!(base > 0.01 && base < 0.95, "{kind:?} view {v}: {base}");
                // Mip 3 (8 × 8) keeps about the same share: far trees don't thin out.
                let off: usize = (0..3).map(|m| (TILE >> m).pow(2) * 4).sum();
                let m3 = kept(&layer[off..off + (TILE >> 3).pow(2) * 4]);
                assert!((m3 - base).abs() < 0.2, "{kind:?} view {v}: {base} → {m3}");
            }
        }
        // Normals face the camera (z ≥ 0, stored ≥ 128) where covered.
        let base = &atlas.normal[..TILE * TILE * 4];
        let alpha = &atlas.albedo[..TILE * TILE * 4];
        assert!(base.chunks(4).zip(alpha.chunks(4)).filter(|(_, a)| a[3] >= 128).all(|(n, _)| n[2] >= 127));
    }
}
