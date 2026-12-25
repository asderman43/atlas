//! The terrain material: Bevy's PBR with a triplanar, per-material texture
//! blend in place of the base colour.
//!
//! The mesher writes each vertex's eight material weights; `terrain.wgsl`
//! samples the texture array once per projection per material with weight,
//! and blends.
//!
//! Meshes come packed for the GPU (`atlas_mesh::packed`): 24 bytes a vertex
//! (position, normal in 4 bytes, weights in 2 × 4) instead of 56, flat-shaded
//! corners welded (the shader takes their face normal from the position's
//! derivatives), and 16-bit indices where they fit.

use bevy::{
    asset::RenderAssetUsages,
    pbr::{ExtendedMaterial, MaterialExtension, MaterialExtensionKey, MaterialExtensionPipeline},
    prelude::*,
    render::{
        mesh::{Indices, MeshVertexAttribute, MeshVertexBufferLayoutRef, PrimitiveTopology},
        render_resource::{AsBindGroup, RenderPipelineDescriptor, ShaderDefVal, ShaderRef, SpecializedMeshPipelineError, VertexFormat},
    },
};

use atlas_mesh::{packed::Indexes, Packed};

use crate::render::draw::{self, DrawMode};

/// A smooth vertex's normal in xyz, zero for a flat one; w: the sky light
/// (`atlas_mesh::sky`) as 1–127, negative for a flat vertex (its triangles
/// take their face normal). Interpolated, `xyz + flat · face` is the old
/// per-copy normal exactly.
pub const ATTRIBUTE_TERRAIN_NORMAL: MeshVertexAttribute = MeshVertexAttribute::new("TerrainNormal", 988_540_001, VertexFormat::Snorm8x4);
/// Material weights, channels 0–3 (grass, dirt, sand, stone).
pub const ATTRIBUTE_TERRAIN_WEIGHTS: MeshVertexAttribute = MeshVertexAttribute::new("TerrainWeights", 988_540_002, VertexFormat::Unorm8x4);
/// Material weights, channels 4–7 (deep stone, snow, gravel, moss).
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
        .with_inserted_attribute(ATTRIBUTE_TERRAIN_NORMAL, bevy::render::mesh::VertexAttributeValues::Snorm8x4(normals))
        .with_inserted_attribute(ATTRIBUTE_TERRAIN_WEIGHTS, bevy::render::mesh::VertexAttributeValues::Unorm8x4(weights))
        .with_inserted_attribute(ATTRIBUTE_TERRAIN_WEIGHTS2, bevy::render::mesh::VertexAttributeValues::Unorm8x4(weights2))
        .with_inserted_indices(indices)
}

/// The extension half of [`TerrainMaterial`].
#[derive(Asset, AsBindGroup, Reflect, Debug, Clone)]
#[bind_group_data(DrawMode)]
pub struct TerrainExtension {
    /// The array from [`crate::render::terrain::textures::terrain_textures`].
    #[texture(100, dimension = "2d_array")]
    #[sampler(101)]
    pub textures: Handle<Image>,
    /// x: texture repeats per world unit; yz: the climate map's world
    /// origin, w: one over its extent (`render/climate.rs`).
    #[uniform(102)]
    pub params: Vec4,
    /// Heat and moisture round the camera ([`crate::render::terrain::climate::ClimateMap`]).
    #[texture(103)]
    #[sampler(104)]
    pub climate: Handle<Image>,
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
        // The vertex output's uv carries the flat weight and the sky light,
        // its colour material weights 0–3, its tangent 4–7 (Bevy reads the
        // tangent only for normal maps, which this material has none of).
        let mut defs = vec![&mut descriptor.vertex.shader_defs];
        if let Some(f) = descriptor.fragment.as_mut() {
            defs.push(&mut f.shader_defs);
        }
        let flat = crate::dev::exp("flatterrain");
        for d in defs {
            if flat {
                d.push("EXP_FLAT".into());
            }
            for (flag, def) in [("nonoise", "EXP_NONOISE"), ("stone1", "EXP_STONE1"), ("tri1", "EXP_TRI1"), ("plaintap", "EXP_PLAINTAP")] {
                if crate::dev::exp(flag) {
                    d.push(def.into());
                }
            }
            d.push("VERTEX_UVS_A".into());
            d.push("VERTEX_COLORS".into());
            d.push("VERTEX_TANGENTS".into());
        }
        Ok(())
    }
}

pub type TerrainMaterial = ExtendedMaterial<StandardMaterial, TerrainExtension>;

/// Builds the terrain material around a texture array.
pub fn terrain_material(textures: Handle<Image>, climate: Handle<Image>) -> TerrainMaterial {
    ExtendedMaterial {
        base: StandardMaterial {
            perceptual_roughness: 0.95,
            reflectance: 0.2,
            unlit: !crate::render::light::lit(),
            ..default()
        },
        extension: TerrainExtension {
            textures,
            params: Vec4::new(0.5, 0.0, 0.0, 0.0),
            climate,
            draw: DrawMode::Normal,
        },
    }
}
