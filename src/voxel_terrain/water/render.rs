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

use super::mesh::WaterMesh;

/// Streaks along the flow: `v` runs with it, so the texture's streaks
/// (along v) line up with the current; falls get `v` = −y.
pub fn water_bevy_mesh(m: &WaterMesh, offset: Vec3, tint: [f32; 4]) -> Mesh {
    let uvs: Vec<[f32; 2]> = m
        .positions
        .iter()
        .zip(&m.flow)
        .zip(&m.normals)
        .map(|((p, f), n)| {
            let p = *p + offset;
            if n.y.abs() < 0.5 {
                // A curtain: along its face, down.
                let along = if n.x.abs() > n.z.abs() { p.z } else { p.x };
                [along * 0.5, -p.y * 0.25]
            } else {
                let d = Vec2::new(f.x, f.z);
                if d.length() < 0.1 {
                    [p.x * 0.25, p.z * 0.25]
                } else {
                    let d = d.normalize();
                    let side = Vec2::new(-d.y, d.x);
                    [Vec2::new(p.x, p.z).dot(side) * 0.5, Vec2::new(p.x, p.z).dot(d) * 0.25]
                }
            }
        })
        .collect();
    let colors = vec![tint; m.positions.len()];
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

