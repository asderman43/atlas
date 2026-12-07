//! The demo app: a generated world, meshed per chunk, with live water and
//! editing.
//!
//! Controls (aim with the mouse cursor):
//! - **E**: dig, **R**: build stone, **F**: pour water. Hold the key: the
//!   brush works continuously, a little every frame.
//! - **G**: toggle the mountain spring
//! - **T**: cycle the vertex snap (4, 8, 2 slots per cell, off)
//! - **V**: run the water tick on the GPU or the CPU (CPU by default: faster
//!   at this size, see `water/gpu.rs`)
//! - Orbit, pan and zoom with the mouse (PanOrbitCamera).
//!
//! `BEVY_VERSE_SCREENSHOT=out.png` saves a screenshot after a few seconds and
//! exits (after `BEVY_VERSE_SCREENSHOT_SECS`, default 6);
//! `BEVY_VERSE_VIEW=x,y,z,fx,fy,fz` sets the camera position and focus;
//! `BEVY_VERSE_DIG=x,y,z,r;...` digs spheres into the world before it
//! starts, to look at exposed ground; `BEVY_VERSE_FAR_POUR=x,z,cells;...`
//! pours water into the far sim (outside the window) at start, as F does
//! out there.
//!
//! The window (the editable, simulated box) follows the camera's focus
//! ([`LodWindow::follow`]): when it moves, the water of the columns it
//! leaves is parked ([`ParkedWater`]), the edits stay in the [`EditStore`],
//! and the new window is generated with both laid back over it.

use crate::voxel_terrain::render::{MainCamera, WaterCamera};
use crate::voxel_terrain::sound::{Sfx, Shot};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

use bevy::{
    core_pipeline::prepass::DepthPrepass,
    pbr::{CascadeShadowConfigBuilder, DistanceFog, FogFalloff, MaterialPlugin, NotShadowCaster, NotShadowReceiver},
    prelude::*,
    render::{
        renderer::{RenderDevice, RenderQueue},
        experimental::occlusion_culling::OcclusionCulling,
        view::{Msaa, NoFrustumCulling, RenderLayers},
    },
};
use bevy::tasks::{block_on, futures_lite::future::poll_once, AsyncComputeTaskPool, ComputeTaskPool, Task};
use bevy_panorbit_camera::{PanOrbitCamera, PanOrbitCameraSystemSet};

use super::{
    isosurface::{density_from_distance, dual, Material, Sample, CHANNELS, S_MAX},
    render::{
        terrain_material::{terrain_material, TerrainMaterial},
        sea::{far_mesh, lake_mesh, river_mesh, spawn_sea, surfaces_mesh, SeaMaterial, SeaMaterials},
        sky::{follow_camera, spawn_sky, SkyMaterial},
        textures::terrain_textures,
        torches::{Torches, TAKE_REACH},
    },
    water::{
        render::{underwater_overlay, water_material, WaterField, WaterMaterial, WaterPass, BLEND_SECS},
        cells::WaterCells,
        volume::{blank_like, clear_uploads, field_image, region_dims, WaterBricks, WaterVolume, WaterVolumePlugin},
        gpu::GpuWaterSim,
        far::{self, Ground},
        parked::{river_columns, window_covers, window_levels, world_ground, ParkedWater},
        sim::{Source, WaterSim, FULL},
    },
    player::{PlayMode, PlayerPlugin},
    stream::{cull_terrain, replace_mesh, stream_terrain, TerrainLod, CULLED_LAYER},
    render::sea::{Sea, SeaMeshes},
    world::{
        edits::EditStore,
        generator::{WorldGen, GROUND_FLOOR, LAKE_CELL, SEA_LEVEL},
        lod::{NodeKey, Window as LodWindow},
        regions::{chunk_samples, encode, owned_of, ChunkSaves, Regions},
        save::{Loaded, SaveGame},
        terrain::{Terrain, STRIDE},
    },
};

/// Chunks in the dense window: editable, simulated, always full detail.
pub const WORLD_CHUNKS: UVec3 = crate::voxel_terrain::world::generator::WINDOW_CHUNKS;

/// Water simulation ticks per second.
pub const WATER_HZ: f64 = 20.0;

/// Direction towards the sun.
const SUN: Vec3 = Vec3::new(-0.55, 0.62, 0.55);

/// Distance fog: colour, start, end. The water shader applies it too. It
/// ends inside the LOD view distance (`lod::VIEW`), so nothing pops at the
/// horizon.
const FOG: (Color, f32, f32) = (Color::srgb(0.62, 0.77, 0.94), 260.0, 3200.0);

/// The camera's far plane: beyond the fog and the sky dome.
const FAR: f32 = 12_000.0;

pub struct VoxelWorldPlugin;

impl Plugin for VoxelWorldPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            MaterialPlugin::<TerrainMaterial>::default(),
            MaterialPlugin::<WaterMaterial>::default(),
            MaterialPlugin::<SkyMaterial>::default(),
            MaterialPlugin::<SeaMaterial>::default(),
            MaterialPlugin::<crate::voxel_terrain::render::trees::TreeMaterial>::default(),
            MaterialPlugin::<crate::voxel_terrain::render::impostors::CardMaterial>::default(),
            MaterialPlugin::<crate::voxel_terrain::render::weather::PrecipMaterial> { prepass_enabled: false, shadows_enabled: false, ..default() },
            MaterialPlugin::<crate::voxel_terrain::render::fireflies::FireflyMaterial> { prepass_enabled: false, shadows_enabled: false, ..default() },
            WaterVolumePlugin,
            crate::voxel_terrain::render::torches::TorchPlugin,
            crate::voxel_terrain::sound::SoundPlugin,
            // Scripted runs (a fixed view, a fly-through) keep the free camera.
            // BEVY_VERSE_PLAY plays the character in them too.
            PlayerPlugin {
                play: std::env::var("BEVY_VERSE_PLAY").is_ok() || (view_override().is_none() && std::env::var("BEVY_VERSE_FLY").is_err()),
            },
        ))
        .insert_resource(Time::<Fixed>::from_hz(WATER_HZ))
        .insert_resource(ClearColor(Color::srgb(0.56, 0.74, 0.93)))
        .init_resource::<DirtyChunks>()
        .init_resource::<WaterChanges>()
        .init_resource::<TerrainSettings>()
        .init_resource::<SaveStatus>()
        // BEVY_VERSE_DEBUG: start with the F1 page open (screenshot runs).
        .insert_resource(Menus { open: std::env::var("BEVY_VERSE_DEBUG").is_ok().then_some(KeyCode::F1) })
        .add_systems(Update, toggle_menus)
        .add_systems(Update, crate::voxel_terrain::render::climate::follow_climate.run_if(world_ready).run_if(resource_exists::<crate::voxel_terrain::render::climate::ClimateMap>))
        .init_resource::<EditStore>()
        .init_resource::<ParkedWater>()
        .init_resource::<WindowMove>()
        .init_resource::<FarGrounds>()
        .init_resource::<FarJob>()
        .init_resource::<FarPatch>()
        .init_resource::<BuildMaterial>()
        .init_resource::<SaveSlot>()
        .init_resource::<LakeSheets>()
        .add_systems(Last, save_on_exit.run_if(world_ready))
        .insert_resource(crate::voxel_terrain::render::cave::DayFog(FOG, 1.0))
        .insert_resource(day_cycle())
        .insert_resource(weather())
        .init_resource::<crate::voxel_terrain::render::cave::Underground>()
        .add_systems(Startup, (setup, init_gpu_water, crate::voxel_terrain::render::cave::spawn_lantern, spawn_brush))
        .add_systems(Update, crate::voxel_terrain::render::cave::cave_light.after(hud).after(crate::voxel_terrain::render::daylight::run_day).run_if(world_ready))
        .add_systems(Update, crate::voxel_terrain::render::daylight::run_day.after(crate::voxel_terrain::render::weather::run_weather).run_if(world_ready))
        .add_systems(Update, crate::voxel_terrain::render::weather::run_weather.run_if(world_ready))
        .add_systems(Startup, crate::voxel_terrain::render::weather::spawn_precip)
        .init_resource::<crate::voxel_terrain::render::fireflies::Swarm>()
        .add_systems(Startup, crate::voxel_terrain::render::fireflies::spawn_fireflies)
        .add_systems(Update, crate::voxel_terrain::render::fireflies::run_fireflies.after(crate::voxel_terrain::render::weather::run_weather).run_if(world_ready))
        .add_systems(Startup, crate::voxel_terrain::animals::setup_herd)
        .add_systems(Update, (crate::voxel_terrain::animals::spawn_animals, crate::voxel_terrain::animals::move_animals).chain().run_if(world_ready))
        .add_systems(Update, finish_loading.before(follow_camera_with_window))
        // Streams from the start-up build on (`TerrainLod::start_all`).
        .add_systems(Update, stream_terrain.after(step_far_water).before(cull_terrain).run_if(resource_exists::<TerrainLod>))
        .add_systems(First, clear_uploads)
        .add_systems(
            PostUpdate,
            (keep_camera_off_waterline.after(PanOrbitCameraSystemSet), follow_camera, crate::voxel_terrain::render::trees::follow_focus)
                .chain()
                .run_if(world_ready)
                .before(TransformSystem::TransformPropagate),
        )
        .add_systems(
            Update,
            (
                follow_camera_with_window,
                edit,
                show_brush,
                pick_material,
                place_torch,
                toggle_spring,
                cycle_snap,
                toggle_water_gpu,
                toggle_culling,
                save_on_key,
                load_on_key,
                remesh_dirty_chunks,
                step_far_water,
                cull_terrain,
                track_visited,
                show_lake_sheets,
                update_water,
                hud,
            )
                .chain()
                .run_if(world_ready),
        )
        .add_systems(FixedUpdate, step_water.run_if(world_ready))
        .add_systems(Update, (toggle_half_water, size_water_target).run_if(world_ready));
        if let Some(v) = fly_velocity() {
            app.insert_resource(Fly { velocity: v, worst: 0.0, frames: 0, slow: 0 })
                .add_systems(Update, fly.before(follow_camera_with_window).run_if(world_ready));
        }
        if let Some(script) = scripted_keys() {
            app.insert_resource(script)
                .add_systems(PreUpdate, press_scripted_keys.after(bevy::input::InputSystem).run_if(world_ready));
        }
        if let Ok(path) = std::env::var("BEVY_VERSE_SCREENSHOT") {
            app.insert_resource(ScreenshotAfter { path, frames: 0, taken: None, saved: Default::default() })
                .add_systems(Update, screenshot_and_exit.run_if(world_ready));
        }
    }
}

#[derive(Resource)]
struct ScreenshotAfter {
    path: String,
    frames: u32,
    taken: Option<u32>,
    /// Screenshots written so far: the app exits once all are (a fixed
    /// count of frames could end it before a capture had come back).
    saved: std::sync::Arc<std::sync::atomic::AtomicU32>,
}

/// Lets the world settle for a few seconds, saves one screenshot, exits.
///
/// With `BEVY_VERSE_FRAMES=n`, saves `n` consecutive frames instead
/// (`path` with `_000`, `_001`, ... before the extension), to look for
/// flicker and stepping; with `BEVY_VERSE_MOVE=dx,dy,dz,fx,fy,fz` the
/// camera and its focus move that much per frame meanwhile (with
/// `BEVY_VERSE_VIEW`, which keeps the mouse out of it).
#[allow(clippy::too_many_arguments)]
fn screenshot_and_exit(
    mut commands: Commands,
    mut shot: ResMut<ScreenshotAfter>,
    time: Res<Time>,
    ready: Res<WorldReady>,
    mut camera: Query<&mut Transform, MainCamera>,
    mut exit: EventWriter<AppExit>,
    diagnostics: Res<bevy::diagnostic::DiagnosticsStore>,
    lod: Res<TerrainLod>,
) {
    use bevy::render::view::screenshot::{save_to_disk, Screenshot};
    let count: u32 = std::env::var("BEVY_VERSE_FRAMES").ok().and_then(|s| s.parse().ok()).unwrap_or(1).max(1);
    shot.frames += 1;
    match shot.taken {
        None if time.elapsed_secs() - ready.at > shot_delay() && shot.frames > 30 => {
            shot.taken = Some(shot.frames);
            // The frame time when the shot is taken (smoothed), for
            // comparing settings in a scripted run.
            use bevy::diagnostic::FrameTimeDiagnosticsPlugin;
            if let Some(ms) = diagnostics.get(&FrameTimeDiagnosticsPlugin::FRAME_TIME).and_then(|d| d.average()) {
                info!("frame time at the shot: {ms:.2} ms (average of the last {} frames)", diagnostics.get(&FrameTimeDiagnosticsPlugin::FRAME_TIME).map_or(0, |d| d.history_len()));
                // With BEVY_VERSE_GPU_TIMES, each render pass's times.
                let mut passes: Vec<(String, f64)> = diagnostics.iter().filter(|d| d.path().as_str().starts_with("render/")).filter_map(|d| Some((d.path().as_str().to_string(), d.average()?))).collect();
                passes.sort_by(|a, b| b.1.total_cmp(&a.1));
                for (path, v) in passes.iter().filter(|(p, _)| p.ends_with("elapsed_gpu") || p.ends_with("elapsed_cpu")) {
                    info!("  {path}: {v:.3} ms");
                }
                let (trees, triangles) = lod.tree_counts();
                info!("trees: {} k triangles in {trees} nodes", triangles / 1000);
            }
        }
        _ => {}
    }
    let Some(start) = shot.taken else { return };
    let k = shot.frames - start;
    if k < count {
        let path = if count == 1 {
            shot.path.clone()
        } else {
            let p = std::path::Path::new(&shot.path);
            let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("shot");
            let ext = p.extension().and_then(|s| s.to_str()).unwrap_or("png");
            p.with_file_name(format!("{stem}_{k:03}.{ext}")).to_string_lossy().into_owned()
        };
        let saved = shot.saved.clone();
        let mut save = save_to_disk(path);
        commands.spawn(Screenshot::primary_window()).observe(move |captured: Trigger<bevy::render::view::screenshot::ScreenshotCaptured>| {
            save(captured);
            saved.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        });
        if let (Some((_, focus)), Some(step)) = (view_override(), move_per_frame()) {
            if let Ok(mut t) = camera.single_mut() {
                t.translation += step.0;
                let f = focus + step.1 * (k + 1) as f32;
                t.look_at(f, Vec3::Y);
            }
        }
    } else if shot.saved.load(std::sync::atomic::Ordering::SeqCst) >= count || k > count + 2000 {
        exit.write(AppExit::Success);
    }
}

/// `BEVY_VERSE_FLY=vx,vz[,vy]`: the camera and its focus glide at this
/// speed (units per second), to watch the window follow (`vy` climbs, so it
/// changes height bands); frame times are logged.
#[derive(Resource)]
struct Fly {
    velocity: Vec3,
    worst: f32,
    frames: u32,
    slow: u32,
}

fn fly_velocity() -> Option<Vec3> {
    let v: Vec<f32> = std::env::var("BEVY_VERSE_FLY").ok()?.split(',').filter_map(|s| s.trim().parse().ok()).collect();
    (v.len() == 2 || v.len() == 3).then(|| Vec3::new(v[0], v.get(2).copied().unwrap_or(0.0), v[1]))
}

fn fly(time: Res<Time>, mut state: ResMut<Fly>, mut camera: Query<(&mut Transform, Option<&mut PanOrbitCamera>), MainCamera>) {
    let dt = time.delta_secs();
    // The first frames build the world; after that, a frame over 50 ms is
    // a hitch.
    state.frames += 1;
    if state.frames > 20 {
        state.worst = state.worst.max(dt);
        if dt > 0.05 {
            state.slow += 1;
            info!("slow frame: {:.1} ms", dt * 1000.0);
        }
        if state.frames.is_multiple_of(120) {
            info!("fly: {} frames, worst {:.1} ms, {} over 50 ms", state.frames, state.worst * 1000.0, state.slow);
        }
    }
    let step = state.velocity * dt.min(0.1);
    if let Ok((mut t, orbit)) = camera.single_mut() {
        t.translation += step;
        if let Some(mut o) = orbit {
            o.focus += step;
            o.target_focus += step;
        }
    }
}

/// Camera and focus motion per captured frame: `BEVY_VERSE_MOVE`.
fn move_per_frame() -> Option<(Vec3, Vec3)> {
    let v: Vec<f32> = std::env::var("BEVY_VERSE_MOVE").ok()?.split(',').filter_map(|s| s.trim().parse().ok()).collect();
    (v.len() == 6).then(|| (Vec3::new(v[0], v[1], v[2]), Vec3::new(v[3], v[4], v[5])))
}

/// Seconds before the screenshot: `BEVY_VERSE_SCREENSHOT_SECS`, default 6.
fn shot_delay() -> f32 {
    std::env::var("BEVY_VERSE_SCREENSHOT_SECS").ok().and_then(|s| s.parse().ok()).unwrap_or(6.0)
}

/// The clock: from [`daylight::START`](crate::voxel_terrain::render::daylight::START)
/// or `BEVY_VERSE_TIME` (0 sunrise, 0.25 noon, 0.5 sunset, 0.75 midnight);
/// still in screenshot runs, so they compare.
fn day_cycle() -> crate::voxel_terrain::render::daylight::DayCycle {
    use crate::voxel_terrain::render::daylight::{DayCycle, START};
    let t = std::env::var("BEVY_VERSE_TIME").ok().and_then(|v| v.parse().ok()).unwrap_or(START);
    DayCycle::new(t, std::env::var("BEVY_VERSE_SCREENSHOT").is_err())
}

/// The weather: `BEVY_VERSE_WEATHER=rain` (or a strength 0..1) holds it,
/// `clearing` starts with a shower ending, `storm` with a downpour and
/// lightning;
/// screenshot runs hold it clear; otherwise spells come and go.
fn weather() -> crate::voxel_terrain::render::weather::Weather {
    use crate::voxel_terrain::render::weather::Weather;
    if std::env::var("BEVY_VERSE_WEATHER").ok().as_deref() == Some("storm") {
        // Pouring, with lightning (the spells go on, so nothing is held).
        let mut w = Weather::new(None);
        w.rain = 1.0;
        w.target = 1.0;
        return w;
    }
    if std::env::var("BEVY_VERSE_WEATHER").ok().as_deref() == Some("clearing") {
        // A shower just clearing (rainbow by day), then the spells as usual.
        let mut w = Weather::new(None);
        w.rain = 0.3;
        return w;
    }
    let held = match std::env::var("BEVY_VERSE_WEATHER").ok().as_deref() {
        Some("rain") => Some(1.0),
        Some("clear") => Some(0.0),
        Some(v) => v.parse().ok(),
        None => std::env::var("BEVY_VERSE_SCREENSHOT").is_ok().then_some(0.0),
    };
    Weather::new(held)
}

/// The camera from `BEVY_VERSE_VIEW`, if set: position and focus.
fn view_override() -> Option<(Vec3, Vec3)> {
    let v: Vec<f32> = std::env::var("BEVY_VERSE_VIEW").ok()?.split(',').filter_map(|s| s.trim().parse().ok()).collect();
    (v.len() == 6).then(|| (Vec3::new(v[0], v[1], v[2]), Vec3::new(v[3], v[4], v[5])))
}

/// Scripted key presses, from `BEVY_VERSE_PRESS`: `key@seconds` (pressed
/// for one frame) or `key@from-to` (held), separated by `,` (keys F5, F6,
/// F9, G, T, V, Tab, W, A, S, D, Space, Shift): for testing saves, loads
/// and the character without a keyboard.
#[derive(Resource)]
struct ScriptedKeys {
    /// Key, start, end (`None`: one frame).
    script: Vec<(KeyCode, f32, Option<f32>)>,
    /// Pressed for one frame last frame: released now.
    tapped: Vec<KeyCode>,
}

fn scripted_keys() -> Option<ScriptedKeys> {
    let v = std::env::var("BEVY_VERSE_PRESS").ok()?;
    let script = v
        .split(',')
        .filter_map(|k| {
            let (name, at) = k.split_once('@')?;
            let code = match name.trim() {
                "F1" => KeyCode::F1,
                "F5" => KeyCode::F5,
                "F6" => KeyCode::F6,
                "F9" => KeyCode::F9,
                "G" => KeyCode::KeyG,
                "T" => KeyCode::KeyT,
                "V" => KeyCode::KeyV,
                "C" => KeyCode::KeyC,
                "E" => KeyCode::KeyE,
                "R" => KeyCode::KeyR,
                "F" => KeyCode::KeyF,
                "Q" => KeyCode::KeyQ,
                "N" => KeyCode::KeyN,
                "M" => KeyCode::KeyM,
                "H" => KeyCode::KeyH,
                "Tab" => KeyCode::Tab,
                "W" => KeyCode::KeyW,
                "A" => KeyCode::KeyA,
                "S" => KeyCode::KeyS,
                "D" => KeyCode::KeyD,
                "Space" => KeyCode::Space,
                "Shift" => KeyCode::ShiftLeft,
                d if d.len() == 1 && ("1"..="8").contains(&d) => DIGITS[d.parse::<usize>().ok()? - 1],
                _ => return None,
            };
            let (from, to) = match at.split_once('-') {
                Some((a, b)) => (a.trim().parse().ok()?, Some(b.trim().parse().ok()?)),
                None => (at.trim().parse().ok()?, None),
            };
            Some((code, from, to))
        })
        .collect();
    Some(ScriptedKeys { script, tapped: Vec::new() })
}

/// Presses each scripted key once its time comes: for a frame, or held
/// until its end.
fn press_scripted_keys(time: Res<Time>, ready: Res<WorldReady>, mut script: ResMut<ScriptedKeys>, mut keys: ResMut<ButtonInput<KeyCode>>) {
    // Seconds since the world is in place.
    let now = time.elapsed_secs() - ready.at;
    let script = &mut *script;
    for code in script.tapped.drain(..) {
        keys.release(code);
    }
    let tapped = &mut script.tapped;
    script.script.retain(|&(code, from, to)| {
        if from > now {
            return true;
        }
        match to {
            None => {
                keys.press(code);
                tapped.push(code);
                info!("scripted key {code:?}");
                false
            }
            Some(to) if now < to => {
                if !keys.pressed(code) {
                    keys.press(code);
                    info!("scripted key {code:?} held");
                }
                true
            }
            Some(_) => {
                keys.release(code);
                false
            }
        }
    });
}

/// Spheres to dig before starting, from `BEVY_VERSE_DIG`: `x,y,z,r` each,
/// separated by `;`.
fn dig_override() -> Vec<(Vec3, f32)> {
    let Ok(spec) = std::env::var("BEVY_VERSE_DIG") else { return Vec::new() };
    spec.split(';')
        .filter_map(|part| {
            let v: Vec<f32> = part.split(',').filter_map(|s| s.trim().parse().ok()).collect();
            (v.len() == 4).then(|| (Vec3::new(v[0], v[1], v[2]), v[3]))
        })
        .collect()
}

/// Water to pour into the far sim at start, from `BEVY_VERSE_FAR_POUR`:
/// `x,z,cells` each (world columns, fine cells), separated by `;`.
fn far_pour_override() -> Vec<(IVec2, f32)> {
    let Ok(spec) = std::env::var("BEVY_VERSE_FAR_POUR") else { return Vec::new() };
    spec.split(';')
        .filter_map(|part| {
            let v: Vec<f32> = part.split(',').filter_map(|s| s.trim().parse().ok()).collect();
            (v.len() == 3).then(|| (Vec2::new(v[0], v[1]).floor().as_ivec2(), v[2]))
        })
        .collect()
}

/// Level-0 nodes an edit touched.
#[derive(Resource, Default)]
struct DirtyChunks(HashSet<NodeKey>);

/// Water columns changed since the water field last moved.
#[derive(Resource, Default)]
struct WaterChanges {
    columns: Vec<u32>,
    since_update: f32,
}

/// The brick-box entity of each water region that has surface, and their
/// material.
#[derive(Resource)]
struct WaterRegions {
    entities: HashMap<UVec3, Entity>,
    material: Handle<WaterMaterial>,
    /// The under-water overlay's instance (same field, same blend).
    overlay: Handle<WaterMaterial>,
    /// The boxes' instance for the [`WaterCamera`], and the main view's
    /// composite of what it found (`water.wgsl` HIT and COMPOSITE).
    hit: Handle<WaterMaterial>,
    composite: Handle<WaterMaterial>,
    /// The water camera's target: hit distances at 1 / [`WATER_SCALE`]
    /// of the window's resolution.
    hit_image: Handle<Image>,
    /// Whether the water is traced at reduced resolution (H): the boxes go
    /// to the water camera, the main view draws the composite.
    half: bool,
    /// When the current blend from the previous field started
    /// (`Time::elapsed_secs_wrapped`).
    blend_start: f32,
    /// The field's cell 0 in the world: the window's origin.
    origin: Vec3,
}

impl WaterRegions {
    /// Every instance of the water material: they share the field, its
    /// blend and the fog.
    fn materials(&self) -> [Handle<WaterMaterial>; 4] {
        [self.material.clone(), self.overlay.clone(), self.hit.clone(), self.composite.clone()]
    }

    /// A brick box's material and layer: the water camera's when the water
    /// is traced at reduced resolution, else the main view's.
    fn box_render(&self) -> (MeshMaterial3d<WaterMaterial>, RenderLayers) {
        if self.half {
            (MeshMaterial3d(self.hit.clone()), RenderLayers::layer(WATER_LAYER))
        } else {
            (MeshMaterial3d(self.material.clone()), RenderLayers::layer(0))
        }
    }
}

/// Render layer of the [`WaterCamera`]: the brick boxes, when the water is
/// traced at reduced resolution.
const WATER_LAYER: usize = 2;
/// The water camera traces at 1 / this of the window's resolution, per axis.
const WATER_SCALE: u32 = 2;

/// The main view's composite of the water camera's hits.
#[derive(Component)]
struct WaterComposite;

/// The water camera's target: per pixel, the hit distance (`water.wgsl`
/// `hit_out`), in f16.
fn hit_image(size: UVec2) -> Image {
    use bevy::render::{
        render_asset::RenderAssetUsages,
        render_resource::{Extent3d, TextureDimension, TextureFormat, TextureUsages},
    };
    let size = Extent3d { width: size.x.max(1), height: size.y.max(1), depth_or_array_layers: 1 };
    let mut image = Image::new_fill(size, TextureDimension::D2, &[0u8; 8], TextureFormat::Rgba16Float, RenderAssetUsages::default());
    image.texture_descriptor.usage = TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST | TextureUsages::RENDER_ATTACHMENT;
    image
}

/// Keeps the water camera's target at 1 / [`WATER_SCALE`] of the window.
fn size_water_target(
    windows: Query<&Window, With<bevy::window::PrimaryWindow>>,
    water: Res<WaterRegions>,
    mut images: ResMut<Assets<Image>>,
    mut materials: ResMut<Assets<WaterMaterial>>,
) {
    let Ok(window) = windows.single() else { return };
    let want = UVec2::new(window.physical_width().div_ceil(WATER_SCALE), window.physical_height().div_ceil(WATER_SCALE)).max(UVec2::ONE);
    if images.get(&water.hit_image).is_some_and(|i| i.size() != want) {
        if let Some(image) = images.get_mut(&water.hit_image) {
            *image = hit_image(want);
        }
        // A material's bind group is rebuilt only when the material
        // changes: without this the composite keeps reading the old texture.
        materials.get_mut(&water.composite);
    }
}

/// H: the water traced at full or reduced resolution.
fn toggle_half_water(
    keys: Res<ButtonInput<KeyCode>>,
    mut commands: Commands,
    mut water: ResMut<WaterRegions>,
    mut composite: Query<&mut Visibility, With<WaterComposite>>,
    mut cameras: Query<&mut Camera, With<WaterCamera>>,
) {
    if !keys.just_pressed(KeyCode::KeyH) {
        return;
    }
    water.half = !water.half;
    for &e in water.entities.values() {
        commands.entity(e).insert(water.box_render());
    }
    for mut v in &mut composite {
        *v = if water.half { Visibility::Inherited } else { Visibility::Hidden };
    }
    for mut camera in &mut cameras {
        camera.is_active = water.half;
    }
}

/// Runtime terrain options.
#[derive(Resource, Debug)]
pub struct TerrainSettings {
    /// Snap slots per cell per axis, 0 for off: [`MeshOptions::snap`].
    pub snap: u32,
}

impl Default for TerrainSettings {
    fn default() -> Self {
        TerrainSettings { snap: dual::SNAP }
    }
}

/// The water tick on the GPU, if the device has one, and whether it runs.
#[derive(Resource)]
struct GpuWater {
    sim: GpuWaterSim,
    enabled: bool,
}

/// The snap settings T cycles through.
const SNAP_CYCLE: [u32; 4] = [4, 8, 2, 0];

/// Brush speed: density units per second at the brush centre. A sample
/// goes from empty to solid in about half a second.
const BRUSH_RATE: f32 = 520.0;

/// How far the water field moves toward the sim per update, in density
/// units: a full swing (255) takes about half a second at 10 updates a
/// second, so the surface glides between sim states instead of popping.
const WATER_EASE: u8 = 56;

/// Water poured per second while F is held, in cells.
const POUR_RATE: f32 = 12.0;

/// The mountain spring: a world cell, on or off. It runs only while the
/// window holds it.
#[derive(Resource, Clone, Copy)]
struct Spring {
    cell: IVec3,
    on: bool,
}

/// Spring flow, units per tick.
const SPRING_RATE: u32 = FULL / 3;

/// What a river's head or its way into the window adds, units per tick
/// at most (a source tops up only to its cell's top).
const RIVER_RATE: u32 = FULL;

impl Spring {
    /// The sim's sources for a window whose cell 0 is world sample `origin`.
    fn sources(self, origin: IVec3, dims: UVec3) -> Vec<Source> {
        let l = self.cell - origin;
        let inside = l.cmpge(IVec3::ZERO).all() && l.cmplt(dims.as_ivec3()).all();
        if self.on && inside { vec![Source { cell: l.as_uvec3(), rate: SPRING_RATE }] } else { Vec::new() }
    }
}

/// The window at world chunk `origin`: the generator, the edits over it, and
/// its water: columns parked here before get theirs back, others flood to
/// sea level. Water above sea level leaves over its edges (into the world
/// that isn't simulated); the sea inside meets the sea outside.
pub fn build_window(gen: &WorldGen, edits: &EditStore, parked: &mut ParkedWater, origin: IVec3) -> (Terrain, WaterSim) {
    let mut terrain = Terrain::new_at(WORLD_CHUNKS, origin);
    gen.generate(&mut terrain);
    edits.apply(&mut terrain);
    let mut sim = WaterSim::for_terrain(&terrain);
    // Sea level in the window's own heights, and a window above the lowest
    // band drains at its floor (open air goes on below).
    let o = terrain.origin();
    let levels = window_levels(gen, &sim, o);
    sim.params.edge_level = ((SEA_LEVEL - o.y as f32).max(0.0) * FULL as f32) as u32;
    sim.set_edge_levels(|x, z| {
        let level = levels.at(o.xz() + IVec2::new(x as i32, z as i32)) - o.y as f32;
        (level.max(0.0) * FULL as f32) as u32
    });
    // Caves can open under any window above the world's bottom.
    sim.params.drain_floor = o.y as f32 > GROUND_FLOOR;
    // Minecraft-like: settled water stays, flowing water only while fed.
    sim.params.source_water = true;
    // The rivers' heads and where they enter: topped up every tick.
    let dims = sim.dims().as_ivec3();
    sim.inflows = gen
        .river_inflows(o, o + dims)
        .into_iter()
        .map(|c| Source { cell: (c - o).as_uvec3(), rate: RIVER_RATE })
        .collect();
    // Their channels: held at their level.
    sim.rivers = river_columns(gen, &sim, o, &levels);
    sim.levels = levels.clone();
    let lost = parked.unpark(&mut sim, o, &levels);
    if lost > 0 {
        warn!("{:.1} cells of parked water found no room", lost as f64 / FULL as f64);
    }
    (terrain, sim)
}

#[derive(Component)]
struct Hud;

/// Menus on the function keys, Minecraft-style: each key opens its page
/// top left and pressing it again closes it. F1 is the debug view; the
/// other free keys (F5, F6 and F9 are saves) open pages not bound yet.
#[derive(Resource, Default)]
struct Menus {
    open: Option<KeyCode>,
}

const MENU_KEYS: [(KeyCode, &str); 9] = [
    (KeyCode::F1, "F1"),
    (KeyCode::F2, "F2"),
    (KeyCode::F3, "F3"),
    (KeyCode::F4, "F4"),
    (KeyCode::F7, "F7"),
    (KeyCode::F8, "F8"),
    (KeyCode::F10, "F10"),
    (KeyCode::F11, "F11"),
    (KeyCode::F12, "F12"),
];

/// The bottom line or the menu page (`Has<MenuPanel>`), for `hud`.
type HudText = (&'static mut Text, &'static mut Visibility, Has<MenuPanel>);
type HudFilter = Or<(With<Hud>, With<MenuPanel>)>;

/// The open menu's page.
#[derive(Component)]
struct MenuPanel;

fn toggle_menus(keys: Res<ButtonInput<KeyCode>>, mut menus: ResMut<Menus>) {
    for (key, _) in MENU_KEYS {
        if keys.just_pressed(key) {
            menus.open = if menus.open == Some(key) { None } else { Some(key) };
        }
    }
}

/// Eight compass names for a horizontal direction (yaw 0 = -Z, 90 = +X).
fn facing(yaw: f32) -> &'static str {
    const NAMES: [&str; 8] = ["-Z", "+X -Z", "+X", "+X +Z", "+Z", "-X +Z", "-X", "-X -Z"];
    NAMES[((yaw.rem_euclid(360.0) + 22.5) / 45.0) as usize % 8]
}

/// The world being built at startup, on the async pool, so the window
/// opens and draws at once (a progress line) instead of a black screen
/// while it generates.
#[derive(Resource)]
struct Loading {
    task: Task<Box<World0>>,
    progress: Arc<StartProgress>,
}

/// How far the startup build is ([`Loading`]).
#[derive(Default)]
struct StartProgress {
    /// The stage it is in: an index into [`STAGES`].
    stage: std::sync::atomic::AtomicUsize,
}

const STAGES: [&str; 3] = ["reading the save", "generating the window and its water", "making the terrain's textures"];

/// The world is in place but its terrain is still being built round the
/// camera ([`TerrainLod::start_all`]): the progress line stays up, and the
/// game waits.
#[derive(Resource)]
struct Starting;

/// The world the startup task built, for [`finish_loading`] to put in
/// place: everything [`setup`] used to build on the main thread.
struct World0 {
    /// The saved time of day, if any.
    time: Option<f32>,
    generator: WorldGen,
    origin: IVec3,
    terrain: Terrain,
    grid: WaterSim,
    cells: WaterCells,
    field: WaterField,
    images: [Image; 2],
    bricks: WaterBricks,
    textures: Image,
    lod: TerrainLod,
    chunk_saves: ChunkSaves,
    spring: Spring,
    edits: EditStore,
    parked: ParkedWater,
    torches: Vec<Vec3>,
    eye: Vec3,
    focus: Vec3,
}

/// Set once the world is in place: when (in seconds of [`Time`]), for the
/// scripted runs' timings.
#[derive(Resource, Clone, Copy)]
pub struct WorldReady {
    pub at: f32,
}

/// Whether the startup world is in place: every system that touches the
/// world waits for it.
pub fn world_ready(ready: Option<Res<WorldReady>>) -> bool {
    ready.is_some()
}

#[derive(Component)]
struct LoadingScreen;

/// Starts the world's build on the async pool, and shows a progress line
/// meanwhile.
fn setup(mut commands: Commands) {
    let progress = Arc::new(StartProgress::default());
    let task = {
        let progress = progress.clone();
        AsyncComputeTaskPool::get().spawn(async move { Box::new(build_world(&progress)) })
    };
    commands.insert_resource(Loading { task, progress });
    commands.spawn((LoadingScreen, Camera2d));
    commands.spawn((
        LoadingScreen,
        Text::new("Generating the world"),
        TextFont { font_size: 22.0, ..default() },
        Node { position_type: PositionType::Absolute, bottom: Val::Px(40.0), left: Val::Px(40.0), ..default() },
    ));
}

/// The startup build, off the main thread: the save, the window and its
/// water, and every terrain node around the camera.
fn build_world(progress: &StartProgress) -> World0 {
    use std::sync::atomic::Ordering::Relaxed;
    let generator = WorldGen::default();
    // The last save, if there is one to load.
    let save = saves_enabled().then(|| save_path(1)).filter(|p| p.exists()).and_then(|path| {
        match SaveGame::read(&path).and_then(|s| s.load(&generator, WORLD_CHUNKS, &Regions::beside(&path)).map(|l| (s, l))) {
            Ok((save, loaded)) => {
                info!("loaded {}: {} chunks, {} edited samples over the generator, {} water columns", path.display(), loaded.chunks.len(), loaded.edits.samples().count(), save.water.len());
                Some((save, loaded))
            }
            Err(e) => {
                // Kept aside, so the next save doesn't overwrite it.
                // Its chunks too: the next save to a slot not loaded this
                // session wipes the slot's regions.
                let aside = path.with_extension("bvs.unloaded");
                let mut kept = std::fs::rename(&path, &aside).map_or_else(|e| format!("could not move it aside: {e}"), |_| format!("moved to {}", aside.display()));
                let regions = Regions::beside(&path).dir;
                if regions.exists() {
                    let to = path.with_extension("regions.unloaded");
                    if let Err(e) = std::fs::rename(&regions, &to) {
                        kept += &format!("; could not move its regions aside: {e}");
                    }
                }
                warn!("not loading the save: {e}; {kept}");
                None
            }
        }
    });
    let (origin, spring_on, camera, time, Loaded { mut edits, mut parked, chunks, felled, torches }) = match save {
        Some((save, loaded)) => (save.origin, save.spring_on, Some(save.camera), save.time, loaded),
        None => (IVec3::ZERO, true, None, None, Loaded { edits: EditStore::default(), parked: ParkedWater::default(), chunks: Default::default(), felled: Default::default(), torches: Vec::new() }),
    };
    // Slot 1 holds these chunks as they are (if it was loaded).
    let mut chunk_saves = ChunkSaves::new(SLOTS as usize);
    if !chunks.is_empty() {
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
        let local = centre - terrain.origin().as_vec3();
        let (lo, hi) = brush(&mut terrain, local, radius, true, Material::Stone, S_MAX as f32);
        edits.record(&terrain, lo, hi);
    }
    let (terrain, mut grid) = build_window(&generator, &edits, &mut parked, origin);
    // The far sim's ground changed where a dig was (as for an edit in play):
    // a lake dug through drains.
    for (centre, radius) in dig_override() {
        let ground = |k: IVec2| world_ground(&generator, &edits, k);
        let (lo, hi) = ((centre - radius - 1.0).floor().as_ivec3(), (centre + radius + 1.0).ceil().as_ivec3());
        parked.far.ground_changed(far::coarse(lo.xz()), far::coarse(hi.xz()), &ground);
    }
    for (at, cells) in far_pour_override() {
        let ground = |k: IVec2| world_ground(&generator, &edits, k);
        parked.far.add(far::coarse(at), (cells * FULL as f32) as u64, &ground);
    }
    let ground = |k: IVec2| world_ground(&generator, &edits, k);
    parked.take_far(terrain.origin(), grid.dims(), &ground);
    parked.release(&mut grid, terrain.origin());

    // A spring on the start valley's highest peak (a pure function of the
    // generator: no need to generate it).
    let spring = Spring { cell: generator.spring_cell(&Terrain::new(WORLD_CHUNKS)).as_ivec3(), on: spring_on };
    grid.sources = spring.sources(terrain.origin(), grid.dims());
    // The first tick wakes every column (8 ms): a copy's tick picks those
    // that move, as for a window move.
    grid.sleep_still();
    info!("water: {} cells, {:.0} cells of water, spring at {}", grid.dims(), grid.total() as f64 / FULL as f64, spring.cell);

    // Water: the field, its texture, and the brick boxes around its surface.
    let cells = WaterCells::from_sim(&grid);
    let field = WaterField::build(&cells);
    let images = [field_image(&field), field_image(&field)];
    let bricks = WaterBricks::build(&field);

    let [nx, _, nz] = terrain.dims();
    let centre = terrain.origin().as_vec3() + Vec3::new(nx as f32 / 2.0, 20.0, nz as f32 / 2.0);
    let (eye, focus) = view_override().or(camera).unwrap_or((centre + Vec3::new(-100.0, 90.0, 150.0), centre));

    // Terrain: built round the camera once this is in place. The material
    // is set then.
    progress.stage.store(2, Relaxed);
    let textures = terrain_textures();
    let mut lod = TerrainLod::new(generator.clone(), LodWindow { chunks: WORLD_CHUNKS, origin }, Handle::default());
    lod.felled = felled;
    World0 { generator, origin, terrain, grid, cells, field, images, bricks, textures, lod, chunk_saves, spring, edits, parked, torches, eye, focus, time }
}

/// Shows the startup build's progress; when it lands, puts the world in
/// place: water boxes, light, sky, sea, terrain, camera, HUD.
#[allow(clippy::too_many_arguments)]
fn finish_loading(
    mut commands: Commands,
    loading: Option<ResMut<Loading>>,
    time: Res<Time>,
    mut screen: Query<(Entity, Option<&mut Text>), With<LoadingScreen>>,
    starting: Option<Res<Starting>>,
    lod: Option<Res<TerrainLod>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut images: ResMut<Assets<Image>>,
    mut terrain_materials: ResMut<Assets<TerrainMaterial>>,
    mut water_materials: ResMut<Assets<WaterMaterial>>,
    mut sky_materials: ResMut<Assets<SkyMaterial>>,
    mut sea_materials: ResMut<Assets<SeaMaterial>>,
    mut tree_materials: ResMut<Assets<crate::voxel_terrain::render::trees::TreeMaterial>>,
    mut card_materials: ResMut<Assets<crate::voxel_terrain::render::impostors::CardMaterial>>,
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
        if done < total {
            show(format!("Generating the world: building the terrain round the camera ({done} of {total} pieces){dots}"));
            return;
        }
        info!("terrain: {done} pieces, in {:.1}s", time.elapsed_secs());
        commands.remove_resource::<Starting>();
        for (e, _) in &screen {
            commands.entity(e).despawn();
        }
        commands.insert_resource(WorldReady { at: time.elapsed_secs() });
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
    let World0 { generator, origin, terrain, grid, cells, field, images: [current, previous], bricks, textures, mut lod, chunk_saves, spring, edits, parked, torches, eye, focus, time } = world;
    // The saved time of day, unless BEVY_VERSE_TIME asks for another.
    if let (Some(t), Err(_)) = (time, std::env::var("BEVY_VERSE_TIME")) {
        let mut cycle = day_cycle();
        cycle.t = t;
        commands.insert_resource(cycle);
    }
    commands.insert_resource(chunk_saves);
    commands.insert_resource(Torches(torches));

    let image = images.add(current);
    let previous = images.add(previous);
    let mut material = water_material(SUN, FOG, image.clone(), previous.clone(), field.dims());
    material.uniform.origin = terrain.origin().as_vec3().extend(0.0);
    let hit_target = images.add(hit_image(UVec2::ONE));
    let mut water = WaterRegions {
        entities: HashMap::new(),
        material: water_materials.add(material.clone()),
        overlay: water_materials.add(material.for_pass(WaterPass::Overlay, None)),
        hit: water_materials.add(material.for_pass(WaterPass::Hit, None)),
        composite: water_materials.add(material.for_pass(WaterPass::Composite, Some(hit_target.clone()))),
        hit_image: hit_target,
        // BEVY_VERSE_FULL_WATER: traced at full resolution, to compare.
        half: std::env::var_os("BEVY_VERSE_FULL_WATER").is_none(),
        blend_start: 0.0,
        origin: terrain.origin().as_vec3(),
    };
    commands.insert_resource(crate::voxel_terrain::render::cave::WaterFogMaterials(water.materials().to_vec()));
    let rd = region_dims(field.dims());
    for z in 0..rd.z {
        for y in 0..rd.y {
            for x in 0..rd.x {
                let r = UVec3::new(x, y, z);
                place_water_region(&mut commands, &mut meshes, &mut water, r, bricks.region_mesh(r), None);
            }
        }
    }
    commands.insert_resource(WaterVolume::new(image.clone(), previous.clone()));
    commands.insert_resource(bricks);

    // Light, camera, HUD.
    commands.spawn((
        DirectionalLight { illuminance: 10_000.0, color: Color::srgb(1.0, 0.96, 0.88), shadows_enabled: true, ..default() },
        crate::voxel_terrain::render::daylight::Sun,
        // Culled terrain still casts shadows: the sun sees its layer.
        RenderLayers::from_layers(&[0, CULLED_LAYER]),
        // Sharp near the camera, out to a few hundred units; farther terrain
        // casts none (`stream.rs`), and fog takes over.
        // Three cascades to 450 cost a third less than four to 700 (the
        // last cascade holds every level-0 node in reach) and look the same:
        // fog has taken over by then.
        CascadeShadowConfigBuilder { num_cascades: 3, first_cascade_far_bound: 30.0, maximum_distance: 450.0, ..default() }.build(),
        Transform::from_translation(SUN).looking_at(Vec3::ZERO, Vec3::Y),
    ));
    // Sky-tinted fill; terrain.wgsl adds the hemisphere's ground bounce.
    commands.insert_resource(AmbientLight { color: Color::srgb(0.75, 0.85, 1.0), brightness: 900.0, ..default() });
    spawn_sky(&mut commands, &mut meshes, &mut sky_materials, SUN, FOG.0, Color::srgb(0.24, 0.47, 0.86));
    let top = origin.y as f32 + (WORLD_CHUNKS.y * STRIDE as u32) as f32;
    let holds_sea = (origin.y as f32) < SEA_LEVEL && SEA_LEVEL < top;
    spawn_sea(&mut commands, &mut meshes, &mut sea_materials, generator.window, origin.as_vec3(), holds_sea, SUN, FOG);

    let climate = images.add(crate::voxel_terrain::render::climate::neutral_image());
    commands.insert_resource(crate::voxel_terrain::render::climate::ClimateMap::new(climate.clone()));
    lod.material = terrain_materials.add(terrain_material(images.add(textures), climate));
    lod.tree_material = tree_materials.add(crate::voxel_terrain::render::trees::tree_material());
    // Far trees as cards (`docs/far-trees.md`); BEVY_VERSE_NO_CARDS keeps
    // one shape per tree, to compare.
    if std::env::var_os("BEVY_VERSE_NO_CARDS").is_none() {
        use crate::voxel_terrain::render::{impostors, trees::tree_fade};
        let started = std::time::Instant::now();
        let atlas = impostors::bake();
        let (albedo, normal) = impostors::atlas_images(&atlas);
        lod.card_material = card_materials.add(impostors::card_material(images.add(albedo), images.add(normal), tree_fade()));
        lod.card_extents = Some(atlas.extents);
        info!("tree cards baked in {:.1?}", started.elapsed());
    }
    lod.start_all(&terrain, &edits, eye, dual::SNAP);
    commands.insert_resource(Starting);
    // The under-water overlay (`underwater_overlay`): the same material type
    // and field, drawn after the brick boxes, carried with the camera.
    let overlay = (
        Name::new("Under-water overlay"),
        Mesh3d(meshes.add(underwater_overlay())),
        MeshMaterial3d(water.overlay.clone()),
        Transform::IDENTITY,
        NoFrustumCulling,
        NotShadowCaster,
    );
    let mut camera = commands.spawn((
        Camera3d::default(),
        Projection::Perspective(PerspectiveProjection { far: FAR, ..default() }),
        Msaa::Off,
        DepthPrepass,
        // PanOrbitCamera derives yaw, pitch and radius from this transform.
        Transform::from_translation(eye).looking_at(focus, Vec3::Y),
        // A scripted view (BEVY_VERSE_VIEW) ignores the mouse, so the shot is
        // the one asked for.
        PanOrbitCamera { focus, enabled: view_override().is_none() || std::env::var("BEVY_VERSE_PLAY").is_ok(), ..default() },
        DistanceFog {
            color: FOG.0,
            falloff: FogFalloff::Linear { start: FOG.1, end: FOG.2 },
            ..default()
        },
        children![overlay],
    ));
    // Bevy's own GPU occlusion culling (experimental), to compare against
    // ours: `docs/culling.md` option A.
    if std::env::var("BEVY_VERSE_GPU_CULL").is_ok() {
        camera.insert(OcclusionCulling);
    }
    let main = camera.id();
    // The water traced at reduced resolution (`WaterCamera`): a camera
    // riding with this one that draws the brick boxes alone, and the
    // composite that shades its hits here.
    commands.spawn((
        Name::new("Water camera"),
        WaterCamera,
        Camera3d::default(),
        Camera {
            order: -1,
            target: bevy::render::camera::RenderTarget::Image(water.hit_image.clone().into()),
            clear_color: ClearColorConfig::Custom(Color::NONE),
            hdr: true,
            is_active: water.half,
            ..default()
        },
        Projection::Perspective(PerspectiveProjection { far: FAR, ..default() }),
        Msaa::Off,
        bevy::core_pipeline::tonemapping::Tonemapping::None,
        bevy::core_pipeline::tonemapping::DebandDither::Disabled,
        RenderLayers::layer(WATER_LAYER),
        Transform::IDENTITY,
        ChildOf(main),
    ));
    commands.spawn((
        Name::new("Water composite"),
        WaterComposite,
        Mesh3d(meshes.add(underwater_overlay())),
        MeshMaterial3d(water.composite.clone()),
        Transform::IDENTITY,
        NoFrustumCulling,
        NotShadowCaster,
        if water.half { Visibility::Inherited } else { Visibility::Hidden },
        ChildOf(main),
    ));
    commands.spawn((
        MenuPanel,
        Text::new(""),
        TextFont { font_size: 15.0, ..default() },
        BackgroundColor(Color::srgba(0.0, 0.0, 0.0, 0.5)),
        Node { position_type: PositionType::Absolute, top: Val::Px(30.0), left: Val::Px(6.0), padding: UiRect::all(Val::Px(6.0)), ..default() },
        Visibility::Hidden,
    ));
    commands.spawn((
        Hud,
        Text::new(""),
        TextFont { font_size: 15.0, ..default() },
        Node { position_type: PositionType::Absolute, bottom: Val::Px(8.0), left: Val::Px(10.0), ..default() },
    ));

    commands.insert_resource(terrain);
    commands.insert_resource(grid);
    commands.insert_resource(cells);
    commands.insert_resource(field);
    commands.insert_resource(water);
    commands.insert_resource(lod);
    commands.insert_resource(spring);
    commands.insert_resource(edits);
    commands.insert_resource(parked);
}

/// The cursor's ray, in world space: origin and direction.
fn cursor_ray(windows: &Query<&Window>, cameras: &Query<(&Camera, &GlobalTransform), MainCamera>) -> Option<(Vec3, Vec3)> {
    let window = windows.single().ok()?;
    // Scripted runs aim at the middle of the screen.
    let centre = || std::env::var_os("BEVY_VERSE_PRESS").map(|_| Vec2::new(window.width(), window.height()) / 2.0);
    let cursor = window.cursor_position().or_else(centre)?;
    let (camera, transform) = cameras.single().ok()?;
    let ray = camera.viewport_to_world(transform, cursor).ok()?;
    Some((ray.origin, *ray.direction))
}

/// How far the cursor reaches, in world units.
const CURSOR_REACH: f32 = 1500.0;

/// Where a world ray first meets the generator's ground outside the box
/// `skip` (the window, whose own terrain answers there), up to `max` along
/// it: by its height field, so caves, overhangs and edits aside. A coarse
/// march, then bisection.
fn ground_hit(gen: &WorldGen, origin: Vec3, dir: Vec3, max: f32, skip: (Vec3, Vec3)) -> Option<f32> {
    let below = |t: f32| {
        let p = origin + dir * t;
        let inside = p.cmpge(skip.0).all() && p.cmplt(skip.1).all();
        !inside && p.y <= gen.shape(p.x, p.z).height
    };
    let step = 2.0;
    let mut t = 0.0;
    while t < max {
        if below(t + step) {
            let (mut a, mut b) = (t, t + step);
            for _ in 0..8 {
                let m = 0.5 * (a + b);
                if below(m) {
                    b = m;
                } else {
                    a = m;
                }
            }
            return Some(b);
        }
        t += step;
    }
    None
}

/// A patch of the world around a cursor hit beyond the window (generator
/// plus edits), kept while the cursor stays in it: the cursor hits and
/// edits it where the window's terrain doesn't reach.
///
/// A patch takes 100–350 ms to generate (more in a dev build), so it is
/// built on the async pool (`building`); until it lands the cursor has only
/// the window. Edits keep the patch in step (`copy_box`), never drop it.
#[derive(Resource, Default)]
struct FarPatch(Option<Terrain>, Option<(IVec3, Task<Terrain>)>);

/// Copies the samples of the world box `min..=max` from `from` into `to`
/// where both hold them: an edit made in one shown in the other.
fn copy_box(from: &Terrain, to: &mut Terrain, min: IVec3, max: IVec3) {
    let (fo, to_o) = (from.origin(), to.origin());
    let fd = IVec3::from_array(from.dims().map(|d| d as i32));
    let td = IVec3::from_array(to.dims().map(|d| d as i32));
    let lo = min.max(fo).max(to_o);
    let hi = max.min(fo + fd - 1).min(to_o + td - 1);
    for z in lo.z..=hi.z {
        for y in lo.y..=hi.y {
            for x in lo.x..=hi.x {
                let (f, t) = (IVec3::new(x, y, z) - fo, IVec3::new(x, y, z) - to_o);
                to.set(t.x as usize, t.y as usize, t.z as usize, from.get(f.x as usize, f.y as usize, f.z as usize));
            }
        }
    }
}

/// Chunks per side of a [`FarPatch`].
const PATCH_CHUNKS: u32 = 2;

/// What the cursor points at, if anything: the window's terrain, or the
/// far patch (built or kept around the hit), with the hit in that
/// terrain's local samples.
enum CursorHit {
    Window(Vec3),
    Far(Vec3),
}

#[allow(clippy::too_many_arguments)]
fn cursor_hit(
    windows: &Query<&Window>,
    cameras: &Query<(&Camera, &GlobalTransform), MainCamera>,
    terrain: &Terrain,
    gen: &WorldGen,
    edits: &EditStore,
    patch: &mut FarPatch,
) -> Option<(CursorHit, Vec3)> {
    let (origin, dir) = cursor_ray(windows, cameras)?;
    // The terrain works in window-local samples.
    let o = terrain.origin().as_vec3();
    let near = terrain.raycast(origin - o, dir, CURSOR_REACH);
    let near_t = near.map_or(CURSOR_REACH, |h| (h + o - origin).length());
    let dims = Vec3::from_array(terrain.dims().map(|d| d as f32));
    let Some(t) = ground_hit(gen, origin, dir, near_t, (o, o + dims)) else {
        return near.map(|h| (CursorHit::Window(h), dir));
    };
    // Beyond the window: a patch around the hit, the hit at least 32
    // samples in from its sides.
    let p = origin + dir * t;
    let chunk = ((p - 32.0) / STRIDE as f32).floor().as_ivec3();
    if patch.0.as_ref().map(|t| t.origin_chunk()) != Some(chunk) {
        // Landed: the edits laid over it here, so those made meanwhile count.
        if let Some((_, task)) = patch.1.as_mut().filter(|(c, _)| *c == chunk) {
            if let Some(mut t) = block_on(poll_once(task)) {
                edits.apply(&mut t);
                patch.0 = Some(t);
                patch.1 = None;
            }
        } else {
            let gen = gen.clone();
            let task = AsyncComputeTaskPool::get().spawn(async move {
                let mut t = Terrain::new_at(UVec3::splat(PATCH_CHUNKS), chunk);
                gen.generate(&mut t);
                t
            });
            patch.1 = Some((chunk, task));
        }
    }
    let patch = patch.0.as_ref().filter(|t| t.origin_chunk() == chunk);
    let Some(patch) = patch else {
        return near.map(|h| (CursorHit::Window(h), dir));
    };
    let po = patch.origin().as_vec3();
    let start = origin + dir * (t - 25.0).max(0.0);
    match patch.raycast(start - po, dir, 60.0) {
        Some(h) => Some((CursorHit::Far(h), dir)),
        None => near.map(|h| (CursorHit::Window(h), dir)),
    }
}

/// Applies a sphere brush: `dig` carves, otherwise fills with `material`.
///
/// Each sample moves toward the sphere's density by at most `strength`
/// density units, scaled by a falloff from 1 at the centre to 0 a ramp
/// beyond the radius. Called every frame with `rate × dt`, the surface grows
/// or shrinks smoothly instead of in stamps; [`S_MAX`](crate::voxel_terrain::isosurface::S_MAX) stamps at once.
/// Returns the sample box it touched.
pub fn brush(terrain: &mut Terrain, centre: Vec3, radius: f32, dig: bool, material: Material, strength: f32) -> (IVec3, IVec3) {
    let dims = IVec3::from_array(terrain.dims().map(|d| d as i32));
    let reach = radius + 2.0;
    let min = (centre - Vec3::splat(reach)).floor().as_ivec3().max(IVec3::ZERO);
    let max = (centre + Vec3::splat(reach)).ceil().as_ivec3().min(dims - IVec3::ONE);
    for z in min.z..=max.z {
        for y in min.y..=max.y {
            for x in min.x..=max.x {
                let p = IVec3::new(x, y, z);
                let r = (p.as_vec3() - centre).length();
                let falloff = 1.0 - (r / reach).clamp(0.0, 1.0).powi(2);
                let step = (strength * falloff).round() as i32;
                if step <= 0 {
                    continue;
                }
                let inside = radius - r;
                let old = terrain.get(x as usize, y as usize, z as usize);
                let d = old.density() as i32;
                let new = if dig {
                    let target = density_from_distance(-inside) as i32;
                    if target >= d {
                        continue;
                    }
                    old.with_density((d - step).max(target) as u8)
                } else {
                    let target = density_from_distance(inside) as i32;
                    if target <= d {
                        continue;
                    }
                    let n = (d + step).min(target) as u8;
                    // Building over air lays the chosen material; growing
                    // into existing ground keeps its own.
                    if old.is_solid() { old.with_density(n) } else { Sample::new(n, material) }
                };
                terrain.set(x as usize, y as usize, z as usize, new);
            }
        }
    }
    (min, max)
}

/// How far past the brush radius building stops short of the camera and
/// the character's capsule axis.
const BUILD_CLEARANCE: f32 = 1.5;

/// What R builds with: keys 1–8 pick one of [`Material::SOLID`].
#[derive(Resource, Clone, Copy)]
pub struct BuildMaterial(pub Material);

impl Default for BuildMaterial {
    fn default() -> Self {
        BuildMaterial(Material::Stone)
    }
}

const DIGITS: [KeyCode; CHANNELS] = [
    KeyCode::Digit1,
    KeyCode::Digit2,
    KeyCode::Digit3,
    KeyCode::Digit4,
    KeyCode::Digit5,
    KeyCode::Digit6,
    KeyCode::Digit7,
    KeyCode::Digit8,
];

/// The brush preview: a faint dome where E or R would act, in the window.
#[derive(Component)]
struct Brush;

fn spawn_brush(mut commands: Commands, mut meshes: ResMut<Assets<Mesh>>, mut materials: ResMut<Assets<StandardMaterial>>) {
    commands.spawn((
        Brush,
        Mesh3d(meshes.add(Sphere::new(1.0).mesh().ico(3).unwrap())),
        MeshMaterial3d(materials.add(StandardMaterial {
            base_color: Color::srgba(1.0, 1.0, 1.0, 0.12),
            unlit: true,
            alpha_mode: AlphaMode::Blend,
            ..default()
        })),
        Transform::default(),
        Visibility::Hidden,
        bevy::pbr::NotShadowCaster,
        bevy::pbr::NotShadowReceiver,
    ));
}

/// Puts the brush dome on the window's ground under the cursor, sized to
/// the brush held (dig 3, build 2.2) and tinted by the action held; hidden
/// off the window, in the free camera's flight over nothing, and in
/// screenshot runs. Window only: a far hit would build a far patch on the
/// main thread just for hovering.
fn show_brush(
    keys: Res<ButtonInput<KeyCode>>,
    windows: Query<&Window>,
    cameras: Query<(&Camera, &GlobalTransform), MainCamera>,
    terrain: Res<Terrain>,
    mut brush: Query<(&mut Transform, &mut Visibility, &MeshMaterial3d<StandardMaterial>), With<Brush>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let Ok((mut at, mut shown, material)) = brush.single_mut() else { return };
    let hit = (std::env::var_os("BEVY_VERSE_SCREENSHOT").is_none())
        .then(|| cursor_ray(&windows, &cameras))
        .flatten()
        .and_then(|(origin, dir)| {
            let o = terrain.origin().as_vec3();
            terrain.raycast(origin - o, dir, 400.0).map(|h| h + o)
        });
    let Some(hit) = hit else {
        shown.set_if_neq(Visibility::Hidden);
        return;
    };
    shown.set_if_neq(Visibility::Visible);
    let radius = if keys.pressed(KeyCode::KeyE) { 3.0 } else { 2.2 };
    *at = Transform::from_translation(hit).with_scale(Vec3::splat(radius));
    let colour = if keys.pressed(KeyCode::KeyE) {
        Color::srgba(1.0, 0.45, 0.35, 0.18)
    } else if keys.pressed(KeyCode::KeyF) {
        Color::srgba(0.35, 0.6, 1.0, 0.18)
    } else {
        Color::srgba(1.0, 1.0, 1.0, 0.12)
    };
    if materials.get(&material.0).is_some_and(|m| m.base_color != colour) {
        if let Some(m) = materials.get_mut(&material.0) {
            m.base_color = colour;
        }
    }
}

fn pick_material(keys: Res<ButtonInput<KeyCode>>, mut build: ResMut<BuildMaterial>) {
    if let Some(i) = DIGITS.iter().position(|&k| keys.just_pressed(k)) {
        build.0 = Material::SOLID[i];
    }
}

#[allow(clippy::too_many_arguments)]
/// Q: a torch where the cursor points, or the one there taken back.
fn place_torch(
    keys: Res<ButtonInput<KeyCode>>,
    windows: Query<&Window>,
    cameras: Query<(&Camera, &GlobalTransform), MainCamera>,
    terrain: Res<Terrain>,
    lod: Res<TerrainLod>,
    edits: Res<EditStore>,
    mut patch: ResMut<FarPatch>,
    mut torches: ResMut<Torches>,
    field: Res<WaterField>,
    sfx: Res<Sfx>,
) {
    if !keys.just_pressed(KeyCode::KeyQ) {
        return;
    }
    let Some((hit, dir)) = cursor_hit(&windows, &cameras, &terrain, &lod.gen, &edits, &mut patch) else { return };
    let at = match hit {
        CursorHit::Window(h) => h + terrain.origin().as_vec3(),
        CursorHit::Far(h) => match patch.0.as_ref() {
            Some(p) => h + p.origin().as_vec3(),
            None => return,
        },
    };
    if !torches.take_near(at, TAKE_REACH) {
        // Not under water (the cursor ray goes through it to the bed), as
        // in Minecraft. Only inside the field: outside it reads its edge.
        let local = at - terrain.origin().as_vec3() + Vec3::Y * 0.3;
        if local.cmpge(Vec3::ZERO).all() && local.cmplt(field.dims().as_vec3()).all() && field.value_at(local) > 0.0 {
            return;
        }
        // Its foot a little out of the ground, toward the camera.
        torches.0.push(at - dir * 0.25);
    }
    sfx.play(Shot::Torch);
}

/// E dig, R build, F pour, where the cursor points: in the window, or
/// beyond it (a [`FarPatch`]: edits are recorded and remeshed as edits
/// beside the window are; water poured there waits as loose water for the
/// window to come).
type EditExtras<'w, 's> = (
    ResMut<'w, FarJob>,
    ResMut<'w, Torches>,
    Res<'w, BuildMaterial>,
    Query<'w, 's, &'static crate::voxel_terrain::player::Player>,
    ResMut<'w, Sfx>,
);

#[allow(clippy::too_many_arguments)]
fn edit(
    keys: Res<ButtonInput<KeyCode>>,
    time: Res<Time>,
    windows: Query<&Window>,
    cameras: Query<(&Camera, &GlobalTransform), MainCamera>,
    mut terrain: ResMut<Terrain>,
    mut edits: ResMut<EditStore>,
    mut grid: ResMut<WaterSim>,
    mut dirty: ResMut<DirtyChunks>,
    mut changes: ResMut<WaterChanges>,
    mut moving: ResMut<WindowMove>,
    mut lod: ResMut<TerrainLod>,
    mut patch: ResMut<FarPatch>,
    mut parked: ResMut<ParkedWater>,
    mut grounds: ResMut<FarGrounds>,
    (mut far_job, mut torches, build, players, mut sfx): EditExtras,
) {
    let Some(action) = [KeyCode::KeyE, KeyCode::KeyR, KeyCode::KeyF].into_iter().find(|&k| keys.pressed(k)) else {
        return;
    };
    if moving.0.as_ref().is_some_and(|job| job.load) {
        return;
    }
    let found = cursor_hit(&windows, &cameras, &terrain, &lod.gen, &edits, &mut patch);
    let dig = action == KeyCode::KeyE;
    // E on a tree fells it, if it is nearer than the ground.
    if dig {
        if let Some((origin, ray)) = cursor_ray(&windows, &cameras) {
            let ground = found.as_ref().map_or(CURSOR_REACH, |(hit, _)| match hit {
                CursorHit::Window(h) => (*h + terrain.origin().as_vec3()).distance(origin),
                CursorHit::Far(h) => patch.0.as_ref().map_or(CURSOR_REACH, |p| (*h + p.origin().as_vec3()).distance(origin)),
            });
            if let Some((key, tree, _)) = lod.tree_hit(origin, ray, ground) {
                if lod.fell(&tree) {
                    dirty.0.insert(key);
                    sfx.play(Shot::Fell);
                }
                return;
            }
        }
    }
    let Some((hit, dir)) = found else { return };
    let dt = time.delta_secs().min(0.05);
    let (radius, strength) = (if dig { 3.0 } else { 2.2 }, BRUSH_RATE * dt);
    // Never build into the camera or the character: held, R grows a column
    // toward the eye until the camera sits inside it.
    if action == KeyCode::KeyR {
        let world = match hit {
            CursorHit::Window(h) => h + terrain.origin().as_vec3(),
            CursorHit::Far(h) => patch.0.as_ref().map_or(Vec3::splat(f32::MAX), |p| h + p.origin().as_vec3()),
        };
        let clear = radius + BUILD_CLEARANCE;
        let eye = cameras.single().map(|(_, t)| t.translation());
        let near_eye = eye.is_ok_and(|e| e.distance(world) < clear);
        let near_player = players.iter().any(|p| {
            let up = (world.y - p.feet.y).clamp(0.0, 1.8);
            (p.feet + Vec3::Y * up).distance(world) < clear
        });
        if near_eye || near_player {
            return;
        }
    }

    sfx.held(
        match action {
            KeyCode::KeyE => Shot::Dig,
            KeyCode::KeyR => Shot::Build,
            _ => Shot::Pour,
        },
        time.elapsed_secs(),
    );
    // The touched box, in world samples.
    let (min, max) = match hit {
        CursorHit::Window(hit) => {
            if action == KeyCode::KeyF {
                // A steady stream into the cell in front of the hit and its
                // neighbours.
                let at = (hit - dir * 1.5).floor().as_uvec3().min(grid.dims() - UVec3::ONE);
                let spots = [IVec3::ZERO, IVec3::X, IVec3::NEG_X, IVec3::Z, IVec3::NEG_Z];
                let each = (POUR_RATE * dt * FULL as f32 / spots.len() as f32).round() as u32;
                for d in spots {
                    let c = (at.as_ivec3() + d).max(IVec3::ZERO).as_uvec3().min(grid.dims() - UVec3::ONE);
                    grid.add(c, each.max(1));
                    let i = grid.column_index(c.x, c.z) as u32;
                    changes.columns.push(i);
                }
                return;
            }
            let (min, max) = brush(&mut terrain, hit, radius, dig, build.0, strength);
            edits.record(&terrain, min, max);
            let o = terrain.origin();
            // The far patch's copy of these samples follows.
            if let Some(far) = patch.0.as_mut() {
                copy_box(&terrain, far, min + o, max + o);
            }
            (min + o, max + o)
        }
        CursorHit::Far(hit) => {
            let Some(far) = patch.0.as_mut() else { return };
            let po = far.origin();
            if action == KeyCode::KeyF {
                // Out there the far sim takes it.
                let cell = (hit - dir * 1.5).floor().as_ivec3() + po;
                let units = (POUR_RATE * dt * FULL as f32).round().max(1.0) as u64;
                let parked = &mut *parked;
                with_ground(&mut grounds, &lod.gen, &edits, |g| parked.far.add(far::coarse(cell.xz()), units, &g));
                return;
            }
            let (min, max) = brush(far, hit, radius, dig, build.0, strength);
            edits.record(far, min, max);
            let (min, max) = (min + po, max + po);
            // Any of it inside the window: the window takes it too.
            copy_box(far, &mut terrain, min, max);
            (min, max)
        }
    };
    dirty.0.extend(NodeKey::level_zero_reading(min, max));
    lod.edited(min, max);
    // Torches go with the ground dug from under them (respawned only if one did).
    if dig && torches.bypass_change_detection().take_in(min.as_vec3() - 0.5, max.as_vec3() + 0.5) {
        torches.set_changed();
    }
    // The far sim's ground there changed too.
    grounds.invalidate(min, max);
    if far_job.running() {
        far_job.edited.push((min, max));
    } else {
        let parked = &mut *parked;
        let (a, b) = (far::coarse(min.xz()), far::coarse(max.xz()));
        with_ground(&mut grounds, &lod.gen, &edits, |g| parked.far.ground_changed(a, b, &g));
    }
    if let Some(job) = &mut moving.0 {
        job.edited.push((min, max));
    }

    // The window's cells around the touched samples.
    let o = terrain.origin();
    let lo = (min - o - IVec3::ONE).max(IVec3::ZERO);
    let hi = (max - o).min(grid.dims().as_ivec3() - IVec3::ONE);
    if lo.cmple(hi).all() {
        grid.update_terrain(&terrain, lo.as_uvec3(), hi.as_uvec3());
        for z in lo.z..=hi.z {
            for x in lo.x..=hi.x {
                let i = grid.column_index(x as u32, z as u32) as u32;
                changes.columns.push(i);
            }
        }
    }
}

/// T: next snap setting; remeshes every chunk.
fn cycle_snap(
    keys: Res<ButtonInput<KeyCode>>,
    mut settings: ResMut<TerrainSettings>,
    mut lod: ResMut<TerrainLod>,
    mut dirty: ResMut<DirtyChunks>,
) {
    if keys.just_pressed(KeyCode::KeyT) {
        let at = SNAP_CYCLE.iter().position(|&s| s == settings.snap).unwrap_or(0);
        settings.snap = SNAP_CYCLE[(at + 1) % SNAP_CYCLE.len()];
        // The window now; everything else rebuilds in the background.
        let origin = lod.window.origin;
        for z in 0..WORLD_CHUNKS.z {
            for y in 0..WORLD_CHUNKS.y {
                for x in 0..WORLD_CHUNKS.x {
                    dirty.0.insert(NodeKey { level: 0, index: origin + UVec3::new(x, y, z).as_ivec3() });
                }
            }
        }
        lod.rebuild_generated();
    }
}

/// Builds the GPU water tick on the render device.
fn init_gpu_water(mut commands: Commands, device: Option<Res<RenderDevice>>, queue: Option<Res<RenderQueue>>) {
    let (Some(device), Some(queue)) = (device, queue) else { return };
    let sim = GpuWaterSim::new(device.wgpu_device().clone(), (**queue.0).clone());
    commands.insert_resource(GpuWater { sim, enabled: false });
}

/// V: water tick on the GPU or the CPU.
fn toggle_water_gpu(keys: Res<ButtonInput<KeyCode>>, gpu: Option<ResMut<GpuWater>>, grid: Res<WaterSim>) {
    if let Some(mut gpu) = gpu {
        if keys.just_pressed(KeyCode::KeyV) {
            // The GPU tick has no source rules (`docs/source-water.md`).
            if grid.params.source_water && !gpu.enabled {
                info!("V: the GPU water tick doesn't do source water (on in this world) yet, so the water stays on the CPU");
                return;
            }
            gpu.enabled = !gpu.enabled;
        }
    }
}

/// C: culling hidden terrain on or off (`docs/culling.md`), to compare.
fn toggle_culling(keys: Res<ButtonInput<KeyCode>>, mut lod: ResMut<TerrainLod>) {
    if keys.just_pressed(KeyCode::KeyC) {
        let on = !lod.culling;
        lod.set_culling(on);
        let c = lod.cull_stats;
        info!("culling {}: last pass hid {} nodes ({} k of {} k triangles) in {} µs", if lod.culling { "on" } else { "off" }, c.hidden, c.hidden_triangles / 1000, c.triangles / 1000, c.micros);
    }
}

/// Save slots: F6 picks one, F5 saves to it, F9 loads it.
const SLOTS: u8 = 4;

/// The save slot F5 and F9 use, 1 to [`SLOTS`].
#[derive(Resource)]
struct SaveSlot(u8);

impl Default for SaveSlot {
    fn default() -> Self {
        SaveSlot(1)
    }
}

/// Where slot `slot` is saved: `BEVY_VERSE_SAVE` (default
/// `saves/world.bvs`) for slot 1, the same name with `-2`, `-3`, ... for
/// the others. Start-up loads slot 1.
fn save_path(slot: u8) -> std::path::PathBuf {
    let base: std::path::PathBuf = std::env::var("BEVY_VERSE_SAVE").map_or_else(|_| "saves/world.bvs".into(), Into::into);
    if slot <= 1 {
        return base;
    }
    let stem = base.file_stem().map_or("world".into(), |s| s.to_string_lossy().into_owned());
    let ext = base.extension().map_or("bvs".into(), |s| s.to_string_lossy().into_owned());
    base.with_file_name(format!("{stem}-{slot}.{ext}"))
}

/// `BEVY_VERSE_FRESH` neither loads nor autosaves, and neither do scripted
/// runs (screenshots) unless `BEVY_VERSE_SAVE` names a file: they see the
/// generated world.
fn saves_enabled() -> bool {
    !scripted_without_save() && std::env::var("BEVY_VERSE_FRESH").is_err()
}

/// A screenshot run with no `BEVY_VERSE_SAVE`: its slots are the user's
/// real files, so F5/F9 there (scripted presses) must not touch them.
fn scripted_without_save() -> bool {
    std::env::var("BEVY_VERSE_SCREENSHOT").is_ok() && std::env::var("BEVY_VERSE_SAVE").is_err()
}

/// The last save's outcome, shown in the HUD for a few seconds.
#[derive(Resource, Default)]
struct SaveStatus {
    message: String,
    shown_until: f32,
}

/// Everything a save reads.
#[derive(bevy::ecs::system::SystemParam)]
struct SaveSources<'w, 's> {
    lod: Res<'w, TerrainLod>,
    terrain: Res<'w, Terrain>,
    edits: ResMut<'w, EditStore>,
    chunk_saves: ResMut<'w, ChunkSaves>,
    grid: ResMut<'w, WaterSim>,
    parked: ResMut<'w, ParkedWater>,
    grounds: ResMut<'w, FarGrounds>,
    far_job: ResMut<'w, FarJob>,
    changes: ResMut<'w, WaterChanges>,
    spring: Res<'w, Spring>,
    torches: Res<'w, Torches>,
    cycle: Res<'w, crate::voxel_terrain::render::daylight::DayCycle>,
    camera: Query<'w, 's, (&'static Transform, Option<&'static PanOrbitCamera>), MainCamera>,
}

fn save_world(w: &mut SaveSources, slot: u8) -> String {
    let path = save_path(slot);
    // The far tick in flight lands first: the save needs the real far water.
    if finish_far(&mut w.far_job, &mut w.parked, &mut w.grounds, &w.lod.gen, &w.edits) {
        let o = w.terrain.origin();
        let changed = w.parked.release(&mut w.grid, o);
        w.changes.columns.extend(changed);
    }
    let camera = w.camera.single().map_or((Vec3::ZERO, Vec3::ZERO), |(t, orbit)| {
        (t.translation, orbit.map_or(t.translation + *t.forward() * 10.0, |o| o.focus))
    });
    let save = SaveGame::capture(
        &w.lod.gen,
        WORLD_CHUNKS,
        w.lod.window.origin,
        w.terrain.origin(),
        &w.edits,
        &w.grid,
        &w.parked,
        w.spring.on,
        camera,
        &w.lod.felled,
        &w.torches.0,
        w.cycle.t,
    );
    // The chunks: those changed since this slot last had them, or all of
    // them (every one the window has held, every one edited) for a slot
    // this session hasn't saved or loaded.
    let started = std::time::Instant::now();
    let changed = w.edits.take_changed();
    w.chunk_saves.edited(changed);
    let index = slot as usize - 1;
    let (list, wipe) = w.chunk_saves.to_write(index, w.edits.chunks());
    let (window, terrain, gen, edits) = (w.lod.window, &*w.terrain, &w.lod.gen, &*w.edits);
    let blobs: Vec<(IVec3, Vec<u8>)> = ComputeTaskPool::get().scope(|scope| {
        for &c in &list {
            scope.spawn(async move {
                let key = NodeKey { level: 0, index: c };
                let samples = if window.owns(key) { owned_of(terrain, window.local(key)) } else { chunk_samples(gen, edits, c) };
                (c, encode(&samples))
            });
        }
    });
    let bytes: usize = blobs.iter().map(|(_, b)| b.len()).sum();
    if let Err(e) = Regions::beside(&path).write(blobs, wipe) {
        return format!("save failed: {e}");
    }
    let synced = w.chunk_saves.synced[index].get_or_insert_with(Default::default);
    if wipe {
        synced.clear();
    }
    synced.extend(list.iter().copied());
    match save.write(&path) {
        Ok(()) => format!(
            "saved {} ({} chunks written, {} KB, in {:.0?}; {} water columns)",
            path.display(),
            list.len(),
            bytes / 1024,
            started.elapsed(),
            save.water.len()
        ),
        Err(e) => format!("save failed: {e}"),
    }
}

/// Every chunk the window holds is one the save keeps (`regions.rs`).
fn track_visited(lod: Res<TerrainLod>, mut saves: ResMut<ChunkSaves>) {
    let w = lod.window;
    for z in 0..w.chunks.z as i32 {
        for y in 0..w.chunks.y as i32 {
            for x in 0..w.chunks.x as i32 {
                saves.visited.insert(w.origin + IVec3::new(x, y, z));
            }
        }
    }
}

/// F5: save to the slot now. F6: the next slot.
fn save_on_key(
    keys: Res<ButtonInput<KeyCode>>,
    time: Res<Time>,
    mut sources: SaveSources,
    mut slot: ResMut<SaveSlot>,
    mut status: ResMut<SaveStatus>,
) {
    if keys.just_pressed(KeyCode::F5) && scripted_without_save() {
        status.message = "not saving: a scripted run without BEVY_VERSE_SAVE".into();
        status.shown_until = time.elapsed_secs() + 4.0;
    } else if keys.just_pressed(KeyCode::F5) {
        status.message = save_world(&mut sources, slot.0);
    } else if keys.just_pressed(KeyCode::F6) {
        slot.0 = slot.0 % SLOTS + 1;
        let path = save_path(slot.0);
        let state = if path.exists() { "F9 loads it" } else { "empty" };
        status.message = format!("slot {}: {} ({state})", slot.0, path.display());
    } else {
        return;
    }
    info!("{}", status.message);
    status.shown_until = time.elapsed_secs() + 4.0;
}

/// Saves to the slot on the way out, unless scripted.
fn save_on_exit(mut exits: EventReader<AppExit>, mut sources: SaveSources, slot: Res<SaveSlot>) {
    if exits.read().next().is_some() && saves_enabled() {
        info!("{}", save_world(&mut sources, slot.0));
    }
}

/// What F9 resets besides the window.
#[derive(bevy::ecs::system::SystemParam)]
struct LoadTargets<'w, 's> {
    edits: ResMut<'w, EditStore>,
    chunk_saves: ResMut<'w, ChunkSaves>,
    parked: ResMut<'w, ParkedWater>,
    spring: ResMut<'w, Spring>,
    patch: ResMut<'w, FarPatch>,
    grounds: ResMut<'w, FarGrounds>,
    far_job: ResMut<'w, FarJob>,
    pending: ResMut<'w, WindowMove>,
    torches: ResMut<'w, Torches>,
    cycle: ResMut<'w, crate::voxel_terrain::render::daylight::DayCycle>,
    camera: Query<'w, 's, (&'static mut Transform, Option<&'static mut PanOrbitCamera>), MainCamera>,
}

/// F9: loads the slot. The edits and the water outside the window are
/// replaced at once; the window is rebuilt at the save's origin in the
/// background, as a move is, and swapped in without parking the old
/// window's water (it belongs to the world being left). Every terrain node
/// then rebuilds in the background over the loaded edits.
fn load_on_key(
    keys: Res<ButtonInput<KeyCode>>,
    time: Res<Time>,
    slot: Res<SaveSlot>,
    mut lod: ResMut<TerrainLod>,
    mut status: ResMut<SaveStatus>,
    mut to: LoadTargets,
) {
    if !keys.just_pressed(KeyCode::F9) || scripted_without_save() {
        return;
    }
    status.shown_until = time.elapsed_secs() + 4.0;
    let path = save_path(slot.0);
    let loaded = SaveGame::read(&path).and_then(|s| s.load(&lod.gen, WORLD_CHUNKS, &Regions::beside(&path)).map(|l| (s, l)));
    let (save, Loaded { edits, parked, chunks, felled, torches }) = match loaded {
        Ok(l) => l,
        Err(e) => {
            status.message = format!("not loaded: {e}");
            warn!("{}", status.message);
            return;
        }
    };
    *to.edits = edits;
    *to.parked = parked;
    // Every node rebuilds once the window is in (`rebuild_all`).
    lod.felled = felled;
    *to.torches = Torches(torches);
    // The world in memory is this slot's now: the others no longer hold it.
    let n = chunks.len();
    for s in to.chunk_saves.synced.iter_mut() {
        *s = None;
    }
    to.chunk_saves.synced[slot.0 as usize - 1] = Some(chunks.clone());
    to.chunk_saves.visited = chunks;
    // A far tick in flight belongs to the world being left.
    to.far_job.task = None;
    to.far_job.edited.clear();
    to.spring.on = save.spring_on;
    if let Some(t) = save.time {
        to.cycle.t = t;
    }
    to.patch.0 = None;
    to.patch.1 = None;
    // The edits changed: the far ground goes with them.
    to.grounds.0.clear();
    let window = LodWindow { chunks: WORLD_CHUNKS, origin: save.origin };
    let d = (WORLD_CHUNKS * STRIDE as u32).xz() + 3;
    let part = to.parked.extract(save.origin * STRIDE as i32, d);
    let (gen, edits) = (lod.gen.clone(), to.edits.clone());
    let task = AsyncComputeTaskPool::get().spawn(async move { build_moved(&gen, &edits, part, window.origin) });
    to.pending.0 = Some(PendingMove { window, task, edited: Vec::new(), load: true });
    if let Ok((mut transform, orbit)) = to.camera.single_mut() {
        let (eye, focus) = save.camera;
        *transform = Transform::from_translation(eye).looking_at(focus, Vec3::Y);
        if let Some(mut orbit) = orbit {
            // Re-derived from the transform, as at start-up.
            orbit.focus = focus;
            orbit.target_focus = focus;
            (orbit.yaw, orbit.pitch, orbit.radius) = (None, None, None);
            orbit.initialized = false;
        }
    }
    status.message = format!("loaded {} ({n} chunks, {} water columns)", path.display(), save.water.len());
    info!("{}", status.message);
}

/// The sea sheet's entity: moved, and its hole opened or closed, with the
/// window.
type SeaSheet<'w, 's> = Query<'w, 's, (&'static mut Transform, &'static mut Mesh3d), (With<Sea>, Without<Camera3d>)>;

/// The far water's sheets: one per highland lake and per river within
/// [`LAKE_VIEW`] of the camera, found and meshed on the async pool when the
/// camera enters another lake cell; the window box their material leaves
/// out (its water is simulated); and the sheet over parked water.
#[derive(Resource, Default)]
struct LakeSheets {
    cell: Option<IVec2>,
    /// Lakes by grid cell, rivers by head (world sample, offset so the two
    /// never share a key).
    shown: HashMap<SheetKey, Entity>,
    task: Option<Task<FarSheets>>,
    hole: Option<(IVec3, IVec3)>,
    /// The sheet over parked water, and what it was built from (column
    /// count and units), checked every second.
    parked: Option<Entity>,
    parked_from: (usize, u64),
    parked_check: f32,
    /// The sheet over the far sim's moving water, and what it was built
    /// from (columns and water held).
    far: Option<Entity>,
    far_from: (usize, i64),
    /// Lake columns drained below their level (coarse columns): from parked
    /// water (rebuilt when it changes) and from the far sim.
    parked_drained: HashSet<IVec2>,
    drained: Arc<HashSet<IVec2>>,
    /// Per lake cell, its drained columns as its sheet was last built with,
    /// and the lakes whose sheet must be rebuilt for a change.
    lake_holes: HashMap<IVec2, Vec<IVec2>>,
    stale: HashSet<SheetKey>,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum SheetKey {
    Lake(IVec2),
    River(IVec2),
}

/// Far sheets found: each wanted, with a mesh and translation if new.
type FarSheets = Vec<(SheetKey, Option<(Mesh, Vec3)>)>;

/// How far lakes get a sheet: past the fog's end.
const LAKE_VIEW: f32 = 3600.0;

/// The far water sheets around `eye`: every one wanted, with a mesh and
/// its translation for those not in `have`.
fn far_sheets(gen: &WorldGen, eye: Vec2, have: &HashSet<SheetKey>, drained: &HashSet<IVec2>) -> FarSheets {
    let dry = |p: Vec2| drained.contains(&far::coarse(p.floor().as_ivec2()));
    let mut out = Vec::new();
    let cell = (eye / LAKE_CELL).floor().as_ivec2();
    let n = (LAKE_VIEW / LAKE_CELL).ceil() as i32;
    for dz in -n..=n {
        for dx in -n..=n {
            let c = cell + IVec2::new(dx, dz);
            let Some(lake) = gen.lake_at(c) else { continue };
            let key = SheetKey::Lake(c);
            let mesh = (!have.contains(&key)).then(|| (lake_mesh(&lake, gen.seed, dry), Vec3::new(lake.centre.x, lake.level, lake.centre.y)));
            out.push((key, mesh));
        }
    }
    for river in gen.rivers_over(eye - LAKE_VIEW, eye + LAKE_VIEW, 0.0) {
        let key = SheetKey::River(river.head.floor().as_ivec2());
        let mesh = (!have.contains(&key)).then(|| (river_mesh(&river, |p| gen.river_carve(p, None).and_then(|c| c.water).map(|(_, level)| level), |p| gen.shape(p.x, p.y).height), Vec3::ZERO));
        out.push((key, mesh));
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn show_lake_sheets(
    mut commands: Commands,
    cameras: Query<&Transform, MainCamera>,
    lod: Res<TerrainLod>,
    mut sheets: ResMut<LakeSheets>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut sea_materials: ResMut<Assets<SeaMaterial>>,
    handles: Option<Res<SeaMaterials>>,
    parked: Res<ParkedWater>,
    far_job: Res<FarJob>,
    time: Res<Time>,
) {
    let Some(handles) = handles else { return };
    // Water parked outside the window: drawn as it rests.
    sheets.parked_check -= time.delta_secs();
    // (Not while a far tick runs: the far water then is a stand-in. Ticks
    // take a frame or two, so the check waits for the next frame without.)
    if sheets.parked_check <= 0.0 && !far_job.running() {
        sheets.parked_check = 1.0;
        // The far sim's moving water.
        let from = (parked.far.len(), parked.far.held());
        if from != sheets.far_from {
            sheets.far_from = from;
            if let Some(e) = sheets.far.take() {
                commands.entity(e).despawn();
            }
            let surfaces = parked.far.surfaces(FAR_RATE);
            if !surfaces.is_empty() {
                let e = commands
                    .spawn((
                        Name::new("Far water"),
                        Mesh3d(meshes.add(far_mesh(&surfaces))),
                        MeshMaterial3d(handles.lakes.clone()),
                        Transform::IDENTITY,
                        NotShadowCaster,
                        NotShadowReceiver,
                    ))
                    .id();
                sheets.far = Some(e);
            }
        }
        let from = (parked.column_count(), parked.total());
        let parked_changed = from != sheets.parked_from;
        if parked_changed {
            sheets.parked_drained = parked.drained_lakes(&lod.gen).into_iter().collect();
        }
        // Lakes drained through a dug rim: their sheets leave those columns
        // out. A change makes the lakes it touches stale, rebuilt by the
        // next search.
        let mut drained = sheets.parked_drained.clone();
        drained.extend(parked.far.drained());
        if drained != *sheets.drained {
            let mut holes: HashMap<IVec2, Vec<IVec2>> = HashMap::new();
            for &k in &drained {
                if let Some((lake, _)) = lod.gen.lake_near(far::centre(k).as_vec2()) {
                    holes.entry((lake.centre / LAKE_CELL).floor().as_ivec2()).or_default().push(k);
                }
            }
            for v in holes.values_mut() {
                v.sort_unstable_by_key(|k| (k.y, k.x));
            }
            let changed: Vec<IVec2> = holes
                .iter()
                .filter(|(c, v)| sheets.lake_holes.get(*c) != Some(*v))
                .map(|(c, _)| *c)
                .chain(sheets.lake_holes.keys().filter(|c| !holes.contains_key(*c)).copied())
                .collect();
            sheets.stale.extend(changed.into_iter().map(SheetKey::Lake));
            sheets.lake_holes = holes;
            sheets.drained = Arc::new(drained);
            if !sheets.stale.is_empty() {
                sheets.cell = None;
            }
        }
        if parked_changed {
            sheets.parked_from = from;
            if let Some(e) = sheets.parked.take() {
                commands.entity(e).despawn();
            }
            let surfaces = parked.surfaces();
            if !surfaces.is_empty() {
                let e = commands
                    .spawn((
                        Name::new("Parked water"),
                        Mesh3d(meshes.add(surfaces_mesh(&surfaces))),
                        MeshMaterial3d(handles.lakes.clone()),
                        Transform::IDENTITY,
                        NotShadowCaster,
                        NotShadowReceiver,
                    ))
                    .id();
                sheets.parked = Some(e);
            }
        }
    }
    // The hole: the window's box, edge samples included.
    let w = lod.window;
    let apron = IVec3::splat(dual::APRON as i32);
    let hole = (w.min() - apron, w.max() + apron);
    if sheets.hole != Some(hole) {
        sheets.hole = Some(hole);
        if let Some(m) = sea_materials.get_mut(&handles.lakes) {
            m.uniform.hole_min = hole.0.as_vec3().extend(0.0);
            m.uniform.hole_max = hole.1.as_vec3().extend(0.0);
        }
    }
    // Lakes and rivers: a finished search swaps its sheets in.
    if let Some(task) = sheets.task.as_mut() {
        let Some(found) = block_on(poll_once(task)) else { return };
        sheets.task = None;
        let wanted: HashSet<SheetKey> = found.iter().map(|(k, _)| *k).collect();
        for (key, mesh) in found {
            if let Some((mesh, at)) = mesh {
                let e = commands
                    .spawn((
                        Name::new(match key {
                            SheetKey::Lake(_) => "Lake",
                            SheetKey::River(_) => "River",
                        }),
                        Mesh3d(meshes.add(mesh)),
                        MeshMaterial3d(handles.lakes.clone()),
                        Transform::from_translation(at),
                        NotShadowCaster,
                        NotShadowReceiver,
                    ))
                    .id();
                if let Some(old) = sheets.shown.insert(key, e) {
                    commands.entity(old).despawn();
                }
            }
        }
        sheets.shown.retain(|k, e| {
            let keep = wanted.contains(k);
            if !keep {
                commands.entity(*e).despawn();
            }
            keep
        });
        return;
    }
    let Ok(camera) = cameras.single() else { return };
    let cell = (camera.translation.xz() / LAKE_CELL).floor().as_ivec2();
    if sheets.cell == Some(cell) {
        return;
    }
    sheets.cell = Some(cell);
    let (gen, eye, drained) = (lod.gen.clone(), camera.translation.xz(), sheets.drained.clone());
    let have: HashSet<SheetKey> = sheets.shown.keys().filter(|k| !sheets.stale.contains(*k)).copied().collect();
    sheets.stale.clear();
    sheets.task = Some(AsyncComputeTaskPool::get().spawn(async move { far_sheets(&gen, eye, &have, &drained) }));
}

/// A window being built in the background.
struct PendingMove {
    window: LodWindow,
    task: Task<WindowBuild>,
    /// Edit boxes (world samples) made in the old window meanwhile: the new
    /// one was generated before them.
    edited: Vec<(IVec3, IVec3)>,
    /// A loaded save's window ([`load_on_key`]): the old window's water
    /// isn't parked, and every terrain node rebuilds.
    load: bool,
}

/// The window move in flight, if any: one at a time.
#[derive(Resource, Default)]
struct WindowMove(Option<PendingMove>);

/// Everything a new window needs, built off the main thread.
struct WindowBuild {
    terrain: Terrain,
    grid: WaterSim,
    cells: WaterCells,
    field: WaterField,
    bricks: WaterBricks,
    image: Image,
    regions: Vec<(UVec3, Option<Mesh>)>,
}

/// Builds the window at `origin` from copies: the edits, and the parked
/// water it needs (with the old window's, as it was).
fn build_moved(gen: &WorldGen, edits: &EditStore, mut parked: ParkedWater, origin: IVec3) -> WindowBuild {
    let (terrain, mut grid) = build_window(gen, edits, &mut parked, origin);
    // A new sim wakes every column: its first live tick cost 5–11 ms.
    grid.sleep_still();
    let cells = WaterCells::from_sim(&grid);
    let field = WaterField::build(&cells);
    let bricks = WaterBricks::build(&field);
    let image = field_image(&field);
    let rd = region_dims(field.dims());
    let regions = (0..rd.z)
        .flat_map(|z| (0..rd.y).flat_map(move |y| (0..rd.x).map(move |x| UVec3::new(x, y, z))))
        .map(|r| (r, bricks.region_mesh(r)))
        .collect();
    WindowBuild { terrain, grid, cells, field, bricks, image, regions }
}

/// The window's live state, swapped as a whole when it moves.
#[derive(bevy::ecs::system::SystemParam)]
struct LiveWindow<'w> {
    terrain: ResMut<'w, Terrain>,
    grid: ResMut<'w, WaterSim>,
    cells: ResMut<'w, WaterCells>,
    field: ResMut<'w, WaterField>,
    bricks: ResMut<'w, WaterBricks>,
    volume: ResMut<'w, WaterVolume>,
    water: ResMut<'w, WaterRegions>,
    changes: ResMut<'w, WaterChanges>,
}

/// Moves the window when the camera's focus strays from it
/// ([`LodWindow::follow`]). The new window (generator, edits, water, its
/// field and boxes) is built on the async pool from copies of the edits
/// and of the water it needs, the old one's as it was then; meanwhile the
/// old window keeps flowing and taking edits. At the swap the old window's
/// water is parked, the new one catches up on whatever moved
/// ([`ParkedWater::catch_up`]) and on the edits made meanwhile, and the
/// sea's hole moves. Terrain chunks are drawn the same either way (window
/// or not, they are the generator plus the edits); only their skirts
/// change, in the background.
#[allow(clippy::too_many_arguments)]
fn follow_camera_with_window(
    mut commands: Commands,
    mut pending: ResMut<WindowMove>,
    camera: Query<(&Transform, Option<&PanOrbitCamera>), MainCamera>,
    mut lod: ResMut<TerrainLod>,
    edits: Res<EditStore>,
    mut parked: ResMut<ParkedWater>,
    spring: Res<Spring>,
    mut live: LiveWindow,
    mut images: ResMut<Assets<Image>>,
    mut materials: ResMut<Assets<WaterMaterial>>,
    mut meshes: ResMut<Assets<Mesh>>,
    regions: Query<&Mesh3d, Without<Sea>>,
    mut sea: SeaSheet,
    sea_meshes: Res<SeaMeshes>,
    mut grounds: ResMut<FarGrounds>,
    mut far_job: ResMut<FarJob>,
) {
    let Some(mut job) = pending.0.take() else {
        let Ok((transform, orbit)) = camera.single() else { return };
        let focus = orbit.map_or(transform.translation, |o| o.focus);
        let shape = lod.gen.shape(focus.x, focus.z);
        let Some(window) = lod.window.follow(focus, Some(shape.height.max(shape.water))) else { return };
        // What the new window needs of the parked water, with the old
        // window's as it is now.
        let d = live.grid.dims();
        let mut part = parked.extract(window.origin * STRIDE as i32, UVec2::new(d.x, d.z));
        let o = live.terrain.origin();
        part.park(&live.grid, o, &live.grid.levels);
        let (gen, edits) = (lod.gen.clone(), edits.clone());
        let task = AsyncComputeTaskPool::get().spawn(async move { build_moved(&gen, &edits, part, window.origin) });
        pending.0 = Some(PendingMove { window, task, edited: Vec::new(), load: false });
        return;
    };
    // A far tick in flight lands first (its water goes into the old window
    // before it parks), but the swap waits for it rather than block on it:
    // a tick can take 100 ms. No new tick starts once the build is done.
    if !job.load && far_job.task.as_ref().is_some_and(|t| !t.is_finished()) {
        pending.0 = Some(job);
        return;
    }
    let Some(mut build) = block_on(poll_once(&mut job.task)) else {
        pending.0 = Some(job);
        return;
    };
    let t = std::time::Instant::now();

    // The far tick that landed goes in first: the swap needs the real far
    // water, and what it sent into the old window goes in before it parks.
    if job.load {
        far_job.task = None;
        far_job.edited.clear();
    } else if finish_far(&mut far_job, &mut parked, &mut grounds, &lod.gen, &edits) {
        let o = live.terrain.origin();
        let changed = parked.release(&mut live.grid, o);
        live.changes.columns.extend(changed);
    }
    let t_far = t.elapsed();

    // The water: the old window's parks; the new one takes the edits made
    // since it was generated, then catches up.
    if !job.load {
        let o = live.terrain.origin();
        parked.park(&live.grid, o, &live.grid.levels);
        // Water still flowing goes on in the far sim.
        let parked = &mut *parked;
        let next = build.terrain.origin();
        with_ground(&mut grounds, &lod.gen, &edits, |g| parked.park_moving(&live.grid, o, Some(next), &live.grid.levels, &g));
    }
    let t_park = t.elapsed();
    let mut changed = Vec::new();
    if !job.edited.is_empty() {
        edits.apply(&mut build.terrain);
        let o = build.terrain.origin();
        let top = build.grid.dims().as_ivec3() - IVec3::ONE;
        for (lo, hi) in job.edited {
            let (lo, hi) = ((lo - o - IVec3::ONE).max(IVec3::ZERO), (hi - o).min(top));
            if lo.cmpgt(hi).any() {
                continue;
            }
            build.grid.update_terrain(&build.terrain, lo.as_uvec3(), hi.as_uvec3());
            for z in lo.z..=hi.z {
                for x in lo.x..=hi.x {
                    changed.push(build.grid.column_index(x as u32, z as u32) as u32);
                }
            }
        }
    }
    let o = build.terrain.origin();
    let levels = build.grid.levels.clone();
    changed.extend(parked.catch_up(&mut build.grid, o, &levels));
    let t_catch = t.elapsed();
    // Far water the new window covers, and water waiting to enter it.
    with_ground(&mut grounds, &lod.gen, &edits, |g| parked.take_far(o, build.grid.dims(), &g));
    changed.extend(parked.release(&mut build.grid, build.terrain.origin()));
    let t_take = t.elapsed();
    build.grid.succeed(&live.grid);
    build.grid.sources = spring.sources(build.terrain.origin(), build.grid.dims());

    // The field's textures: new ones (the old ones hold a field that is
    // somewhere else now), current and previous alike.
    let origin = build.terrain.origin().as_vec3();
    for handle in [live.volume.image.clone(), live.volume.previous.clone()] {
        images.remove(handle.id());
    }
    let t_water = t.elapsed();
    let previous = images.add(blank_like(&build.image));
    let image = images.add(build.image);
    for handle in live.water.materials() {
        if let Some(m) = materials.get_mut(&handle) {
            m.field = image.clone();
            m.previous = previous.clone();
            m.uniform.origin = origin.extend(0.0);
        }
    }
    *live.volume = WaterVolume::new(image, previous);
    // The previous field starts as a copy of the current one.
    live.volume.copy_next_frame();

    // The brick boxes.
    for (_, e) in std::mem::take(&mut live.water.entities) {
        if let Ok(Mesh3d(h)) = regions.get(e) {
            meshes.remove(h.id());
        }
        commands.entity(e).despawn();
    }
    live.water.origin = origin;
    for (r, mesh) in build.regions {
        place_water_region(&mut commands, &mut meshes, &mut live.water, r, mesh, None);
    }

    // The hole only where the window holds the sea.
    let top = origin.y + (job.window.chunks.y * STRIDE as u32) as f32;
    let hole = if origin.y < SEA_LEVEL && SEA_LEVEL < top { &sea_meshes.holed } else { &sea_meshes.whole };
    for (mut t, mut mesh) in &mut sea {
        t.translation = Vec3::new(origin.x, 0.0, origin.z);
        mesh.0 = hole.clone();
    }
    lod.set_window(job.window);
    if job.load {
        lod.rebuild_all();
    }
    *live.terrain = build.terrain;
    *live.grid = build.grid;
    *live.cells = build.cells;
    *live.field = build.field;
    *live.bricks = build.bricks;
    // The columns that moved on since the copy, through the usual update.
    *live.changes = WaterChanges { columns: changed, since_update: BLEND_SECS };
    info!(
        "window moved to chunk {} (swap {:?}: far {t_far:?}, park {:?}, catch-up {:?}, far in {:?}, water {:?}; {} columns caught up); {} columns parked, {:.0} cells of water",
        job.window.origin,
        t.elapsed(),
        t_park - t_far,
        t_catch - t_park,
        t_take - t_catch,
        t_water,
        live.changes.columns.len(),
        parked.column_count(),
        parked.cells()
    );
}

fn toggle_spring(keys: Res<ButtonInput<KeyCode>>, mut spring: ResMut<Spring>, terrain: Res<Terrain>, mut grid: ResMut<WaterSim>) {
    if keys.just_pressed(KeyCode::KeyG) {
        spring.on = !spring.on;
        grid.sources = spring.sources(terrain.origin(), grid.dims());
    }
}

/// Puts finished edit remeshes in place, then starts the dirty chunks'
/// once none are in flight: while digging, each remesh takes everything
/// dug since the last one started, and the frame never waits for a mesh.
#[allow(clippy::too_many_arguments)]
fn remesh_dirty_chunks(
    mut commands: Commands,
    mut dirty: ResMut<DirtyChunks>,
    mut lod: ResMut<TerrainLod>,
    terrain: Res<Terrain>,
    edits: Res<EditStore>,
    settings: Res<TerrainSettings>,
    mut meshes: ResMut<Assets<Mesh>>,
    handles: Query<&Mesh3d>,
) {
    lod.finish_remeshes(&mut commands, &mut meshes, &handles);
    if dirty.0.is_empty() || lod.remeshing() {
        return;
    }
    lod.remesh(&terrain, &edits, dirty.0.drain(), settings.snap);
}

#[allow(clippy::too_many_arguments)]
fn step_water(
    mut grid: ResMut<WaterSim>,
    mut changes: ResMut<WaterChanges>,
    gpu: Option<ResMut<GpuWater>>,
    mut parked: ResMut<ParkedWater>,
    terrain: Res<Terrain>,
    moving: Res<WindowMove>,
    lod: Res<TerrainLod>,
    edits: Res<EditStore>,
    mut grounds: ResMut<FarGrounds>,
) {
    let changed = match gpu {
        Some(mut gpu) if gpu.enabled => gpu.sim.step(&mut grid),
        _ => grid.step(),
    };
    changes.columns.extend(changed);
    // What left the window: the world outside takes it (unless a save is
    // loading: then the window belongs to the world being left).
    let drained = grid.take_drained();
    if !drained.is_empty() && !moving.0.as_ref().is_some_and(|job| job.load) {
        let o = terrain.origin();
        with_ground(&mut grounds, &lod.gen, &edits, |g| parked.drain(&drained, &grid, o, &g));
    }
}

/// The far sim's ground per coarse column ([`world_ground`]), cached: it
/// costs a generator sample and a lake and river lookup. Edits clear the
/// columns they touch.
#[derive(Resource, Default)]
pub struct FarGrounds(HashMap<IVec2, Ground>);

impl FarGrounds {
    /// Forgets the coarse columns over world samples `min..=max`.
    fn invalidate(&mut self, min: IVec3, max: IVec3) {
        let (a, b) = (far::coarse(min.xz() - 1), far::coarse(max.xz() + 1));
        self.0.retain(|k, _| k.cmplt(a).any() || k.cmpgt(b).any());
    }
}

/// Calls `f` with the far sim's ground, through the cache.
fn with_ground<T>(grounds: &mut FarGrounds, gen: &WorldGen, edits: &EditStore, f: impl FnOnce(&dyn Fn(IVec2) -> Ground) -> T) -> T {
    if grounds.0.len() > 400_000 {
        grounds.0.clear();
    }
    let cache = std::cell::RefCell::new(std::mem::take(&mut grounds.0));
    let ground = |k: IVec2| *cache.borrow_mut().entry(k).or_insert_with(|| world_ground(gen, edits, k));
    let out = f(&ground);
    grounds.0 = cache.into_inner();
    out
}

/// Far sim ticks a second.
const FAR_RATE: f32 = 5.0;

/// The far sim's tick in flight on the async pool. Meanwhile
/// `ParkedWater::far` is a stand-in that takes what arrives (drains, pours);
/// it is merged into the ticked water when the tick lands. Anything that
/// needs the real far water (a window swap, a save) lands it first
/// ([`finish_far`]), waiting for it if need be (a tick is a few ms at most).
#[derive(Resource, Default)]
pub struct FarJob {
    task: Option<Task<FarDone>>,
    /// Edit boxes (world samples) made while it ran: their ground changes
    /// once it lands.
    edited: Vec<(IVec3, IVec3)>,
    /// The far water's columns, held units and awake columns when the tick
    /// set off, for the HUD meanwhile.
    shown: (usize, i64, usize),
}

impl FarJob {
    pub fn running(&self) -> bool {
        self.task.is_some()
    }
}

struct FarDone {
    far: far::FarWater,
    cache: HashMap<IVec2, Ground>,
    tick: far::Tick,
    /// The window the tick saw.
    origin: IVec3,
    dims: UVec3,
}

/// Lands the tick in flight, if any (waiting for it): the ticked water
/// replaces the stand-in, which is merged in; edits made meanwhile change
/// its ground; what flowed into the window it saw is outflow, for
/// [`ParkedWater::release`]. Returns whether one landed.
fn finish_far(job: &mut FarJob, parked: &mut ParkedWater, grounds: &mut FarGrounds, gen: &WorldGen, edits: &EditStore) -> bool {
    let Some(task) = job.task.take() else { return false };
    let done = block_on(task);
    let inbox = std::mem::replace(&mut parked.far, done.far);
    // Ground the main thread looked up meanwhile is newer: it wins.
    let mut cache = done.cache;
    cache.extend(grounds.0.drain());
    grounds.0 = cache;
    let boxes = std::mem::take(&mut job.edited);
    for &(min, max) in &boxes {
        grounds.invalidate(min, max);
    }
    with_ground(grounds, gen, edits, |g| {
        parked.far.merge(inbox, &g);
        for &(min, max) in &boxes {
            parked.far.ground_changed(far::coarse(min.xz()), far::coarse(max.xz()), &g);
        }
    });
    let size = IVec2::new(done.dims.x as i32, done.dims.z as i32);
    for (k, units) in done.tick.to_window {
        parked.give(k, units, done.origin.xz(), size);
    }
    true
}

/// The far sim's tick ([`FarWater::tick`](far::FarWater::tick)), 5 times a
/// second on the async pool: it sees the window as a wall except its border
/// columns, at their water's head. When it lands, what flowed into the
/// window is put onto its columns' top rooms, and the window's edge columns
/// hold water up to the far water's head outside them, so the two meet
/// level instead of trading the same water back and forth.
#[allow(clippy::too_many_arguments)]
fn step_far_water(
    time: Res<Time>,
    mut clock: Local<f32>,
    mut parked: ResMut<ParkedWater>,
    lod: Res<TerrainLod>,
    edits: Res<EditStore>,
    mut grounds: ResMut<FarGrounds>,
    mut job: ResMut<FarJob>,
    mut grid: ResMut<WaterSim>,
    terrain: Res<Terrain>,
    mut changes: ResMut<WaterChanges>,
    moving: Res<WindowMove>,
) {
    let o = terrain.origin();
    let d = grid.dims();
    if job.task.as_ref().is_some_and(|t| t.is_finished()) {
        finish_far(&mut job, &mut parked, &mut grounds, &lod.gen, &edits);
        changes.columns.extend(parked.release(&mut grid, o));
        set_far_edge_levels(&mut grid, &parked, o);
    }
    *clock += time.delta_secs();
    if *clock < 1.0 / FAR_RATE || job.running() {
        return;
    }
    *clock = (*clock - 1.0 / FAR_RATE).min(1.0 / FAR_RATE);
    // Not while a load is pending, nor while a finished window build waits
    // for the swap (which waits for the tick in flight).
    if moving.0.as_ref().is_some_and(|job| job.load || job.task.is_finished()) || parked.far.awake() == 0 {
        return;
    }
    let size = IVec2::new(d.x as i32, d.z as i32);
    // The window's border columns: the highest water (or floor) of each
    // coarse column's top rooms.
    let mut border: bevy::platform::collections::HashMap<IVec2, f32> = Default::default();
    let (lo, hi) = (far::coarse(o.xz()), far::coarse(o.xz() + size - 1));
    for kz in lo.y..=hi.y {
        for kx in lo.x..=hi.x {
            if kx != lo.x && kx != hi.x && kz != lo.y && kz != hi.y {
                continue;
            }
            let k = IVec2::new(kx, kz);
            let mut head: Option<f32> = None;
            for z in 0..far::STEP {
                for x in 0..far::STEP {
                    let l = k * far::STEP + IVec2::new(x, z) - o.xz();
                    if l.cmplt(IVec2::ZERO).any() || l.cmpge(size).any() {
                        continue;
                    }
                    if let Some(r) = grid.column(l.x as u32, l.y as u32).rooms.last() {
                        let h = o.y as f32 + r.surface() as f32 / FULL as f32;
                        head = Some(head.map_or(h, |m: f32| m.max(h)));
                    }
                }
            }
            if let Some(h) = head {
                border.insert(k, h);
            }
        }
    }
    let mut far = std::mem::take(&mut parked.far);
    job.shown = (far.len(), far.held(), far.awake());
    if grounds.0.len() > 400_000 {
        grounds.0.clear();
    }
    let cache = std::mem::take(&mut grounds.0);
    let (gen, edits) = (lod.gen.clone(), edits.clone());
    job.task = Some(AsyncComputeTaskPool::get().spawn(async move {
        let cache = std::cell::RefCell::new(cache);
        let ground = |k: IVec2| *cache.borrow_mut().entry(k).or_insert_with(|| world_ground(&gen, &edits, k));
        let tick = far.tick(&ground, &window_covers(o, d, &ground), &border);
        FarDone { far, cache: cache.into_inner(), tick, origin: o, dims: d }
    }));
}

/// The window's edge columns hold water up to the far water's head just
/// outside them (else their flood level).
fn set_far_edge_levels(grid: &mut WaterSim, parked: &ParkedWater, o: IVec3) {
    let d = grid.dims();
    let far_head = |grid: &WaterSim, x: u32, z: u32| {
        let side = if x == 0 {
            IVec2::NEG_X
        } else if x + 1 == d.x {
            IVec2::X
        } else if z == 0 {
            IVec2::NEG_Y
        } else {
            IVec2::Y
        };
        let w = o.xz() + IVec2::new(x as i32, z as i32);
        let flood = grid.levels.at(w);
        let size = IVec2::new(d.x as i32, d.z as i32);
        let head = parked.far.get(far::outside(w + side, side, o.xz(), o.xz() + size)).filter(|c| c.water > c.flood).map_or(flood, |c| c.head().max(flood));
        ((head - o.y as f32).max(0.0) * FULL as f32) as u32
    };
    let mut differs = false;
    for z in 0..d.z {
        for x in 0..d.x {
            if (x == 0 || z == 0 || x + 1 == d.x || z + 1 == d.z) && far_head(grid, x, z).abs_diff(grid.edge_level(grid.column_index(x, z))) > FULL / 4 {
                differs = true;
            }
        }
    }
    if differs {
        // Only edge columns have an edge level; the rest are never read.
        let levels: Vec<u32> = (0..d.x * d.z)
            .map(|i| {
                let (x, z) = (i % d.x, i / d.x);
                if x == 0 || z == 0 || x + 1 == d.x || z + 1 == d.z { far_head(grid, x, z) } else { 0 }
            })
            .collect();
        grid.set_edge_levels(|x, z| levels[(x + d.x * z) as usize]);
    }
}

/// Puts water region `r`'s brick boxes in place: spawns, replaces or
/// despawns.
fn place_water_region(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    water: &mut WaterRegions,
    r: UVec3,
    mesh: Option<Mesh>,
    old: Option<&Mesh3d>,
) {
    if let Some(Mesh3d(handle)) = old {
        meshes.remove(handle.id());
    }
    match (mesh, water.entities.get(&r).copied()) {
        (Some(mesh), Some(e)) => replace_mesh(commands, meshes, e, mesh),
        (Some(mesh), None) => {
            // Boxes are in field cells, placed at the window's origin.
            let e = commands
                .spawn((
                    Name::new(format!("Water region {r}")),
                    Mesh3d(meshes.add(mesh)),
                    water.box_render(),
                    Transform::from_translation(water.origin),
                    NotShadowCaster,
                ))
                .id();
            water.entities.insert(r, e);
        }
        (None, Some(e)) => {
            commands.entity(e).despawn();
            water.entities.remove(&r);
        }
        (None, None) => {}
    }
}

/// Moves the water field toward the sim, at most ten times a second: the
/// changed samples go to the GPU texture, and regions where a brick turned
/// on or off get new boxes.
#[allow(clippy::too_many_arguments)]
fn update_water(
    mut commands: Commands,
    time: Res<Time>,
    grid: Res<WaterSim>,
    mut cells: ResMut<WaterCells>,
    mut field: ResMut<WaterField>,
    mut changes: ResMut<WaterChanges>,
    mut volume: ResMut<WaterVolume>,
    mut bricks: ResMut<WaterBricks>,
    mut water: ResMut<WaterRegions>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<WaterMaterial>>,
    old: Query<&Mesh3d>,
) {
    changes.since_update += time.delta_secs();
    let idle = changes.columns.is_empty() && !field.is_easing();
    if idle || changes.since_update < BLEND_SECS {
        return;
    }
    changes.since_update = 0.0;
    let mut columns = std::mem::take(&mut changes.columns);
    columns.sort_unstable();
    columns.dedup();
    let t = std::time::Instant::now();
    let changed = cells.update(&grid, &columns);
    let t_cells = t.elapsed();
    field.retarget(&cells, &changed);
    let t_retarget = t.elapsed();
    field.advance(WATER_EASE);
    let samples = field.take_changed();
    if samples.is_empty() {
        return;
    }
    volume.queue(&field, &samples);
    // The shader blends from the field as it was to the new one over the
    // next update interval.
    water.blend_start = time.elapsed_secs_wrapped();
    for handle in water.materials() {
        if let Some(m) = materials.get_mut(&handle) {
            m.start_blend(water.blend_start);
        }
    }
    let regions = bricks.update(&field, &samples);
    for &r in &regions {
        let previous = water.entities.get(&r).and_then(|&e| old.get(e).ok()).cloned();
        place_water_region(&mut commands, &mut meshes, &mut water, r, bricks.region_mesh(r), previous.as_ref());
    }
    debug!("water update: {} columns, {} cells, {} samples, {} regions in {:?} (cells {:?}, retarget {:?})", columns.len(), changed.len(), samples.len(), regions.len(), t.elapsed(), t_cells, t_retarget - t_cells);
}

/// Clearance, in cells, kept between the near plane and a water surface:
/// several of the field's 8-bit level steps (1/127.5 of a cell each), so
/// rays leaving the near plane never start within a step of the surface.
const WATERLINE_CLEARANCE: f32 = 0.03;

/// How close, in cells, the camera may come to a water surface: as far as
/// the near plane reaches from the camera (to its corners), plus
/// [`WATERLINE_CLEARANCE`]. Closer, the near plane can straddle the surface,
/// and rays that should meet it from below run almost parallel to it, where
/// its level steps show as blocks. So the camera passes through the surface
/// instead of resting in it, as in most games.
fn waterline_margin(projection: &Projection) -> f32 {
    let reach = match projection {
        Projection::Perspective(p) => {
            let half = (p.fov * 0.5).tan();
            p.near * (1.0 + half * half * (1.0 + p.aspect_ratio * p.aspect_ratio)).sqrt()
        }
        _ => 0.1,
    };
    reach + WATERLINE_CLEARANCE
}

/// Moves the camera vertically out of the band around a water surface
/// ([`waterline_margin`]), to whichever side it is on. Near a level surface
/// the field is the signed height below it, so the shift is exact there; by
/// a waterfall it is at most the margin.
fn keep_camera_off_waterline(
    time: Res<Time>,
    terrain: Res<Terrain>,
    field: Res<WaterField>,
    water: Res<WaterRegions>,
    mut camera: Query<(&mut Transform, &Projection), MainCamera>,
) {
    let Ok((mut transform, projection)) = camera.single_mut() else { return };
    let margin = waterline_margin(projection);
    // The field as drawn this frame: the same blend as the shader's.
    // The clock wraps every hour (as the shader's does).
    let f = (time.elapsed_secs_wrapped() - water.blend_start).rem_euclid(3600.0) / BLEND_SECS;
    for _ in 0..2 {
        let s = field.value_between(transform.translation - terrain.origin().as_vec3(), f);
        if s.abs() >= margin {
            break;
        }
        let target = if s > 0.0 { margin } else { -margin };
        transform.translation.y += s - target;
    }
}

#[cfg(test)]
mod waterline_tests {
    use super::*;

    /// With the camera at the margin from a level surface, no point of the
    /// near plane comes within the clearance of it, whichever way the camera
    /// looks.
    #[test]
    fn the_near_plane_never_reaches_the_surface() {
        let projection = Projection::Perspective(PerspectiveProjection { aspect_ratio: 21.0 / 9.0, ..default() });
        let Projection::Perspective(p) = &projection else { unreachable!() };
        let margin = waterline_margin(&projection);
        let half_y = (p.fov * 0.5).tan() * p.near;
        let half_x = half_y * p.aspect_ratio;
        for pitch in -90..=90 {
            let rotation = Quat::from_rotation_x((pitch as f32).to_radians());
            for (sx, sy) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
                let corner = rotation * Vec3::new(sx * half_x, sy * half_y, -p.near);
                assert!(margin - corner.y.abs() >= WATERLINE_CLEARANCE - 1e-6, "pitch {pitch}");
            }
        }
    }
}

/// The HUD's inputs past Bevy's sixteen.
type HudExtras<'w, 's> = (
    Res<'w, Menus>,
    Res<'w, bevy::diagnostic::DiagnosticsStore>,
    Query<'w, 's, &'static ViewVisibility>,
    Res<'w, BuildMaterial>,
    Res<'w, crate::voxel_terrain::render::daylight::DayCycle>,
    Res<'w, Sfx>,
);

#[allow(clippy::too_many_arguments)]
fn hud(
    grid: Res<WaterSim>,
    parked: Res<ParkedWater>,
    far_job: Res<FarJob>,
    lod: Res<TerrainLod>,
    time: Res<Time>,
    status: Res<SaveStatus>,
    settings: Res<TerrainSettings>,
    gpu_water: Option<Res<GpuWater>>,
    play: Res<PlayMode>,
    spring: Res<Spring>,
    slot: Res<SaveSlot>,
    water: Res<WaterRegions>,
    camera: Query<(&GlobalTransform, Option<&PanOrbitCamera>), MainCamera>,
    (menus, diagnostics, seen, build, cycle, sfx): HudExtras,
    mut next: Local<f32>,
    mut texts: Query<HudText, HudFilter>,
) {
    // Four times a second: the counts walk every water column (and a new
    // string relays the text), about a millisecond a frame otherwise.
    if time.elapsed_secs() < *next {
        return;
    }
    *next = time.elapsed_secs() + 0.25;
    let spring = match (spring.on, grid.sources.is_empty()) {
        (false, _) => "off",
        (true, false) => "on",
        (true, true) => "on, out of the window",
    };
    let snap = match settings.snap {
        0 => "off".to_string(),
        n => format!("1/{n}"),
    };
    let water_on = match gpu_water {
        Some(g) if g.enabled => "GPU",
        _ if grid.params.source_water => "CPU, source water",
        _ => "CPU",
    };
    // While a tick runs, the far water is a stand-in: show it as it set off.
    let far_shown = if far_job.running() { far_job.shown } else { (parked.far.len(), parked.far.held(), parked.far.awake()) };
    let mut controls = format!(
        "WASD move  Space jump/swim  Shift run  Tab {}   E dig   R build ({:?}, 1-8)   F pour   Q torch   H water res ({})   G spring ({spring})   T snap ({snap})   V water ({water_on})   C culling ({})   N time ({:02}:{:02})   M sound ({})   F5 save / F9 load slot {} (F6)   F1 debug",
        if play.on { "free camera" } else { "character" },
        build.0,
        if water.half { "half" } else { "full" },
        if lod.culling { "on" } else { "off" },
        ((6.0 + cycle.t * 24.0) as u32) % 24,
        ((cycle.t * 24.0 * 60.0) as u32) % 60,
        if crate::voxel_terrain::sound::muted(&sfx) { "off" } else { "on" },
        slot.0,
    );
    if time.elapsed_secs() < status.shown_until {
        controls.push_str(&format!("\n{}", status.message));
    }

    let page = match menus.open {
        None => None,
        Some(KeyCode::F1) => Some(debug_page(&grid, &parked, far_shown, &lod, &camera, &diagnostics, &seen)),
        Some(key) => {
            let name = MENU_KEYS.iter().find(|(k, _)| *k == key).map_or("?", |(_, n)| *n);
            Some(format!("{name}: nothing bound yet"))
        }
    };
    for (mut text, mut visibility, panel) in &mut texts {
        let shown = if panel { page.clone().unwrap_or_default() } else { controls.clone() };
        let visible = if panel && page.is_none() { Visibility::Hidden } else { Visibility::Inherited };
        visibility.set_if_neq(visible);
        if text.0 != shown {
            text.0 = shown;
        }
    }
}

/// The F1 page: where the camera is and looks (as `BEVY_VERSE_VIEW` takes
/// it, so a view can be taken again), frame times, and the world's counts.
fn debug_page(
    grid: &WaterSim,
    parked: &ParkedWater,
    far_shown: (usize, i64, usize),
    lod: &TerrainLod,
    camera: &Query<(&GlobalTransform, Option<&PanOrbitCamera>), MainCamera>,
    diagnostics: &bevy::diagnostic::DiagnosticsStore,
    seen: &Query<&ViewVisibility>,
) -> String {
    use bevy::diagnostic::FrameTimeDiagnosticsPlugin;
    use std::fmt::Write;
    let mut out = String::from("Debug (F1)\n");
    if let Ok((transform, orbit)) = camera.single() {
        let eye = transform.translation();
        let focus = orbit.map_or(eye + transform.forward() * 10.0, |o| o.focus);
        let look = (focus - eye).normalize_or(Vec3::NEG_Z);
        let yaw = look.x.atan2(-look.z).to_degrees();
        let pitch = look.y.asin().to_degrees();
        let chunk = (eye / STRIDE as f32).floor().as_ivec3();
        let _ = writeln!(out, "eye {:.1} / {:.1} / {:.1}   chunk [{}, {}, {}]", eye.x, eye.y, eye.z, chunk.x, chunk.y, chunk.z);
        let _ = writeln!(out, "focus {:.1} / {:.1} / {:.1}   {:.0} away", focus.x, focus.y, focus.z, eye.distance(focus));
        let _ = writeln!(out, "facing {} (yaw {:.0}, pitch {:.0})", facing(yaw), yaw, pitch);
        let _ = writeln!(
            out,
            "BEVY_VERSE_VIEW={:.0},{:.0},{:.0},{:.0},{:.0},{:.0}",
            eye.x, eye.y, eye.z, focus.x, focus.y, focus.z
        );
    }
    if let Some(frame) = diagnostics.get(&FrameTimeDiagnosticsPlugin::FRAME_TIME) {
        let worst = frame.measurements().map(|m| m.value).fold(0.0, f64::max);
        let _ = writeln!(
            out,
            "frame {:.1} ms average, {:.1} ms worst (last {} frames), {:.0} fps",
            frame.average().unwrap_or(0.0),
            worst,
            frame.history_len(),
            1000.0 / frame.average().unwrap_or(1000.0).max(0.001),
        );
    }
    let _ = writeln!(
        out,
        "terrain {} chunks, {} building, {} caves unbuilt; {} hidden ({} by caves, {} behind ground)",
        lod.counts().0,
        lod.counts().1,
        lod.cave_counts().0,
        lod.cull_stats.hidden,
        lod.cull_stats.by_caves,
        lod.cull_stats.by_horizon,
    );
    let _ = writeln!(
        out,
        "triangles {} k, {} k of them hidden; culling took {} us",
        lod.cull_stats.triangles / 1000,
        lod.cull_stats.hidden_triangles / 1000,
        lod.cull_stats.micros,
    );
    // Triangles per level: resident, and in view (frustum and culling
    // passed, `ViewVisibility`); trees apart.
    let mut levels = [[0usize; 2]; 16];
    let mut trees = [0usize; 2];
    let mut nodes = [0usize; 16];
    for key in lod.drawn_keys() {
        nodes[key.level.min(15) as usize] += 1;
    }
    for (level, entity, triangles, tree) in lod.drawn_parts() {
        let visible = seen.get(entity).is_ok_and(|v| v.get());
        let row = if tree { &mut trees } else { &mut levels[level.min(15) as usize] };
        row[0] += triangles;
        row[1] += triangles * visible as usize;
    }
    let total_seen: usize = levels.iter().map(|l| l[1]).sum::<usize>() + trees[1];
    let _ = write!(out, "in view {} k triangles; by level (in view / resident, k):", total_seen / 1000);
    for (level, [all, visible]) in levels.iter().enumerate().filter(|(_, l)| l[0] > 0) {
        let _ = write!(out, "  L{level} {}/{} ({} nodes)", visible / 1000, all / 1000, nodes[level]);
    }
    let _ = writeln!(out, "  trees {}/{}", trees[1] / 1000, trees[0] / 1000);
    let _ = writeln!(
        out,
        "window at chunk {} (y {}..{}); water {:.0} cells, {} active; {:.0} cells parked; {:.0} moving outside ({} columns, {} awake)",
        lod.window.origin,
        lod.window.origin.y * STRIDE as i32,
        (lod.window.origin.y + WORLD_CHUNKS.y as i32) * STRIDE as i32,
        grid.total() as f64 / FULL as f64,
        grid.active_count(),
        parked.cells(),
        far_shown.1.max(0) as f64 / FULL as f64,
        far_shown.0,
        far_shown.2,
    );
    // GPU pass times, when BEVY_VERSE_GPU_TIMES turned them on.
    let mut passes: Vec<(String, f64)> = diagnostics
        .iter()
        .filter(|d| d.path().as_str().ends_with("elapsed_gpu"))
        .filter_map(|d| Some((d.path().as_str().trim_start_matches("render/").trim_end_matches("/elapsed_gpu").to_string(), d.average()?)))
        .filter(|(_, ms)| *ms > 0.05)
        .collect();
    if passes.is_empty() {
        out.push_str("GPU pass times: run with BEVY_VERSE_GPU_TIMES=1");
    } else {
        passes.sort_by(|a, b| b.1.total_cmp(&a.1));
        let total: f64 = passes.iter().map(|p| p.1).sum();
        let _ = write!(out, "GPU {total:.1} ms:");
        for (name, ms) in passes {
            let _ = write!(out, "\n  {ms:5.2} ms  {name}");
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::voxel_terrain::{
        isosurface::{MeshOptions, S_MAX},
        water::sim::WaterParams,
    };

    /// The cursor reaches past the window: the height-field march finds the
    /// ground far away, skipping the window's box, and the patch built
    /// around it (as `cursor_hit` builds it) puts the exact hit beside it.
    #[test]
    fn the_cursor_reaches_past_the_window() {
        let gen = WorldGen::default();
        let window = (Vec3::ZERO, Vec3::new(244.0, 124.0, 244.0));
        let eye = Vec3::new(120.0, 160.0, 120.0);
        for target in [Vec2::new(700.0, 650.0), Vec2::new(-300.0, 400.0), Vec2::new(150.0, -500.0)] {
            let ground = Vec3::new(target.x, gen.shape(target.x, target.y).height, target.y);
            let dir = (ground - eye).normalize();
            let t = ground_hit(&gen, eye, dir, CURSOR_REACH, window).expect("no ground");
            let p = eye + dir * t;
            assert!((p.y - gen.shape(p.x, p.z).height).abs() < 0.5, "{p} is off the ground");
            assert!(t <= (ground - eye).length() + 0.5, "{p} is past the ground aimed at");
            let chunk = ((p - 32.0) / STRIDE as f32).floor().as_ivec3();
            let mut patch = Terrain::new_at(UVec3::splat(PATCH_CHUNKS), chunk);
            gen.generate(&mut patch);
            let po = patch.origin().as_vec3();
            let hit = patch.raycast(eye + dir * (t - 25.0) - po, dir, 60.0).expect("the patch misses") + po;
            assert!(hit.distance(p) < 3.0, "patch hit {hit}, height field {p}");
        }
        // Nothing but the window's box in reach: no far hit.
        let down = Vec3::new(0.0, -1.0, 0.0);
        assert_eq!(ground_hit(&gen, Vec3::new(120.0, 120.0, 120.0), down, 100.0, window), None);
    }

    /// Digging a pit beside the lake remeshes the chunks it touches, and the
    /// lake flows into it.
    #[test]
    fn a_pit_dug_by_the_lake_fills_from_it() {
        let mut terrain = Terrain::new(UVec3::new(2, 1, 2));
        let [nx, ny, nz] = terrain.dims();
        // A flat floor at 10.4 with a basin of water held by a rim.
        for z in 0..nz {
            for y in 0..ny {
                for x in 0..nx {
                    let basin = (20..40).contains(&x) && (20..40).contains(&z);
                    let h = if basin { 6.4 } else { 10.4 };
                    terrain.set(x, y, z, Sample::new(density_from_distance(h - y as f32), Material::Grass));
                }
            }
        }
        let mut grid = WaterSim::for_terrain(&terrain);
        grid.params = WaterParams { drain_edges: false, edge_level: 0, drain_floor: false, evaporate_at: 0, source_water: false };
        grid.flood_below(9.0, UVec3::new(20, 0, 20), UVec3::new(39, 20, 39));
        grid.settle(500);
        let before = grid.total();
        assert!(before > 0);

        // A pit just outside the basin's x = 40 wall, cutting through it.
        let (min, max) = brush(&mut terrain, Vec3::new(41.0, 8.0, 30.0), 3.0, true, Material::Stone, S_MAX as f32);
        let chunks = terrain.chunks_containing(min, max);
        assert!(!chunks.is_empty());
        for c in &chunks {
            assert!(!dual::mesh(&terrain.chunk_buffer(*c), &MeshOptions::chunk(crate::voxel_terrain::world::terrain::CHUNK, dual::SNAP)).is_empty());
        }
        let cmin = (min - IVec3::ONE).max(IVec3::ZERO).as_uvec3();
        grid.update_terrain(&terrain, cmin, max.as_uvec3());
        grid.settle(3000);

        assert_eq!(grid.total(), before, "water was lost");
        let pit = UVec3::new(41, 6, 30);
        assert!(grid.water_at(pit) > 0, "the lake never reached the pit");
    }
}
