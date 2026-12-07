//! Drawing the water mesh the 2004 way: a tiling texture of streaks,
//! world-space UVs with `v` along the flow (down on falls), scrolled by one
//! UV transform on the material.

use bevy::{
    asset::RenderAssetUsages,
    image::{ImageAddressMode, ImageSampler, ImageSamplerDescriptor},
    prelude::*,
    render::{
        mesh::{Indices, PrimitiveTopology},
        render_resource::{Extent3d, TextureDimension, TextureFormat},
    },
};

use super::film::FilmMesh;

/// UVs with `v` running downstream everywhere, so one scroll of `v` moves
/// every stream its own way (`docs/moving-water.md` R9), chosen per
/// triangle: on sheets and steep film `v` follows height (down), `u` the
/// horizontal; on gentle film `v` follows the triangle's flow. Alpha (the
/// film's fade at its edges and lips) goes in the vertex colour.
pub fn water_bevy_mesh(m: &FilmMesh, offset: Vec3, tint: [f32; 4]) -> Mesh {
    let mut uvs = vec![[0.0f32; 2]; m.positions.len()];
    for t in m.indices.chunks(3) {
        let [a, b, c] = [t[0], t[1], t[2]].map(|i| i as usize);
        let n = m.normals[a];
        let flow = m.flow[a] + m.flow[b] + m.flow[c];
        let d = Vec2::new(flow.x, flow.z);
        for i in [a, b, c] {
            let p = m.positions[i] + offset;
            uvs[i] = if m.sheet[i] || n.y.abs() < 0.85 {
                let along = if n.x.abs() > n.z.abs() { p.z } else { p.x };
                [along * 0.5, -p.y * 0.35]
            } else if d.length() < 0.1 {
                [p.x * 0.25, p.z * 0.25]
            } else {
                let d = d.normalize();
                let side = Vec2::new(-d.y, d.x);
                [Vec2::new(p.x, p.z).dot(side) * 0.5, Vec2::new(p.x, p.z).dot(d) * 0.25]
            };
        }
    }
    let colors: Vec<[f32; 4]> = m.alpha.iter().map(|&a| [tint[0], tint[1], tint[2], tint[3] * a]).collect();
    Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default())
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, m.positions.iter().map(|p| *p + offset).collect::<Vec<_>>())
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, m.normals.clone())
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uvs)
        .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, colors)
        .with_inserted_indices(Indices::U32(m.indices.clone()))
}

/// A tiling texture of soft streaks along v, with some ripples.
pub fn water_texture() -> Image {
    let n = 128;
    let mut data = Vec::with_capacity(n * n * 4);
    for y in 0..n {
        for x in 0..n {
            let u = x as f32 / n as f32 * std::f32::consts::TAU;
            let v = y as f32 / n as f32 * std::f32::consts::TAU;
            let streak = (u * 3.0 + (v * 2.0).sin() * 0.6).sin() * 0.5 + (u * 7.0 + v.sin()).sin() * 0.25;
            let ripple = (v * 4.0 + (u * 2.0).sin()).sin() * 0.15;
            let t = (0.5 + 0.5 * (streak + ripple)).clamp(0.0, 1.0);
            let c = [0.16 + 0.6 * t.powi(4), 0.38 + 0.5 * t.powi(4), 0.62 + 0.35 * t.powi(3)];
            data.extend(c.map(|c| (c.clamp(0.0, 1.0) * 255.0) as u8));
            data.push(255);
        }
    }
    let mut image = Image::new(
        Extent3d { width: n as u32, height: n as u32, depth_or_array_layers: 1 },
        TextureDimension::D2,
        data,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::default(),
    );
    image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::Repeat,
        address_mode_v: ImageAddressMode::Repeat,
        ..ImageSamplerDescriptor::linear()
    });
    image
}

