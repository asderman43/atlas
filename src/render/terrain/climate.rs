//! The climate map (`docs/design/biomes.md`): the generator's heat and moisture
//! baked into a texture round the camera, so the terrain shader tints grass
//! by biome (straw on the savanna, deep green in wet forest) exactly where
//! the generator put the biomes.
//!
//! `SIZE`² texels of `TEXEL` world units (8 km across), re-baked on the
//! async pool when the camera has gone `REBAKE` from the map's centre.
//! Outside the map the shader takes the start's climate (no tint).

use bevy::{
    asset::RenderAssetUsages,
    prelude::*,
    render::render_resource::{Extent3d, TextureDimension, TextureFormat},
    tasks::{block_on, futures_lite::future::poll_once, AsyncComputeTaskPool, Task},
};

use crate::render::{terrain::material::TerrainMaterial, MainCamera};
use atlas_world::generator::WorldGen;
use crate::terrain::stream::TerrainLod;

/// Texels per side.
pub const SIZE: usize = 512;
/// World units per texel.
pub const TEXEL: f32 = 16.0;
/// How far the camera may go from the map's centre before it is baked
/// again round it.
const REBAKE: f32 = 1500.0;

/// The map's image and where it lies.
#[derive(Resource)]
pub struct ClimateMap {
    pub image: Handle<Image>,
    /// World xz of texel (0, 0)'s corner; `None` before the first bake.
    origin: Option<Vec2>,
    task: Option<Task<(Vec2, Vec<u8>)>>,
}

/// A neutral map (the start's climate everywhere) to bind before the first
/// bake lands.
pub fn neutral_image() -> Image {
    Image::new_fill(
        Extent3d { width: SIZE as u32, height: SIZE as u32, depth_or_array_layers: 1 },
        TextureDimension::D2,
        &[128, 128, 0, 255],
        TextureFormat::Rgba8Unorm,
        RenderAssetUsages::RENDER_WORLD | RenderAssetUsages::MAIN_WORLD,
    )
}

impl ClimateMap {
    pub fn new(image: Handle<Image>) -> Self {
        ClimateMap { image, origin: None, task: None }
    }
}

/// Heat and moisture per texel (RGBA8: heat, moisture, 0, 255), texel
/// centres at `origin + (i + 0.5) · TEXEL`. Rows split over threads.
pub fn bake(gen: &WorldGen, origin: Vec2) -> Vec<u8> {
    let mut out = vec![0u8; SIZE * SIZE * 4];
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get()).min(8);
    let rows = SIZE.div_ceil(threads);
    std::thread::scope(|scope| {
        for (k, chunk) in out.chunks_mut(rows * SIZE * 4).enumerate() {
            scope.spawn(move || {
                for (j, px) in chunk.chunks_mut(4).enumerate() {
                    let (x, z) = (j % SIZE, k * rows + j / SIZE);
                    let c = gen.climate(origin + (Vec2::new(x as f32, z as f32) + 0.5) * TEXEL);
                    px.copy_from_slice(&[(c.heat * 255.0).round() as u8, (c.moist * 255.0).round() as u8, 0, 255]);
                }
            });
        }
    });
    out
}

/// Starts a bake round the camera when it has strayed, and puts a finished
/// one in place (image and the material's `params.yzw`).
pub fn follow_climate(
    mut map: ResMut<ClimateMap>,
    lod: Res<TerrainLod>,
    cameras: Query<&GlobalTransform, MainCamera>,
    mut images: ResMut<Assets<Image>>,
    mut materials: ResMut<Assets<TerrainMaterial>>,
) {
    if let Some(task) = map.task.as_mut() {
        let Some((origin, data)) = block_on(poll_once(task)) else { return };
        map.task = None;
        // A new image, not the old one changed: the material's bind group
        // kept the texture it was made with.
        let mut image = neutral_image();
        image.data = Some(data);
        let old = std::mem::replace(&mut map.image, images.add(image));
        images.remove(&old);
        map.origin = Some(origin);
        info!("climate map baked round {}", origin + SIZE as f32 * TEXEL * 0.5);
        if let Some(m) = materials.get_mut(&lod.material) {
            m.extension.params = Vec4::new(m.extension.params.x, origin.x, origin.y, 1.0 / (SIZE as f32 * TEXEL));
            m.extension.climate = map.image.clone();
        }
        return;
    }
    let Ok(camera) = cameras.single() else { return };
    let eye = camera.translation().xz();
    let half = SIZE as f32 * TEXEL * 0.5;
    if map.origin.is_some_and(|o| (eye - (o + half)).abs().max_element() < REBAKE) {
        return;
    }
    // Snapped to whole texels, so a re-bake lands on the same lattice.
    let origin = ((eye - half) / TEXEL).floor() * TEXEL;
    let gen = lod.gen.clone();
    map.task = Some(AsyncComputeTaskPool::get().spawn(async move {
        let started = std::time::Instant::now();
        let map = bake(&gen, origin);
        info!("climate map made in {:.3} ms", started.elapsed().as_secs_f64() * 1e3);
        (origin, map)
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The map reads what the generator says, texel by texel, and the
    /// start's climate is neutral (no tint where the tests' world is).
    #[test]
    fn the_map_holds_the_generators_climate() {
        let gen = WorldGen::default();
        let origin = gen.window_centre() - 4000.0;
        let data = bake(&gen, origin);
        for &(x, z) in &[(0usize, 0usize), (100, 400), (511, 511), (256, 256)] {
            let c = gen.climate(origin + (Vec2::new(x as f32, z as f32) + 0.5) * TEXEL);
            let i = (x + SIZE * z) * 4;
            assert!((data[i] as f32 / 255.0 - c.heat).abs() < 0.003);
            assert!((data[i + 1] as f32 / 255.0 - c.moist).abs() < 0.003);
        }
        let i = (256 + SIZE * 256) * 4;
        assert_eq!((data[i], data[i + 1]), (128, 128), "the start is neutral");
    }
}
