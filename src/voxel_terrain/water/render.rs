//! Drawing the water film (`assets/shaders/water.wgsl`): Bevy's PBR with
//! the shading done in the shader, which has
//! - ripples: two layers of noise scrolled downstream, as a normal map;
//! - a sky reflection by fresnel;
//! - foam on falls and fast water;
//! - a fade at the film's dry edges.
//!
//! The ripples are noise in world space, carried along the flow, so they
//! run on across triangles whatever their faces. Per vertex, smoothed over
//! the triangles meeting at its point:
//! - UV 0: the flow's x and z, UV 1: its y (down on falls) and 0 (the
//!   flow is a unit vector, or zero where the water is still);
//! - colour r: falling (1 on sheets and walls), g: moving, a: the film's
//!   alpha.

use bevy::{
    asset::RenderAssetUsages,
    pbr::{ExtendedMaterial, MaterialExtension},
    platform::collections::HashMap,
    prelude::*,
    render::{
        mesh::{Indices, PrimitiveTopology},
        render_resource::{AsBindGroup, ShaderRef},
    },
};

use super::film::FilmMesh;

/// The water's material: [`StandardMaterial`] for the lighting, shaded by
/// `water.wgsl`.
pub type WaterMaterial = ExtendedMaterial<StandardMaterial, WaterExtension>;

#[derive(Asset, AsBindGroup, Reflect, Debug, Clone)]
pub struct WaterExtension {
    /// rgb: the water's own colour (linear); a: how opaque still, flat
    /// water is when looked straight down into.
    #[uniform(100)]
    pub colour: Vec4,
    /// rgb: the sky it reflects (linear; the fog colour follows the day);
    /// w: how fast the ripples move (0 holds them still: screenshot runs).
    #[uniform(101)]
    pub sky: Vec4,
}

impl MaterialExtension for WaterExtension {
    fn fragment_shader() -> ShaderRef {
        "shaders/water.wgsl".into()
    }
}

/// The water material, ripples moving unless `still`.
pub fn water_material(still: bool) -> WaterMaterial {
    WaterMaterial {
        base: StandardMaterial {
            base_color: Color::WHITE,
            alpha_mode: AlphaMode::Blend,
            perceptual_roughness: 0.08,
            reflectance: 0.5,
            cull_mode: None,
            double_sided: true,
            ..default()
        },
        extension: WaterExtension { colour: Vec4::new(0.06, 0.42, 0.62, 0.62), sky: Vec4::new(0.62, 0.77, 0.94, if still { 0.0 } else { 1.0 }) },
    }
}

/// The film's Bevy mesh, `offset` added to its positions. Shading normals
/// and flow are smoothed over the triangles meeting at a point (the film
/// is built of flat faces).
pub fn water_bevy_mesh(m: &FilmMesh, offset: Vec3) -> Mesh {
    let key = |p: Vec3| (p * 1024.0).round().as_ivec3();
    // Area-weighted face normals per point, its flow, how much of it moves.
    let mut smooth: HashMap<IVec3, (Vec3, Vec3, f32, f32)> = HashMap::default();
    for t in m.indices.chunks(3) {
        let [a, b, c] = [t[0], t[1], t[2]].map(|i| i as usize);
        if m.sheet[a] {
            continue;
        }
        let cross = (m.positions[b] - m.positions[a]).cross(m.positions[c] - m.positions[a]);
        // Faced the way the film's own normal is.
        let n = if cross.dot(m.normals[a]) < 0.0 { -cross } else { cross };
        for i in [a, b, c] {
            let e = smooth.entry(key(m.positions[i])).or_insert((Vec3::ZERO, Vec3::ZERO, 0.0, 0.0));
            e.0 += n;
            e.1 += m.flow[i];
            e.2 += if m.flow[i] != Vec3::ZERO { 1.0 } else { 0.0 };
            e.3 += 1.0;
        }
    }
    let mut uv0 = vec![[0.0f32; 2]; m.positions.len()];
    let mut uv1 = vec![[0.0f32; 2]; m.positions.len()];
    let mut normals = vec![[0.0f32; 3]; m.positions.len()];
    let mut colors = vec![[0.0f32; 4]; m.positions.len()];
    for i in 0..m.positions.len() {
        // Sheets keep their own face and fall straight down: they are
        // drawn on their own.
        let (shading, flow, moving) = match smooth.get(&key(m.positions[i])) {
            Some(&(sum, flow, moving, count)) if !m.sheet[i] => (sum.normalize_or(m.normals[i]), flow.normalize_or_zero(), moving / count),
            _ => (m.normals[i], Vec3::NEG_Y, 1.0),
        };
        normals[i] = shading.to_array();
        uv0[i] = [flow.x, flow.z];
        uv1[i] = [flow.y, 0.0];
        let fall = if m.sheet[i] { 1.0 } else { 1.0 - smoothstep(0.35, 0.85, shading.y.abs()) };
        colors[i] = [fall, moving, 0.0, m.alpha[i]];
    }
    Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default())
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, m.positions.iter().map(|p| *p + offset).collect::<Vec<_>>())
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uv0)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_1, uv1)
        .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, colors)
        .with_inserted_indices(Indices::U32(m.indices.clone()))
}

fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}
