//! The climate map (`docs/design/biomes.md`): the generator's heat and moisture
//! baked round the camera, and from them two textures for the terrain shader:
//! what the biome makes of the grass's colour (straw on the savanna, deep green
//! in wet forest: [`Tint`]) and how much of the rock is badlands, exactly where
//! the generator put the biomes.
//!
//! `SIZE`² texels, as large as the view distance needs ([`texel`]), re-baked on the
//! async pool when the camera has gone `REBAKE` from the map's centre.
//! Outside the map its edge goes on.

use bevy::{
    asset::RenderAssetUsages,
    prelude::*,
    render::render_resource::{Extent3d, TextureDimension, TextureFormat},
    tasks::{block_on, futures_lite::future::poll_once, AsyncComputeTaskPool, Task},
};

use crate::dev::config::config;
use crate::render::{terrain::material::TerrainMaterial, MainCamera};
use atlas_world::generator::WorldGen;
use crate::terrain::stream::TerrainLod;

/// Texels per side.
pub const SIZE: usize = 512;
/// Texels are whole multiples of this many world units, so the map's corner is exact.
const TEXEL_STEP: f32 = 8.0;
/// The finest a texel is, world units.
const FINEST: f32 = 32.0;
/// How far the camera may go from the map's centre before it is baked
/// again round it.
const REBAKE: f32 = 1500.0;

/// World units per texel for a view distance of `view`: all that is drawn lies on the map,
/// however far the camera has strayed since it was baked.
pub fn texel(view: f32) -> f32 {
    let needed = (view + REBAKE) / (SIZE as f32 * 0.5);
    (((needed / TEXEL_STEP).floor() + 1.0) * TEXEL_STEP).max(FINEST)
}

/// The map's image and where it lies.
#[derive(Resource)]
pub struct ClimateMap {
    pub image: Handle<Image>,
    pub badlands: Handle<Image>,
    /// World xz of texel (0, 0)'s corner; `None` before the first bake.
    origin: Option<Vec2>,
    task: Option<Task<(Vec2, [Image; 2])>>,
}

/// What a biome makes of grass: `colour * keep + brightness of colour * tint`.
/// Drawn so, and not multiplied, a saturated green can turn yellow.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tint {
    pub keep: f32,
    pub tint: Vec3,
}

/// A tint's channels are held as shares of this.
pub(crate) const TINT_MAX: f32 = 2.0;

/// The grass's tint and the share of badlands in a climate (`docs/design/biomes.md`, the
/// same weights as `WorldGen`'s biomes).
pub fn tint(heat: f32, moist: f32) -> (Tint, f32) {
    let step = |lo: f32, hi: f32, v: f32| {
        let t = ((v - lo) / (hi - lo)).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    };
    let desert = step(0.56, 0.66, heat) * step(0.49, 0.39, moist);
    let tundra = step(0.36, 0.27, heat);
    let savanna = step(0.6, 0.68, heat) * (1.0 - desert);
    let temperate = 1.0 - (desert + savanna + tundra).min(1.0);
    let lush = step(0.6, 0.7, moist) * temperate;
    let plains = step(0.42, 0.33, moist) * temperate;
    // Under autumn woods: olive, toward gold.
    let autumn = step(0.47, 0.41, heat) * (1.0 - tundra) * step(0.4, 0.5, moist);
    let mut out = Tint { keep: 1.0, tint: Vec3::ZERO };
    // Toward each biome's colour at the grass's own brightness.
    for (colour, by) in [
        (Vec3::new(0.80, 0.66, 0.26) * 2.3, (savanna + desert).min(1.0)),
        (Vec3::new(0.62, 0.78, 0.28) * 1.9, plains * 0.75),
        (Vec3::new(0.22, 0.62, 0.30) * 1.8, lush * 0.7),
        (Vec3::new(0.45, 0.66, 0.52) * 1.9, tundra * 0.6),
        (Vec3::new(0.62, 0.62, 0.22) * 2.0, autumn * 0.55),
    ] {
        out.keep *= 1.0 - by;
        out.tint = out.tint.lerp(colour, by);
    }
    (out, (desert + 0.5 * savanna).min(1.0))
}

/// The two textures of a baked map: the grass's tint (RGB of [`TINT_MAX`], A `keep`), and badlands.
pub fn textures(map: &[u8]) -> [Image; 2] {
    let (mut tints, mut badlands) = (Vec::with_capacity(map.len()), Vec::with_capacity(map.len() / 4));
    let unorm = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    for t in map.as_chunks::<4>().0 {
        let (tint, bad) = tint(t[0] as f32 / 255.0, t[1] as f32 / 255.0);
        let [r, g, b] = (tint.tint / TINT_MAX).to_array().map(unorm);
        tints.extend([r, g, b, unorm(tint.keep)]);
        badlands.push(unorm(bad));
    }
    let side = (tints.len() / 4).isqrt() as u32;
    let image = |data, format| Image::new(Extent3d { width: side, height: side, depth_or_array_layers: 1 }, TextureDimension::D2, data, format, RenderAssetUsages::RENDER_WORLD);
    [image(tints, TextureFormat::Rgba8Unorm), image(badlands, TextureFormat::R8Unorm)]
}

/// The start's climate everywhere, in one texel, to bind before the first bake lands.
pub fn neutral_images() -> [Image; 2] {
    textures(&[128, 128, 0, 255])
}

impl ClimateMap {
    pub fn new(image: Handle<Image>, badlands: Handle<Image>) -> Self {
        ClimateMap { image, badlands, origin: None, task: None }
    }
}

/// Heat and moisture per texel (RGBA8: heat, moisture, 0, 255), texel
/// centres at `origin + (i + 0.5) · texel`. Rows split over threads.
pub fn bake(gen: &WorldGen, origin: Vec2, texel: f32) -> Vec<u8> {
    let mut out = vec![0u8; SIZE * SIZE * 4];
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get()).min(8);
    let rows = SIZE.div_ceil(threads);
    std::thread::scope(|scope| {
        for (k, chunk) in out.chunks_mut(rows * SIZE * 4).enumerate() {
            scope.spawn(move || {
                for (j, px) in chunk.chunks_mut(4).enumerate() {
                    let (x, z) = (j % SIZE, k * rows + j / SIZE);
                    let c = gen.climate(origin + (Vec2::new(x as f32, z as f32) + 0.5) * texel);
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
    let texel = texel(config().view_distance);
    if let Some(task) = map.task.as_mut() {
        let Some((origin, made)) = block_on(poll_once(task)) else { return };
        map.task = None;
        // New images, not the old ones changed: the material's bind group
        // kept the textures it was made with.
        let [tints, badlands] = made.map(|image| images.add(image));
        images.remove(&std::mem::replace(&mut map.image, tints));
        images.remove(&std::mem::replace(&mut map.badlands, badlands));
        map.origin = Some(origin);
        info!("climate map baked round {}", origin + SIZE as f32 * texel * 0.5);
        if let Some(mut m) = materials.get_mut(&lod.material) {
            m.extension.params = Vec4::new(m.extension.params.x, origin.x, origin.y, 1.0 / (SIZE as f32 * texel));
            m.extension.climate = map.image.clone();
            m.extension.badlands = map.badlands.clone();
        }
        return;
    }
    let Ok(camera) = cameras.single() else { return };
    let eye = camera.translation().xz();
    let half = SIZE as f32 * texel * 0.5;
    if map.origin.is_some_and(|o| (eye - (o + half)).abs().max_element() < REBAKE) {
        return;
    }
    // Snapped to whole texels, so a re-bake lands on the same lattice.
    let origin = ((eye - half) / texel).floor() * texel;
    let gen = lod.gen.clone();
    map.task = Some(AsyncComputeTaskPool::get().spawn(async move {
        let started = std::time::Instant::now();
        let map = textures(&bake(&gen, origin, texel));
        info!("climate map made in {:.3} ms", started.elapsed().as_secs_f64() * 1e3);
        (origin, map)
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The start's grass is the texture's own, and a savanna's is straw: more red than green.
    #[test]
    fn the_start_tints_nothing_and_a_savanna_much() {
        let (start, bad) = tint(128.0 / 255.0, 128.0 / 255.0);
        assert_eq!((start, bad), (Tint { keep: 1.0, tint: Vec3::ZERO }, 0.0));
        let (savanna, bad) = tint(0.8, 0.6);
        assert!(savanna.keep < 0.4 && savanna.tint.x > savanna.tint.z * 2.0 && bad == 0.5, "{savanna:?} {bad}");
        for i in 0..100 {
            let (t, _) = tint(i as f32 / 99.0, (i * 37 % 100) as f32 / 99.0);
            assert!(t.tint.max_element() <= TINT_MAX, "{t:?} is held as shares of {TINT_MAX}");
        }
    }

    #[test]
    fn the_map_reaches_past_the_view_at_every_distance() {
        use crate::settings::options::VIEW_KM;
        for tenth in (VIEW_KM.0 * 10.0) as u32..=(VIEW_KM.1 * 10.0) as u32 {
            let view = tenth as f32 * 100.0;
            let t = texel(view);
            assert!(SIZE as f32 * t * 0.5 - REBAKE > view, "{view}: texels of {t} are too small");
            assert!(t >= FINEST && t % TEXEL_STEP == 0.0, "{view}: {t}");
        }
        assert_eq!((texel(2000.0), texel(5000.0), texel(8000.0), texel(12000.0), texel(24000.0)), (32.0, 32.0, 40.0, 56.0, 104.0));
    }

    /// The map reads what the generator says, texel by texel, and the
    /// start's climate is neutral (no tint where the tests' world is).
    #[test]
    fn the_map_holds_the_generators_climate() {
        let gen = WorldGen::default();
        let texel = texel(atlas_world::lod::VIEW);
        let origin = gen.window_centre() - SIZE as f32 * texel * 0.5;
        let data = bake(&gen, origin, texel);
        for &(x, z) in &[(0usize, 0usize), (100, 400), (511, 511), (256, 256)] {
            let c = gen.climate(origin + (Vec2::new(x as f32, z as f32) + 0.5) * texel);
            let i = (x + SIZE * z) * 4;
            assert!((data[i] as f32 / 255.0 - c.heat).abs() < 0.003);
            assert!((data[i + 1] as f32 / 255.0 - c.moist).abs() < 0.003);
        }
        let i = (256 + SIZE * 256) * 4;
        assert_eq!((data[i], data[i + 1]), (128, 128), "the start is neutral");
    }
}
