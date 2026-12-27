//! Everything drawn: terrain, foliage, lights.

pub mod draw;
pub mod foliage;
pub mod light;
pub mod look;
pub mod terrain;

/// Experiment: the night and grade shader switches (`assets/shaders/look.wgsl`).
pub fn look_defs(descriptor: &mut bevy::render::render_resource::RenderPipelineDescriptor) {
    let Some(fragment) = descriptor.fragment.as_mut() else { return };
    for (flag, def) in [("night", "LOOK_NIGHT"), ("grade", "LOOK_GRADE")] {
        if crate::dev::exp(flag) {
            fragment.shader_defs.push(def.into());
        }
    }
}

use bevy::prelude::{Camera3d, With};

/// The player's camera.
pub type MainCamera = With<Camera3d>;
