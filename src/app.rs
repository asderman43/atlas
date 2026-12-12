//! The game: every plugin, resource and system put together.
//!
//! A generated world, streamed round a noclip camera at LOD, editable in
//! the window that follows it (E dig, R build, Q torch; `play/`).
//!
//! **States.** [`AppState::Loading`] until the world is in place and the
//! terrain round the camera is built (`loading.rs`), then
//! [`AppState::Playing`]. Everything touching the world runs in `Playing`
//! only; the terrain streams in both.
//!
//! **Order within a frame** ([`Step`], in `Update`): loading, then the
//! window follows the camera, then the player's actions (tools, saves),
//! then the terrain (remeshing edits, streaming, culling), then what is
//! shown (HUD, weather, day, lights, animals).

use bevy::{pbr::MaterialPlugin, prelude::*};

use atlas_world::edits::EditStore;

use crate::{
    dev::{
        config::config, day_cycle, fly, fly_velocity, press_scripted_keys, screenshot_and_exit, scripted_keys, toggle_culling, view_override,
        weather, Fly, ScreenshotAfter,
    },
    loading::{finish_loading, setup},
    persist::{finish_saves, load_on_key, save_on_exit, save_on_key, track_visited, SaveSlot, SaveStatus, Saving},
    play::{
        animals,
        camera::NoclipPlugin,
        cursor::FarPatch,
        tools::{edit, pick_material, place_torch, show_brush, spawn_brush, BuildMaterial},
    },
    render::{
        foliage::{impostors::CardMaterial, trees::TreeMaterial},
        light::{cave, torches::TorchPlugin},
        sky::{
            daylight::run_day,
            dome::{follow_camera, SkyMaterial},
            fireflies,
            weather::{run_weather, spawn_precip, PrecipMaterial},
        },
        terrain::{climate, material::TerrainMaterial},
    },
    terrain::{
        stream::{cull_terrain, stream_terrain, TerrainLod},
        window::{follow_camera_with_window, keep_left_chunks, remesh_dirty_chunks, DirtyChunks, LeftChunks, WindowMove},
    },
    ui::{hud, toggle_menus, Menus},
};

/// Direction towards the sun.
pub(crate) const SUN: Vec3 = Vec3::new(-0.55, 0.62, 0.55);

/// Distance fog: colour, start, end. It ends inside the LOD view distance (`lod::VIEW`), so nothing pops at the
/// horizon.
pub(crate) const FOG: (Color, f32, f32) = (Color::srgb(0.62, 0.77, 0.94), 260.0, 3200.0);

/// The camera's far plane: beyond the fog and the sky dome.
pub(crate) const FAR: f32 = 12_000.0;

/// Where the game is: building the world, or in it.
#[derive(States, Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum AppState {
    /// The save read, the window generated, the terrain round the camera
    /// built, behind a progress line.
    #[default]
    Loading,
    /// The world is in place ([`WorldReady`](crate::loading::WorldReady)
    /// says since when).
    Playing,
}

/// The steps of a frame in `Update`, in this order.
#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Step {
    /// Start-up: putting the built world in place.
    Load,
    /// The camera moves (scripted glides) and the window follows it.
    Window,
    /// The player's actions: tools, torches, culling key, saves and loads.
    Act,
    /// The terrain catches up: edits remeshed, LOD streamed, culling.
    Terrain,
    /// What is shown: HUD, weather, daylight, cave light, fireflies,
    /// climate map, animals.
    Show,
}

pub struct AtlasPlugin;

impl Plugin for AtlasPlugin {
    fn build(&self, app: &mut App) {
        let playing = in_state(AppState::Playing);
        app.add_plugins((
            MaterialPlugin::<TerrainMaterial>::default(),
            MaterialPlugin::<SkyMaterial>::default(),
            MaterialPlugin::<TreeMaterial>::default(),
            MaterialPlugin::<CardMaterial>::default(),
            MaterialPlugin::<PrecipMaterial> { prepass_enabled: false, shadows_enabled: false, ..default() },
            MaterialPlugin::<fireflies::FireflyMaterial> { prepass_enabled: false, shadows_enabled: false, ..default() },
            TorchPlugin,
            // A scripted view (ATLAS_VIEW) ignores input, so the shot
            // is the one asked for.
            NoclipPlugin { enabled: view_override().is_none() },
        ))
        .init_state::<AppState>()
        .configure_sets(Update, (Step::Load, Step::Window, Step::Act, Step::Terrain, Step::Show).chain())
        .configure_sets(Update, (Step::Window, Step::Act, Step::Show).run_if(playing.clone()))
        // Resources.
        .insert_resource(ClearColor(Color::srgb(0.56, 0.74, 0.93)))
        .insert_resource(cave::DayFog(FOG, 1.0))
        .insert_resource(day_cycle())
        .insert_resource(weather())
        // ATLAS_DEBUG: start with the F1 page open (screenshot runs).
        .insert_resource(Menus { open: config().debug.then_some(KeyCode::F1) })
        .init_resource::<DirtyChunks>()
        .init_resource::<SaveStatus>()
        .init_resource::<Saving>()
        .init_resource::<EditStore>()
        .init_resource::<WindowMove>()
        .init_resource::<LeftChunks>()
        .init_resource::<FarPatch>()
        .init_resource::<BuildMaterial>()
        .init_resource::<SaveSlot>()
        .init_resource::<cave::Underground>()
        .init_resource::<fireflies::Swarm>()
        .add_systems(
            Startup,
            (setup, cave::spawn_lantern, spawn_brush, spawn_precip, fireflies::spawn_fireflies, animals::setup_herd),
        )
        // The frame's steps.
        .add_systems(Update, toggle_menus)
        .add_systems(Update, finish_loading.in_set(Step::Load).run_if(in_state(AppState::Loading)))
        .add_systems(Update, (follow_camera_with_window, keep_left_chunks).chain().in_set(Step::Window))
        .add_systems(Update, (edit, show_brush, pick_material, place_torch, toggle_culling, save_on_key, finish_saves, load_on_key).chain().in_set(Step::Act))
        .add_systems(
            Update,
            (
                remesh_dirty_chunks.run_if(playing.clone()),
                // Streams from the start-up build on (`TerrainLod::start_all`).
                stream_terrain.run_if(resource_exists::<TerrainLod>),
                cull_terrain.run_if(playing.clone()),
                track_visited.run_if(playing.clone()),
            )
                .chain()
                .in_set(Step::Terrain),
        )
        .add_systems(
            Update,
            (
                hud,
                run_weather,
                run_day.after(run_weather),
                cave::cave_light.after(hud).after(run_day),
                fireflies::run_fireflies.after(run_weather),
                climate::follow_climate.run_if(resource_exists::<climate::ClimateMap>),
                (animals::spawn_animals, animals::move_animals).chain(),
            )
                .in_set(Step::Show),
        )
        .add_systems(PostUpdate, follow_camera.run_if(playing.clone()).before(TransformSystem::TransformPropagate))
        .add_systems(Last, save_on_exit.run_if(playing.clone()));
        // Scripted runs.
        if let Some(v) = fly_velocity() {
            app.insert_resource(Fly { velocity: v, worst: 0.0, frames: 0, slow: 0 })
                .add_systems(Update, fly.before(follow_camera_with_window).in_set(Step::Window));
        }
        if let Some(script) = scripted_keys() {
            app.insert_resource(script)
                .add_systems(PreUpdate, press_scripted_keys.after(bevy::input::InputSystem).run_if(playing.clone()));
        }
        if config().fps_cap.is_some() {
            app.add_systems(Last, crate::dev::cap_frame_rate);
        }
        match config().frame_log.as_deref().and_then(crate::dev::FrameLog::create) {
            Some(log) => app.insert_resource(log).add_systems(First, crate::dev::log_frames.after(bevy::time::TimeSystem)),
            None => app.add_systems(First, crate::dev::drop_stream_stats),
        };
        if let Some(path) = config().screenshot.clone() {
            app.insert_resource(ScreenshotAfter { path, frames: 0, taken: None, saved: Default::default() })
                .add_systems(Update, screenshot_and_exit.in_set(Step::Show));
        }
    }
}
