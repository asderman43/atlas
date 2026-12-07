//! The water's material (`assets/shaders/water.wgsl`): Bevy's PBR with
//! the shading done in the shader, which has
//! - ripples: two layers of noise scrolled downstream, as a normal map;
//! - a sky reflection by fresnel;
//! - foam on falls and fast water;
//!
//! The ripples are noise in world space, carried along the flow, so they
//! run on across triangles whatever their faces. Per vertex (`volume.rs`):
//! - UV 0: the flow's x and z, UV 1: its y (down on falls) and 0 (the
//!   flow is a unit vector, or zero where the water is still);
//! - colour r: falling (1 on falls and steep faces), g: moving, a: 1.

use bevy::{
    pbr::{ExtendedMaterial, MaterialExtension},
    prelude::*,
    render::render_resource::{AsBindGroup, ShaderRef},
};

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
