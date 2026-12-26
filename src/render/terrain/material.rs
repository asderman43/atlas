//! The terrain material: a texture per material (`array.rs`), one sample a
//! pixel but where materials meet (`terrain.wgsl`).
//!
//! Meshes go to the GPU packed ([`terrain_mesh`]): 24 bytes a vertex
//! (position, normal in 4 bytes, weights in 2 × 4) instead of 56, flat-shaded
//! corners welded (the shader takes their face normal from the position's
//! derivatives), and 16-bit indices where they fit.

use bevy::{
    asset::RenderAssetUsages,
    pbr::{ExtendedMaterial, MaterialExtension, MaterialExtensionKey, MaterialExtensionPipeline},
    platform::collections::HashMap,
    prelude::*,
    render::{
        mesh::{Indices, MeshVertexAttribute, MeshVertexBufferLayoutRef, PrimitiveTopology},
        render_resource::{AsBindGroup, RenderPipelineDescriptor, ShaderDefVal, ShaderRef, SpecializedMeshPipelineError, VertexFormat},
    },
};

use atlas_mesh::Surface;
use atlas_voxel::CHANNELS;

use crate::render::draw::{self, DrawMode};

/// The smooth normal in xyz (the density's slope, [`Surface::gradients`]), which the
/// textures' projections are chosen and blended by; w: the sky light
/// (`world/light.rs`) as 1–127, negative for a flat vertex (its triangles
/// take their face normal).
pub const ATTRIBUTE_TERRAIN_NORMAL: MeshVertexAttribute = MeshVertexAttribute::new("TerrainNormal", 988_540_001, VertexFormat::Snorm8x4);
/// Material weights, channels 0–3 (grass, dirt, sand, stone).
pub const ATTRIBUTE_TERRAIN_WEIGHTS: MeshVertexAttribute = MeshVertexAttribute::new("TerrainWeights", 988_540_002, VertexFormat::Unorm8x4);
/// Material weights, channels 4–7 (deep stone, snow, gravel, moss).
pub const ATTRIBUTE_TERRAIN_WEIGHTS2: MeshVertexAttribute = MeshVertexAttribute::new("TerrainWeights2", 988_540_003, VertexFormat::Unorm8x4);

/// Packs a mesher surface for the GPU only ([`RenderAssetUsages::RENDER_WORLD`]:
/// nothing reads it back; give the entity its `Aabb`). A vertex whose
/// normal is the face normal of every triangle using it is a flat-shaded
/// corner: copies of it at one position with the same weights become one.
pub fn terrain_mesh(surface: Surface, light: impl Fn(Vec3) -> f32) -> Mesh {
    let Surface { positions, normals, gradients, weights, indices } = surface;
    let face = |t: &[u32]| {
        let [a, b, c] = [0, 1, 2].map(|i| positions[t[i] as usize]);
        (b - a).cross(c - a).normalize_or_zero()
    };
    let mut flat = vec![true; positions.len()];
    for t in indices.as_chunks::<3>().0 {
        let f = face(t);
        for &v in t {
            flat[v as usize] &= normals[v as usize].dot(f) > 0.9999;
        }
    }
    let snorm = |v: f32| (v.clamp(-1.0, 1.0) * 127.0).round() as i8;
    let unorm = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    let mut remap = vec![u32::MAX; positions.len()];
    let mut welded: HashMap<([u32; 3], [u8; 8]), u32> = HashMap::default();
    let (mut pos, mut nor, mut wei, mut wei2) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for v in 0..positions.len() {
        let w = weights[v].map(unorm);
        if flat[v] {
            let key = (positions[v].to_array().map(f32::to_bits), w);
            if let Some(&i) = welded.get(&key) {
                remap[v] = i;
                continue;
            }
            welded.insert(key, pos.len() as u32);
        }
        remap[v] = pos.len() as u32;
        pos.push(positions[v].to_array());
        // w: the sky light as 1–127, negative when flat.
        let l = 1 + (light(positions[v]).clamp(0.0, 1.0) * 126.0).round() as i8;
        let g = gradients[v];
        nor.push([snorm(g.x), snorm(g.y), snorm(g.z), if flat[v] { -l } else { l }]);
        wei.push([w[0], w[1], w[2], w[3]]);
        wei2.push([w[4], w[5], w[6], w[7]]);
    }
    let indices = if pos.len() <= u16::MAX as usize + 1 {
        Indices::U16(indices.iter().map(|&i| remap[i as usize] as u16).collect())
    } else {
        Indices::U32(indices.iter().map(|&i| remap[i as usize]).collect())
    };
    Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD)
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, pos)
        .with_inserted_attribute(ATTRIBUTE_TERRAIN_NORMAL, bevy::render::mesh::VertexAttributeValues::Snorm8x4(nor))
        .with_inserted_attribute(ATTRIBUTE_TERRAIN_WEIGHTS, bevy::render::mesh::VertexAttributeValues::Unorm8x4(wei))
        .with_inserted_attribute(ATTRIBUTE_TERRAIN_WEIGHTS2, bevy::render::mesh::VertexAttributeValues::Unorm8x4(wei2))
        .with_inserted_indices(indices)
}

/// The extension half of [`TerrainMaterial`].
#[derive(Asset, AsBindGroup, Reflect, Debug, Clone)]
#[bind_group_data(DrawMode)]
pub struct TerrainExtension {
    /// A layer per material ([`crate::render::terrain::array`]).
    #[texture(100, dimension = "2d_array")]
    #[sampler(101)]
    pub textures: Handle<Image>,
    /// yz: the climate map's world origin, w: one over its extent
    /// (`render/terrain/climate.rs`).
    #[uniform(102)]
    pub params: Vec4,
    /// The biome's tint of the grass round the camera ([`crate::render::terrain::climate::ClimateMap`]).
    #[texture(103)]
    #[sampler(104)]
    pub climate: Handle<Image>,
    /// Copies of each material's texture per world unit.
    #[uniform(105)]
    pub repeats: [Vec4; 2],
    /// Where rock is badlands, as `climate` lies.
    #[texture(106)]
    pub badlands: Handle<Image>,
    /// What changes slowly over the land ([`crate::render::terrain::broad`]).
    #[texture(107)]
    pub broad: Handle<Image>,
    /// The debug draw mode (`render/draw.rs`): the pipeline key.
    pub draw: DrawMode,
}

impl From<&TerrainExtension> for DrawMode {
    fn from(m: &TerrainExtension) -> Self {
        m.draw
    }
}

impl MaterialExtension for TerrainExtension {
    fn vertex_shader() -> ShaderRef {
        "shaders/terrain/terrain.wgsl".into()
    }

    fn fragment_shader() -> ShaderRef {
        "shaders/terrain/terrain.wgsl".into()
    }

    /// The main pass reads the packed attributes ([`terrain_mesh`]); the
    /// prepasses (depth, shadows) read only the position, as Bevy's own
    /// shader does.
    fn specialize(
        _pipeline: &MaterialExtensionPipeline,
        descriptor: &mut RenderPipelineDescriptor,
        layout: &MeshVertexBufferLayoutRef,
        key: MaterialExtensionKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        draw::specialize(key.bind_group_data, descriptor);
        let prepass = descriptor.vertex.shader_defs.iter().any(|d| matches!(d, ShaderDefVal::Bool(n, true) if n == "PREPASS_PIPELINE"));
        if prepass {
            return Ok(());
        }
        descriptor.vertex.buffers = vec![layout.0.get_layout(&[
            Mesh::ATTRIBUTE_POSITION.at_shader_location(0),
            ATTRIBUTE_TERRAIN_NORMAL.at_shader_location(1),
            ATTRIBUTE_TERRAIN_WEIGHTS.at_shader_location(2),
            ATTRIBUTE_TERRAIN_WEIGHTS2.at_shader_location(3),
        ])?];
        let mut defs = vec![&mut descriptor.vertex.shader_defs];
        if let Some(f) = descriptor.fragment.as_mut() {
            defs.push(&mut f.shader_defs);
        }
        for d in defs {
            for (flag, def) in [("lit", "TERRAIN_LIT"), ("flatterrain", "EXP_FLAT"), ("oneterrain", "EXP_ONETAP"), ("leastterrain", "EXP_LEAST"), ("bareterrain", "EXP_BARE"), ("bandterrain", "EXP_BAND")] {
                if crate::dev::exp(flag) {
                    d.push(def.into());
                }
            }
        }
        Ok(())
    }
}

pub type TerrainMaterial = ExtendedMaterial<StandardMaterial, TerrainExtension>;

/// Builds the terrain material around a texture array and its copies per world unit, the
/// climate's two maps and the broad noise.
pub fn terrain_material(textures: Handle<Image>, repeats: [f32; CHANNELS], [climate, badlands]: [Handle<Image>; 2], broad: Handle<Image>) -> TerrainMaterial {
    ExtendedMaterial {
        base: StandardMaterial {
            perceptual_roughness: 0.95,
            reflectance: 0.2,
            unlit: !crate::render::light::lit(),
            ..default()
        },
        extension: TerrainExtension {
            textures,
            params: Vec4::ZERO,
            repeats: [Vec4::from_slice(&repeats[..4]), Vec4::from_slice(&repeats[4..])],
            climate,
            badlands,
            broad,
            draw: DrawMode::Normal,
        },
    }
}
