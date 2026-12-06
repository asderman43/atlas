//! Fireflies on calm nights (`docs/weather.md` "Fireflies"): [`FLIES`]
//! anchors over grass round the camera, picked on the CPU from the window's
//! samples (grass on top, dry, not desert or tundra), handed to
//! `fireflies.wgsl` as a uniform array; the shader drifts, blinks and glows
//! them. An anchor that falls behind is moved ahead, a few a frame.

use crate::voxel_terrain::{
    isosurface::{Material as Mat, ISO},
    render::{cave::Underground, daylight::DayCycle, weather::Weather, MainCamera},
    stream::TerrainLod,
    water::render::WaterField,
    world::terrain::Terrain,
};
use bevy::{
    pbr::{MaterialPipeline, MaterialPipelineKey, NotShadowCaster, NotShadowReceiver},
    prelude::*,
    render::{
        mesh::{Indices, MeshVertexBufferLayoutRef, PrimitiveTopology},
        render_asset::RenderAssetUsages,
        render_resource::{AsBindGroup, RenderPipelineDescriptor, ShaderRef, SpecializedMeshPipelineError},
        view::NoFrustumCulling,
    },
};

pub const FLIES: usize = 128;
/// Anchors are kept within this distance of the camera (horizontally).
const REACH: f32 = 30.0;
/// Anchors placed per frame at most (each a raycast).
const PLACE_PER_FRAME: usize = 6;

// The ShaderType derive emits a size-check function nothing calls.
#[allow(dead_code)]
mod uniform {
    use super::FLIES;
    use bevy::{math::Vec4, render::render_resource::ShaderType};

    #[derive(Clone, Copy, Debug, ShaderType)]
    pub struct FliesUniform {
        /// x: strength, y: how far they are seen.
        pub params: Vec4,
        /// xyz anchor, w the fly's number (< 0: none).
        pub anchors: [Vec4; FLIES],
    }
}
pub use uniform::FliesUniform;

#[derive(Asset, TypePath, AsBindGroup, Clone, Debug)]
pub struct FireflyMaterial {
    #[uniform(0)]
    pub uniform: FliesUniform,
}

impl Material for FireflyMaterial {
    fn vertex_shader() -> ShaderRef {
        "shaders/fireflies.wgsl".into()
    }

    fn fragment_shader() -> ShaderRef {
        "shaders/fireflies.wgsl".into()
    }

    fn alpha_mode(&self) -> AlphaMode {
        AlphaMode::Add
    }

    fn specialize(
        _pipeline: &MaterialPipeline<Self>,
        descriptor: &mut RenderPipelineDescriptor,
        layout: &MeshVertexBufferLayoutRef,
        _key: MaterialPipelineKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        descriptor.primitive.cull_mode = None;
        descriptor.vertex.buffers = vec![layout.0.get_layout(&[Mesh::ATTRIBUTE_POSITION.at_shader_location(0), Mesh::ATTRIBUTE_UV_0.at_shader_location(1)])?];
        Ok(())
    }
}

#[derive(Component)]
pub struct Fireflies;

/// Where the flies are, and the climate's say, looked up now and then.
#[derive(Resource)]
pub struct Swarm {
    anchors: [Vec4; FLIES],
    rng: u32,
    /// Share of the place fit for fireflies (temperate, savanna at half),
    /// at the camera.
    fit: f32,
    looked: f32,
}

impl Default for Swarm {
    fn default() -> Self {
        Swarm { anchors: [Vec4::new(0.0, 0.0, 0.0, -1.0); FLIES], rng: 0x2545_f491, fit: 0.0, looked: f32::MIN }
    }
}

impl Swarm {
    fn random(&mut self) -> f32 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 17;
        self.rng ^= self.rng << 5;
        (self.rng >> 8) as f32 / (1u32 << 24) as f32
    }
}

fn flies_mesh() -> Mesh {
    let mut seeds = Vec::with_capacity(FLIES * 4);
    let mut corners = Vec::with_capacity(FLIES * 4);
    let mut indices = Vec::with_capacity(FLIES * 6);
    for i in 0..FLIES as u32 {
        for c in [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]] {
            seeds.push([i as f32, 0.0, 0.0]);
            corners.push(c);
        }
        let b = i * 4;
        indices.extend_from_slice(&[b, b + 1, b + 2, b, b + 2, b + 3]);
    }
    Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD)
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, seeds)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, corners)
        .with_inserted_indices(Indices::U32(indices))
}

pub fn spawn_fireflies(mut commands: Commands, mut meshes: ResMut<Assets<Mesh>>, mut materials: ResMut<Assets<FireflyMaterial>>) {
    commands.spawn((
        Fireflies,
        Mesh3d(meshes.add(flies_mesh())),
        MeshMaterial3d(materials.add(FireflyMaterial {
            uniform: FliesUniform { params: Vec4::new(0.0, REACH, 0.0, 0.0), anchors: [Vec4::new(0.0, 0.0, 0.0, -1.0); FLIES] },
        })),
        Transform::default(),
        NoFrustumCulling,
        NotShadowCaster,
        NotShadowReceiver,
    ));
}

/// A spot for a fly over grass at world column `xz`, or `None`.
fn spot(terrain: &Terrain, field: &WaterField, xz: Vec2, eye_y: f32) -> Option<Vec3> {
    let o = terrain.origin().as_vec3();
    let dims = terrain.dims();
    let top = dims[1] as f32 - 1.0;
    let from = Vec3::new(xz.x - o.x, (eye_y + 25.0 - o.y).min(top), xz.y - o.z);
    if from.x < 1.0 || from.z < 1.0 || from.x > dims[0] as f32 - 2.0 || from.z > dims[2] as f32 - 2.0 || from.y < 1.0 {
        return None;
    }
    let hit = terrain.raycast(from, Vec3::NEG_Y, from.y)?;
    // Grass on top: the solid sample just under the hit.
    let below = (hit - Vec3::Y * 0.5).round().as_ivec3();
    let grass = [IVec3::ZERO, IVec3::NEG_Y].iter().any(|d| terrain.get_i(below + *d).is_some_and(|s| s.density() > ISO && s.material() == Mat::Grass));
    if !grass || field.value_at(hit + Vec3::Y * 0.5) > 0.0 {
        return None;
    }
    Some(hit + o)
}

/// Strength from the night, the weather, the place; anchors moved ahead.
#[allow(clippy::too_many_arguments)]
pub fn run_fireflies(
    time: Res<Time>,
    mut swarm: ResMut<Swarm>,
    cycle: Res<DayCycle>,
    weather: Res<Weather>,
    under: Res<Underground>,
    lod: Option<Res<TerrainLod>>,
    terrain: Option<Res<Terrain>>,
    field: Option<Res<WaterField>>,
    camera: Query<&GlobalTransform, MainCamera>,
    flies: Query<&MeshMaterial3d<FireflyMaterial>, With<Fireflies>>,
    mut materials: ResMut<Assets<FireflyMaterial>>,
) {
    let (Some(terrain), Some(field)) = (terrain, field) else { return };
    let Ok(eye) = camera.single().map(|t| t.translation()) else { return };
    let now = time.elapsed_secs();
    if now - swarm.looked >= 1.0 {
        swarm.looked = now;
        if let Some(lod) = lod.as_ref() {
            let b = lod.gen.climate(eye.xz()).biome();
            // Temperate land (the rest once deserts, savanna and tundra are
            // taken), savanna at half.
            swarm.fit = (1.0 - b.desert - b.tundra - 0.5 * b.savanna).clamp(0.0, 1.0);
        }
    }
    let night = cycle.light().night;
    let strength = (night * (1.0 - weather.shown().min(1.0)) * (1.0 - under.eye) * swarm.fit).clamp(0.0, 1.0);

    let mut moved = false;
    if strength > 0.01 {
        let mut placed = 0;
        for i in 0..FLIES {
            if placed >= PLACE_PER_FRAME {
                break;
            }
            let a = swarm.anchors[i];
            if a.w >= 0.0 && a.xz().distance(eye.xz()) < REACH {
                continue;
            }
            placed += 1;
            // Somewhere round the camera, ahead of the old spot if it fell behind.
            let (r, angle) = (REACH * swarm.random().sqrt() * 0.95, std::f32::consts::TAU * swarm.random());
            let xz = eye.xz() + Vec2::from_angle(angle) * r;
            let lift = 0.5 + 1.4 * swarm.random();
            let seed = swarm.random();
            let new = spot(&terrain, &field, xz, eye.y).map_or(Vec4::new(0.0, 0.0, 0.0, -1.0), |p| (p + Vec3::Y * lift).extend(seed));
            if new != a {
                swarm.anchors[i] = new;
                moved = true;
            }
        }
    }
    // `get_mut` marks the material changed (a new bind group): only when it is.
    let Ok(handle) = flies.single() else { return };
    let stale = materials.get(&handle.0).is_some_and(|m| moved || (m.uniform.params.x - strength).abs() > 0.01);
    if let Some(m) = stale.then(|| materials.get_mut(&handle.0)).flatten() {
        m.uniform.anchors = swarm.anchors;
        m.uniform.params.x = strength;
    }
}
