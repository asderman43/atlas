//! The terrain material: Bevy's PBR with a triplanar, per-material texture
//! blend in place of the base colour.
//!
//! The mesher writes each vertex's material weights into the colour
//! attribute; `terrain.wgsl` samples the texture array once per projection
//! per material with weight, and blends.

use bevy::{
    pbr::{ExtendedMaterial, MaterialExtension},
    prelude::*,
    render::render_resource::{AsBindGroup, ShaderRef},
};

/// The extension half of [`TerrainMaterial`].
#[derive(Asset, AsBindGroup, Reflect, Debug, Clone)]
pub struct TerrainExtension {
    /// The array from [`super::textures::terrain_textures`].
    #[texture(100, dimension = "2d_array")]
    #[sampler(101)]
    pub textures: Handle<Image>,
    /// x: texture repeats per world unit.
    #[uniform(102)]
    pub params: Vec4,
}

impl MaterialExtension for TerrainExtension {
    fn fragment_shader() -> ShaderRef {
        "shaders/terrain.wgsl".into()
    }
}

pub type TerrainMaterial = ExtendedMaterial<StandardMaterial, TerrainExtension>;

/// Builds the terrain material around a texture array.
pub fn terrain_material(textures: Handle<Image>) -> TerrainMaterial {
    ExtendedMaterial {
        base: StandardMaterial {
            perceptual_roughness: 0.95,
            reflectance: 0.2,
            ..default()
        },
        extension: TerrainExtension {
            textures,
            params: Vec4::new(0.5, 0.0, 0.0, 0.0),
        },
    }
}
