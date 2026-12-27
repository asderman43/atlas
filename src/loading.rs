//! Start-up: the world built on the async pool behind a progress line,
//! then put in place; then [`AppState::Playing`](crate::app::AppState),
//! with [`WorldReady`] saying since when.

use crate::app::FAR;
use crate::app::fog;
use crate::app::SUN;
use crate::dev::config::config;
use crate::dev::dig_override;
use crate::dev::view_override;
use crate::persist::SLOTS;
use crate::persist::HeldSlots;
use crate::persist::load_at_start;
use crate::persist::world_files;
use crate::terrain::window::WORLD_CHUNKS;
use crate::terrain::window::build_window;
use crate::ui::Hud;
use crate::ui::MenuPanel;
use std::sync::Arc;

use bevy::{
    camera::visibility::RenderLayers,
    core_pipeline::prepass::DepthPrepass,
    light::CascadeShadowConfigBuilder,
    pbr::{DistanceFog, FogFalloff},
    prelude::*,
    render::{
        occlusion_culling::OcclusionCulling,
        render_resource::WgpuFeatures,
        renderer::RenderDevice,
        view::Msaa,
    },
};
use bevy::tasks::{block_on, AsyncComputeTaskPool, Task};

use atlas_voxel::{size::PER_UNIT, Material, S_MAX};
use atlas_world::{edits::EditStore, generator::{WorldGen, START}, lod::Window as LodWindow, regions::ChunkSaves, save::Loaded, terrain::{brush, Terrain}};
use crate::{render::{
        terrain::material::{terrain_material, TerrainMaterial},
        terrain::array::{self, Layers, Shape},
        light::torches::Torches,
    }, play::camera::NoclipCamera, terrain::stream::TerrainLod, visibility::{objects::HIDDEN_LAYER, CULLED_LAYER}};

/// The world being built at startup, on the async pool, so the window
/// opens and draws at once (a progress line) instead of a black screen
/// while it generates.
#[derive(Resource)]
pub(crate) struct Loading {
    pub(crate) task: Task<Box<World0>>,
    pub(crate) progress: Arc<StartProgress>,
}

/// How far the startup build is ([`Loading`]).
#[derive(Default)]
pub(crate) struct StartProgress {
    /// The stage it is in: an index into [`STAGES`].
    pub(crate) stage: std::sync::atomic::AtomicUsize,
}

pub(crate) const STAGES: [&str; 4] = ["reading the save", "generating the window", "making the terrain's textures", "copying the old saves to their new place"];

/// The world is in place but its terrain is still being built round the
/// camera ([`TerrainLod::start_all`]): the progress line stays up, and the
/// game waits.
#[derive(Resource)]
pub(crate) struct Starting;

/// The world the startup task built, for [`finish_loading`] to put in
/// place: everything [`setup`] used to build on the main thread.
pub(crate) struct World0 {
    pub(crate) terrain: Terrain,
    pub(crate) textures: Layers,
    pub(crate) lod: TerrainLod,
    pub(crate) culling: crate::visibility::Culling,
    pub(crate) chunk_saves: ChunkSaves,
    pub(crate) edits: EditStore,
    pub(crate) torches: Vec<Vec3>,
    pub(crate) held: HeldSlots,
    pub(crate) eye: Vec3,
    pub(crate) focus: Vec3,
}

/// Set once the world is in place: when (in seconds of [`Time`]), for the
/// scripted runs' timings.
#[derive(Resource, Clone, Copy)]
pub struct WorldReady {
    pub at: f32,
}

#[derive(Component)]
pub(crate) struct LoadingScreen;

/// Starts the world's build on the async pool, and shows a progress line
/// meanwhile.
pub(crate) fn setup(mut commands: Commands, device: Res<RenderDevice>) {
    let progress = Arc::new(StartProgress::default());
    let task = {
        let progress = progress.clone();
        // Beside the world: only the first start, which makes them from the files, is
        // longer than the world's build.
        let shape = Shape::new(config().texture_side, device.features().contains(WgpuFeatures::TEXTURE_COMPRESSION_BC) && !crate::dev::exp("nobc"));
        let textures = AsyncComputeTaskPool::get().spawn(async move { load_textures(shape) });
        AsyncComputeTaskPool::get().spawn(async move { Box::new(build_world(&progress, textures).await) })
    };
    commands.insert_resource(Loading { task, progress });
    commands.spawn((LoadingScreen, Camera2d));
    commands.spawn((
        LoadingScreen,
        Text::new("Generating the world"),
        TextFont { font_size: FontSize::Px(22.0), ..default() },
        Node { position_type: PositionType::Absolute, bottom: Val::Px(40.0), left: Val::Px(40.0), ..default() },
    ));
}

/// The terrain's textures, from the cache or the files.
fn load_textures(shape: Shape) -> Layers {
    let started = std::time::Instant::now();
    let layers = array::load(&crate::asset_dir().join("textures/terrain"), &config().data.join("cache/terrain.bin"), shape);
    info!("terrain textures loaded in {:.3} ms: {} of {}², {:.1} MB", started.elapsed().as_secs_f64() * 1e3, layers.repeats.len(), shape.side, shape.bytes() as f64 / 1e6);
    layers
}

/// Says so if the game's `chunks.yaml` was changed since it was built (`atlas_voxel::size`).
fn check_sizes() {
    let path = crate::asset_dir().join("world/chunks.yaml");
    let changed = atlas_voxel::size::not_built_in(&std::fs::read_to_string(&path).unwrap_or_default());
    if !changed.is_empty() {
        warn!("{}: {} not as the game was built, which goes on as it was: `cargo run` builds it again", path.display(), changed.join(", "));
    }
}

/// How the world is made: the game's file, or the one of `--generation`.
fn generation() -> atlas_world::generator::Params {
    let path = config().generation.clone().unwrap_or_else(|| crate::asset_dir().join("world/generation.yaml"));
    let (params, warnings) = crate::settings::generation::read(&path);
    warnings.iter().for_each(|w| warn!("{w}"));
    params
}

/// The startup build, off the main thread: the save, the window, and every
/// terrain node around the camera.
pub(crate) async fn build_world(progress: &StartProgress, textures: Task<Layers>) -> World0 {
    use std::sync::atomic::Ordering::Relaxed;
    check_sizes();
    let mut generator = WorldGen::new(generation());
    // The last save, if there is one to load.
    let (save, held) = load_at_start(&generator, |_| progress.stage.store(3, Relaxed));
    if let Some((save, _)) = save.as_ref().filter(|(s, _)| s.seed != generator.seed) {
        info!("the world keeps its seed, {}: that of the generation file, {}, is for new ones", save.seed, generator.seed);
        generator = generator.with_seed(save.seed);
    }
    progress.stage.store(0, Relaxed);
    if let Some((_, loaded)) = &save {
        let edited = loaded.edits.saved().keys().filter(|c| loaded.edits.saved().edited(*c)).count();
        info!("loaded {}: {} chunks, {edited} with edits{}", world_files(1).path().display(), loaded.chunks.len(), if loaded.upgraded { " (old region format: the next save rewrites it)" } else { "" });
    }
    // The save's time of day is left: there is no day cycle now.
    let (mut origin, camera, Loaded { mut edits, chunks, felled, torches, upgraded }) = match save {
        Some((save, loaded)) => (save.origin, Some(save.camera), loaded),
        None => (IVec3::ZERO, None, Loaded { edits: EditStore::default(), chunks: Default::default(), felled: Default::default(), torches: Vec::new(), upgraded: false }),
    };
    // Without a save, camera and window start at the middle of the start's land.
    let centre = Vec3::new(START.x / 2.0, 20.0, START.y / 2.0);
    if camera.is_none() {
        let around = LodWindow { chunks: WORLD_CHUNKS, origin };
        origin = around.follow(centre, Some(generator.shape(centre.x, centre.z).height)).unwrap_or(around).origin;
    }
    // A replay starts with the window where its path starts, as
    // `follow_camera_with_window` would put it.
    let replay = crate::dev::replay::start_view();
    if let Some((eye, _)) = replay {
        let height = generator.shape(eye.x, eye.z).height;
        let focus = Vec3::new(eye.x, eye.y.min(height + 8.0), eye.z);
        let around = LodWindow { chunks: WORLD_CHUNKS, origin };
        origin = around.follow(focus, Some(height)).unwrap_or(around).origin;
    }
    // Slot 1 holds these chunks as they are (if it was loaded, and in the
    // current region format: an old one is written whole next time).
    let mut chunk_saves = ChunkSaves::new(SLOTS as usize);
    if !chunks.is_empty() && !upgraded {
        chunk_saves.synced[0] = Some(chunks.clone());
    }
    chunk_saves.visited = chunks;
    progress.stage.store(1, Relaxed);
    // Scripted digs, anywhere in the world: each in a window around it,
    // recorded as edits.
    for (centre, radius) in dig_override() {
        let around = LodWindow::at_origin(WORLD_CHUNKS);
        let at = around.follow(centre, None).unwrap_or(around).origin;
        let mut terrain = Terrain::new_at(WORLD_CHUNKS, at);
        generator.generate(&mut terrain);
        edits.apply(&mut terrain);
        let local = terrain.local(centre);
        let (lo, hi) = brush(&mut terrain, local, radius * PER_UNIT, true, Material::Stone, S_MAX as f32);
        edits.record(&terrain, lo, hi);
    }
    let terrain = build_window(&generator, &edits, origin, None);

    let (eye, focus) = view_override().or(replay).or(camera).unwrap_or((centre + Vec3::new(-100.0, 90.0, 150.0), centre));

    // Terrain: built round the camera once this is in place. The material
    // is set then.
    progress.stage.store(2, Relaxed);
    let waited = std::time::Instant::now();
    let textures = textures.await;
    info!("waited {:.3} ms for the terrain textures", waited.elapsed().as_secs_f64() * 1e3);
    let mut lod = TerrainLod::new(generator.clone(), LodWindow { chunks: WORLD_CHUNKS, origin }, Handle::default());
    lod.felled = felled;
    lod.far_cache = crate::terrain::stream::far::open(&config().data, &generator);
    let culling = crate::visibility::Culling::default();
    World0 { terrain, textures, lod, culling, chunk_saves, edits, torches, held, eye, focus }
}

/// Shows the startup build's progress; when it lands, puts the world in
/// place: light, terrain, camera, HUD.
#[allow(clippy::too_many_arguments)]
pub(crate) fn finish_loading(
    mut commands: Commands,
    mut next: ResMut<NextState<crate::app::AppState>>,
    loading: Option<ResMut<Loading>>,
    time: Res<Time>,
    mut screen: Query<(Entity, Option<&mut Text>), With<LoadingScreen>>,
    starting: Option<Res<Starting>>,
    (lod, culling): (Option<Res<TerrainLod>>, Option<Res<crate::visibility::Culling>>),
    mut images: ResMut<Assets<Image>>,
    mut terrain_materials: ResMut<Assets<TerrainMaterial>>,
    mut tree_materials: ResMut<Assets<crate::render::foliage::trees::TreeMaterial>>,
    mut card_materials: ResMut<Assets<crate::render::foliage::impostors::CardMaterial>>,
) {
    use std::sync::atomic::Ordering::Relaxed;
    let dots = ".".repeat(1 + (time.elapsed_secs() * 2.0) as usize % 3);
    let mut show = |line: String| {
        for (_, text) in &mut screen {
            if let Some(mut text) = text {
                text.0 = line.clone();
            }
        }
    };
    // In place, the terrain still building round the camera.
    if starting.is_some() {
        let Some(lod) = lod else { return };
        let (done, total) = lod.start_progress();
        if done < total || lod.building() > 0 || culling.is_some_and(|c| !c.sight().settled()) {
            show(format!("Generating the world: building the terrain round the camera ({done} of {total} pieces){dots}"));
            return;
        }
        let [ground, trees] = lod.mesh_bytes();
        info!("terrain: {done} pieces, in {:.1}s; ground {} k triangles {:.0} MB, trees {:.0} MB, {} out of sight", time.elapsed_secs(), ground.1 / 1000, ground.2 as f32 / 1e6, trees.2 as f32 / 1e6, lod.beyond_count());
        commands.remove_resource::<Starting>();
        for (e, _) in &screen {
            commands.entity(e).despawn();
        }
        commands.insert_resource(WorldReady { at: time.elapsed_secs() });
        next.set(crate::app::AppState::Playing);
        return;
    }
    let Some(mut loading) = loading else { return };
    if !loading.task.is_finished() {
        show(format!("Generating the world: {}{dots}", STAGES[loading.progress.stage.load(Relaxed)]));
        return;
    }
    let world = *block_on(&mut loading.task);
    commands.remove_resource::<Loading>();
    // The 3D camera takes over; the progress line stays on it.
    for (e, text) in &screen {
        if text.is_none() {
            commands.entity(e).despawn();
        }
    }
    let World0 { terrain, textures, mut lod, culling, chunk_saves, edits, torches, held, eye, focus } = world;
    commands.insert_resource(chunk_saves);
    // A slot held is one this session isn't kept in: say so where the player looks.
    if let Some(why) = held.0[0].as_ref().filter(|_| crate::persist::saves_enabled()) {
        commands.insert_resource(crate::persist::SaveStatus { message: format!("slot 1 will not be saved to: {why}"), shown_until: f32::INFINITY });
    }
    commands.insert_resource(held);
    commands.insert_resource(Torches(torches));

    // Light (off unless `ATLAS_EXP=lit`: `render/light/mod.rs`), camera, HUD.
    let full_shadows = crate::dev::exp("fullshadows");
    if crate::render::light::lit() {
        if !full_shadows {
            commands.insert_resource(bevy::light::DirectionalLightShadowMap { size: 1024 });
        }
        commands.spawn((
            DirectionalLight { illuminance: 10_000.0, color: Color::srgb(1.0, 0.96, 0.88), shadow_maps_enabled: !crate::dev::exp("noshadows"), ..default() },
            // Culled terrain and trees still cast shadows: the sun sees their layers.
            RenderLayers::from_layers(&[0, CULLED_LAYER, HIDDEN_LAYER]),
            // Sharp near the camera, out to a few hundred units; farther terrain
            // casts none (`stream.rs`), and fog takes over.
            // Two cascades to 450 (the second holds every level-0 node in
            // reach): three cost ~1.5 ms more GPU a frame on the laptop
            // (`docs/research/frame-pacing.md`); fog has taken over by then anyway.
            // ATLAS_EXP=fullshadows: three cascades, 2048 maps, Gaussian filter.
            CascadeShadowConfigBuilder { num_cascades: if full_shadows { 3 } else { 2 }, first_cascade_far_bound: 30.0, maximum_distance: 450.0, ..default() }.build(),
            Transform::from_translation(SUN).looking_at(Vec3::ZERO, Vec3::Y),
        ));
        // Sky-tinted fill; terrain.wesl adds the hemisphere's ground bounce.
        commands.insert_resource(GlobalAmbientLight { color: Color::srgb(0.75, 0.85, 1.0), brightness: 900.0, ..default() });
    } else {
        commands.insert_resource(GlobalAmbientLight { brightness: 0.0, ..default() });
    }

    let climate = crate::render::terrain::climate::neutral_images(&lod.gen).map(|image| images.add(image));
    commands.insert_resource(crate::render::terrain::climate::ClimateMap::new(climate[0].clone(), climate[1].clone()));
    let repeats = textures.repeats;
    let [textures, broad] = textures.images().map(|image| images.add(image));
    lod.material = terrain_materials.add(terrain_material(textures, repeats, climate, broad));
    lod.tree_material = tree_materials.add(crate::render::foliage::trees::tree_material());
    // Far trees as cards (`docs/design/far-trees.md`); ATLAS_NO_CARDS keeps
    // one shape per tree, to compare.
    if !crate::dev::config::config().no_cards {
        use crate::render::foliage::{impostors, trees::tree_fade};
        let started = std::time::Instant::now();
        let atlas = impostors::bake();
        let (albedo, normal) = impostors::atlas_images(&atlas);
        lod.card_material = card_materials.add(impostors::card_material(images.add(albedo), images.add(normal), tree_fade()));
        lod.card_extents = Some(atlas.extents);
        info!("tree cards baked in {:.1?}", started.elapsed());
    }
    lod.start_all(eye);
    commands.insert_resource(culling);
    commands.insert_resource(Starting);
    let (colour, start, end) = fog(crate::dev::config::config().view_distance);
    let mut camera = commands.spawn((
        Camera3d::default(),
        Projection::Perspective(PerspectiveProjection { far: FAR, fov: crate::dev::config::config().fov.to_radians(), ..default() }),
        Msaa::Off,
        DepthPrepass,
        Transform::from_translation(eye).looking_at(focus, Vec3::Y),
        NoclipCamera::from_transform(&Transform::from_translation(eye).looking_at(focus, Vec3::Y)),
        DistanceFog {
            color: colour,
            falloff: FogFalloff::Linear { start, end },
            ..default()
        },
    ));
    // Bevy's own GPU occlusion culling, to compare against
    // ours: `docs/culling.md` option A.
    if crate::dev::config::config().gpu_cull {
        camera.insert(OcclusionCulling);
    }
    // Cheap shadows (`docs/research/frame-pacing.md`): the 2×2 hardware filter and
    // 1024² maps, ~1.3 ms less GPU a frame than Gaussian on 2048².
    if !full_shadows {
        camera.insert(bevy::light::ShadowFilteringMethod::Hardware2x2);
    }
    if crate::dev::exp("noprepass") {
        camera.remove::<DepthPrepass>();
    }
    commands.spawn((
        MenuPanel,
        Text::new(""),
        TextFont { font_size: FontSize::Px(15.0), ..default() },
        BackgroundColor(Color::srgba(0.0, 0.0, 0.0, 0.5)),
        Node { position_type: PositionType::Absolute, top: Val::Px(30.0), left: Val::Px(6.0), padding: UiRect::all(Val::Px(6.0)), ..default() },
        Visibility::Hidden,
    ));
    commands.spawn((
        Hud,
        Text::new(""),
        TextFont { font_size: FontSize::Px(15.0), ..default() },
        Node { position_type: PositionType::Absolute, bottom: Val::Px(8.0), left: Val::Px(10.0), ..default() },
    ));

    commands.insert_resource(terrain);
    commands.insert_resource(lod);
    commands.insert_resource(edits);
}
