//! The sky: a dome around the camera, shaded by `sky.wgsl`.
//!
//! Its horizon is the distance fog's colour, so far terrain fades into it
//! without a seam.

use crate::voxel_terrain::render::MainCamera;
use bevy::{
    pbr::{MaterialPipeline, MaterialPipelineKey, NotShadowCaster, NotShadowReceiver},
    prelude::*,
    render::{
        mesh::MeshVertexBufferLayoutRef,
        render_resource::{AsBindGroup, RenderPipelineDescriptor, ShaderRef, SpecializedMeshPipelineError},
    },
};

pub use uniform::SkyUniform;

// The ShaderType derive emits a size-check function nothing calls.
#[allow(dead_code)]
mod uniform {
    use bevy::{math::Vec4, render::render_resource::ShaderType};

    /// Uniforms for `sky.wgsl`, colours in linear RGB.
    #[derive(Clone, Copy, Debug, ShaderType)]
    pub struct SkyUniform {
        /// Direction towards the sun.
        pub sun: Vec4,
        pub horizon: Vec4,
        pub zenith: Vec4,
        /// x: the rainbow (rain clearing by day), 0..1.
        pub extra: Vec4,
    }
}

#[derive(Asset, TypePath, AsBindGroup, Clone, Debug)]
pub struct SkyMaterial {
    #[uniform(0)]
    pub uniform: SkyUniform,
}

impl Material for SkyMaterial {
    fn fragment_shader() -> ShaderRef {
        "shaders/sky.wgsl".into()
    }

    fn specialize(
        _pipeline: &MaterialPipeline<Self>,
        descriptor: &mut RenderPipelineDescriptor,
        _layout: &MeshVertexBufferLayoutRef,
        _key: MaterialPipelineKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        // Seen from inside.
        descriptor.primitive.cull_mode = None;
        Ok(())
    }
}

/// Dome radius: inside the camera's far plane, beyond all terrain.
pub const SKY_RADIUS: f32 = 10_000.0;

/// Marks the dome, which follows the camera.
#[derive(Component)]
pub struct Sky;

/// Spawns the dome.
pub fn spawn_sky(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<SkyMaterial>,
    sun: Vec3,
    horizon: Color,
    zenith: Color,
) {
    let lin = |c: Color| {
        let l = c.to_linear();
        Vec4::new(l.red, l.green, l.blue, 1.0)
    };
    let material = materials.add(SkyMaterial {
        uniform: SkyUniform { sun: sun.normalize().extend(0.0), horizon: lin(horizon).truncate().extend(0.0), zenith: lin(zenith).truncate().extend(0.0), extra: Vec4::ZERO },
    });
    commands.spawn((
        Name::new("Sky"),
        Sky,
        Mesh3d(meshes.add(Sphere::new(SKY_RADIUS).mesh().uv(48, 24))),
        MeshMaterial3d(material),
        Transform::default(),
        NotShadowCaster,
        NotShadowReceiver,
    ));
}

/// Keeps the dome centred on the camera.
pub fn follow_camera(camera: Query<&GlobalTransform, MainCamera>, mut sky: Query<&mut Transform, With<Sky>>) {
    let (Ok(cam), Ok(mut t)) = (camera.single(), sky.single_mut()) else { return };
    t.translation = cam.translation();
}
