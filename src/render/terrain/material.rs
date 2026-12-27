//! The terrain material: a texture per material (`array.rs`), one sample a
//! pixel but where materials meet (`terrain.wesl`).
//!
//! Meshes come packed for the GPU (`atlas_mesh::packed`): 24 bytes a vertex
//! (position, normal in 4 bytes, weights in 2 × 4) instead of 56, flat-shaded
//! corners welded (the shader takes their face normal from the position's
//! derivatives), and 16-bit indices where they fit.

use bevy::{
    asset::RenderAssetUsages,
    mesh::{Indices, MeshVertexAttribute, MeshVertexBufferLayoutRef, PrimitiveTopology, VertexAttributeValues},
    pbr::{ExtendedMaterial, MaterialExtension, MaterialExtensionKey, MaterialExtensionPipeline},
    prelude::*,
    render::render_resource::{AsBindGroup, RenderPipelineDescriptor, SpecializedMeshPipelineError, VertexFormat},
    shader::{ShaderDefVal, ShaderRef},
};

use atlas_mesh::{packed::Indexes, Packed};
use atlas_voxel::CHANNELS;

use crate::render::draw::{self, DrawMode};

/// The smooth normal in xyz (the density's slope, [`atlas_mesh::Surface::gradients`]), which the
/// textures' projections are chosen and blended by; w: the sky light
/// (`atlas_mesh::sky`) as 1–127, negative for a flat vertex (its triangles
/// take their face normal).
pub const ATTRIBUTE_TERRAIN_NORMAL: MeshVertexAttribute = MeshVertexAttribute::new("TerrainNormal", 988_540_001, VertexFormat::Snorm8x4);
/// Material weights, channels 0–3 (grass, dirt, sand, stone).
pub const ATTRIBUTE_TERRAIN_WEIGHTS: MeshVertexAttribute = MeshVertexAttribute::new("TerrainWeights", 988_540_002, VertexFormat::Unorm8x4);
/// Material weights, channels 4–6 (deep stone, snow, gravel); moss, the 8th, is what the others
/// leave of 1. The last byte is the sun's and the torches' light ([`atlas_mesh::Packed::sun`]).
pub const ATTRIBUTE_TERRAIN_WEIGHTS2: MeshVertexAttribute = MeshVertexAttribute::new("TerrainWeights2", 988_540_003, VertexFormat::Unorm8x4);

/// A chunk's mesh or a patch for the GPU only ([`RenderAssetUsages::RENDER_WORLD`]:
/// nothing reads it back; give the entity its `Aabb`).
pub fn terrain_mesh(packed: Packed) -> Mesh {
    let Packed { positions, normals, weights: [weights, weights2], indexes, .. } = packed;
    let indices = match indexes {
        Indexes::U16(i) => Indices::U16(i),
        Indexes::U32(i) => Indices::U32(i),
    };
    Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD)
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
        .with_inserted_attribute(ATTRIBUTE_TERRAIN_NORMAL, VertexAttributeValues::Snorm8x4(normals))
        .with_inserted_attribute(ATTRIBUTE_TERRAIN_WEIGHTS, VertexAttributeValues::Unorm8x4(weights))
        .with_inserted_attribute(ATTRIBUTE_TERRAIN_WEIGHTS2, VertexAttributeValues::Unorm8x4(weights2))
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
        "shaders/terrain/terrain.wesl".into()
    }

    fn fragment_shader() -> ShaderRef {
        "shaders/terrain/terrain.wesl".into()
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
