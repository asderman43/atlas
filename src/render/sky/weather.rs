//! Weather (`docs/weather.md`): spells of rain come and go; snow falls
//! in tundra and high up; deserts stay dry. The precipitation is one mesh
//! of quads round the camera, moved in `precip.wgsl`'s vertex stage; rain
//! also dims the light, greys and closes the fog and covers the sky
//! (`render/daylight.rs` reads [`Weather::rain`]).

use atlas_world::generator::{BASE_LEVEL, SNOW_LINE};
use crate::{render::{light::cave::Underground, MainCamera}, terrain::stream::TerrainLod};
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

/// Drops (or flakes) in the box at full strength.
const DROPS: u32 = 7000;
/// The box round the camera they fall in, in units a side.
pub const BOX: f32 = 44.0;
/// How fast a spell sets in or clears, per second.
const EASE: f32 = 0.08;

/// How wet the sky is now and is heading.
#[derive(Resource)]
pub struct Weather {
    /// 0 clear to 1 pouring, eased toward `target`.
    pub rain: f32,
    pub target: f32,
    /// When the spell changes next (seconds of real time); `None`: held
    /// (screenshot runs, `ATLAS_WEATHER`).
    pub next: Option<f32>,
    /// Snow rather than rain, at the camera; 0 where it is too dry to fall.
    pub snow: f32,
    pub falls: f32,
    /// How wet the ground is: soaks up in rain over half a minute, dries
    /// over two (the terrain darkens and shines with it).
    pub wet: f32,
    /// Snow lying on open ground and on trees: settles while it snows over
    /// a minute, melts over four, above `line`.
    pub cover: f32,
    /// The snow line here (`SNOW_LINE`, lowered toward the lowlands in tundra),
    /// less a margin: where the shaders lay the cover.
    pub line: f32,
    /// Lightning: the flash now (1 at a strike, fading in a fraction of a
    /// second), strikes so far (the sound's thunder counts them), when the
    /// next comes and the flicker after one.
    pub flash: f32,
    pub bolts: u32,
    bolt_at: f32,
    rebolt: f32,
    rng: u32,
    looked: f32,
}

impl Weather {
    /// Clear, the first rain some minutes off; or held at `rain`.
    pub fn new(held: Option<f32>) -> Self {
        let mut w = Weather { rain: held.unwrap_or(0.0), target: held.unwrap_or(0.0), next: None, snow: 0.0, falls: 1.0, wet: held.unwrap_or(0.0), cover: held.unwrap_or(0.0), line: SNOW_LINE, flash: 0.0, bolts: 0, bolt_at: 0.0, rebolt: 0.0, rng: 0x9e37_79b9, looked: -1.0 };
        if held.is_none() {
            w.next = Some(240.0 + 240.0 * w.random());
        }
        w
    }

    fn random(&mut self) -> f32 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 17;
        self.rng ^= self.rng << 5;
        (self.rng >> 8) as f32 / (1 << 24) as f32
    }

    /// The precipitation drawn: rain, eased, where it can fall.
    pub fn shown(&self) -> f32 {
        self.rain * self.falls
    }
}

// The ShaderType derive emits a size-check function nothing calls.
#[allow(dead_code)]
mod uniform {
    use bevy::{math::Vec4, render::render_resource::ShaderType};

    #[derive(Clone, Copy, Debug, ShaderType)]
    pub struct PrecipUniform {
        /// x: share of the drops drawn, y: snow (0..1), z: box size, w: light.
        pub params: Vec4,
    }
}
pub use uniform::PrecipUniform;

#[derive(Asset, TypePath, AsBindGroup, Clone, Debug)]
pub struct PrecipMaterial {
    #[uniform(0)]
    pub uniform: PrecipUniform,
}

impl Material for PrecipMaterial {
    fn vertex_shader() -> ShaderRef {
        "shaders/sky/precip.wgsl".into()
    }

    fn fragment_shader() -> ShaderRef {
        "shaders/sky/precip.wgsl".into()
    }

    fn alpha_mode(&self) -> AlphaMode {
        AlphaMode::Blend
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
pub struct Precip;

/// The drops: per quad a seed in [0, 1)³ (as the position of all four
/// corners) and the corner in the uv; the shader places them.
fn drops_mesh() -> Mesh {
    let mut rng = 0x1234_5678u32;
    let mut random = || {
        rng ^= rng << 13;
        rng ^= rng >> 17;
        rng ^= rng << 5;
        (rng >> 8) as f32 / (1 << 24) as f32
    };
    let mut seeds = Vec::with_capacity(DROPS as usize * 4);
    let mut corners = Vec::with_capacity(DROPS as usize * 4);
    let mut indices = Vec::with_capacity(DROPS as usize * 6);
    for i in 0..DROPS {
        let seed = [random(), random(), random()];
        for c in [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]] {
            seeds.push(seed);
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

pub fn spawn_precip(mut commands: Commands, mut meshes: ResMut<Assets<Mesh>>, mut materials: ResMut<Assets<PrecipMaterial>>) {
    commands.spawn((
        Precip,
        Mesh3d(meshes.add(drops_mesh())),
        MeshMaterial3d(materials.add(PrecipMaterial { uniform: PrecipUniform { params: Vec4::new(0.0, 0.0, BOX, 1.0) } })),
        Transform::default(),
        NoFrustumCulling,
        NotShadowCaster,
        NotShadowReceiver,
    ));
}

/// Runs the spells, works out what falls at the camera, and sets the
/// drops' uniform.
#[allow(clippy::too_many_arguments)]
pub fn run_weather(
    time: Res<Time>,
    mut weather: ResMut<Weather>,
    lod: Option<Res<TerrainLod>>,
    under: Res<Underground>,
    cycle: Res<crate::render::sky::daylight::DayCycle>,
    camera: Query<&GlobalTransform, MainCamera>,
    precip: Query<&MeshMaterial3d<PrecipMaterial>, With<Precip>>,
    mut materials: ResMut<Assets<PrecipMaterial>>,
    mut terrain: ResMut<Assets<crate::render::terrain::material::TerrainMaterial>>,
    mut trees: ResMut<Assets<crate::render::foliage::trees::TreeMaterial>>,
) {
    let now = time.elapsed_secs();
    if let Some(next) = weather.next {
        if now >= next {
            let raining = weather.target > 0.0;
            // Clear spells 5–12 minutes, rain 2–5.
            let (target, length) = if raining { (0.0, 300.0 + 420.0 * weather.random()) } else { (0.6 + 0.4 * weather.random(), 120.0 + 180.0 * weather.random()) };
            weather.target = target;
            weather.next = Some(now + length);
            info!("weather: {}", if raining { "clearing" } else { "rain coming" });
        }
    }
    let step = EASE * time.delta_secs();
    weather.rain += (weather.target - weather.rain).clamp(-step, step);

    // What falls here, looked up once a second (the climate is slow).
    let Ok(eye) = camera.single().map(|t| t.translation()) else { return };
    if now - weather.looked >= 1.0 {
        weather.looked = now;
        if let Some(lod) = lod.as_ref() {
            let biome = lod.gen.climate(eye.xz()).biome();
            let snow_line = SNOW_LINE - (SNOW_LINE - BASE_LEVEL) * ((biome.tundra - 0.35) / 0.4).clamp(0.0, 1.0);
            weather.snow = if eye.y > snow_line - 20.0 || biome.tundra > 0.5 { 1.0 } else { 0.0 };
            weather.line = if biome.tundra > 0.5 { BASE_LEVEL - 20.0 } else { snow_line - 20.0 };
            weather.falls = 1.0 - biome.desert.min(1.0);
        }
    }
    // Lightning in heavy rain (not snow, not while the weather is held, so
    // screenshots stay still): a strike every 8-33 s, a flicker after it.
    let dt = time.delta_secs();
    weather.flash *= (-8.0 * dt).exp();
    if weather.rebolt > 0.0 {
        weather.rebolt -= dt;
        if weather.rebolt <= 0.0 {
            weather.flash = weather.flash.max(0.7);
        }
    }
    if weather.shown() * (1.0 - weather.snow) > 0.7 && weather.next.is_some() {
        if now >= weather.bolt_at {
            // The first time round only sets the clock.
            if weather.bolt_at > 0.0 {
                weather.flash = 1.0;
                weather.rebolt = 0.12;
                weather.bolts += 1;
            }
            weather.bolt_at = now + 8.0 + 25.0 * weather.random();
        }
    } else {
        weather.bolt_at = 0.0;
    }
    // The ground soaks up rain (not snow) and dries slowly.
    let soak = weather.shown() * (1.0 - weather.snow);
    let rate = if soak > weather.wet { 1.0 / 30.0 } else { 1.0 / 120.0 };
    weather.wet += (soak - weather.wet).clamp(-rate * time.delta_secs(), rate * time.delta_secs());
    // Snow settles while it falls and melts slowly.
    let fall = weather.shown() * weather.snow * weather.falls;
    let rate = if fall > weather.cover { 1.0 / 60.0 } else { 1.0 / 240.0 };
    weather.cover += (fall - weather.cover).clamp(-rate * dt, rate * dt);
    if let Some(lod) = lod.as_ref() {
        let want = Vec4::new(weather.wet, weather.cover, weather.line, 0.0);
        let near = |v: Vec4| (v.x - want.x).abs() < 0.01 && (v.y - want.y).abs() < 0.01 && (v.z - want.z).abs() < 1.0;
        if terrain.get(&lod.material).is_some_and(|m| !near(m.extension.weather)) {
            if let Some(m) = terrain.get_mut(&lod.material) {
                m.extension.weather = want;
            }
        }
        if trees.get(&lod.tree_material).is_some_and(|m| (m.extension.wind.z - want.y).abs() > 0.01 || (m.extension.wind.w - want.z).abs() > 1.0) {
            if let Some(m) = trees.get_mut(&lod.tree_material) {
                m.extension.wind.z = want.y;
                m.extension.wind.w = want.z;
            }
        }
    }
    let shown = weather.shown() * (1.0 - under.eye);
    let light = cycle.light().day * 0.85 + 0.15;
    let want = Vec4::new(shown, weather.snow, BOX, light);
    // `get_mut` marks the material changed (a new bind group): only when it is.
    let Ok(handle) = precip.single() else { return };
    if materials.get(&handle.0).is_some_and(|m| m.uniform.params.distance(want) > 0.002) {
        if let Some(m) = materials.get_mut(&handle.0) {
            m.uniform.params = want;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spells_alternate_and_stay_in_their_lengths() {
        let mut w = Weather::new(None);
        let first = w.next.unwrap();
        assert!((240.0..=480.0).contains(&first), "{first}");
        // Held weather never changes.
        let held = Weather::new(Some(1.0));
        assert!(held.next.is_none() && held.rain == 1.0);
        for _ in 0..100 {
            let r = w.random();
            assert!((0.0..1.0).contains(&r));
        }
    }

    #[test]
    fn the_drops_fill_their_box() {
        let mesh = drops_mesh();
        assert_eq!(mesh.count_vertices(), DROPS as usize * 4);
        let Some(bevy::render::mesh::VertexAttributeValues::Float32x3(seeds)) = mesh.attribute(Mesh::ATTRIBUTE_POSITION) else { panic!() };
        assert!(seeds.iter().all(|s| s.iter().all(|v| (0.0..1.0).contains(v))));
        let mean = seeds.iter().map(|s| s[1]).sum::<f32>() / seeds.len() as f32;
        assert!((mean - 0.5).abs() < 0.03, "{mean}");
    }
}
