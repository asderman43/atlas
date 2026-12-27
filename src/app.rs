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
//! shown (HUD, cave light, climate map).

use bevy::{pbr::MaterialPlugin, prelude::*};

use atlas_voxel::size::VOXEL;
use atlas_world::{edits::EditStore, lod::LEVELS, terrain::STRIDE};

use crate::{
    dev::{
        config::config, fly, fly_velocity, press_scripted_keys, screenshot_and_exit, scripted_keys, toggle_culling, view_override, Fly,
        ScreenshotAfter,
    },
    loading::{finish_loading, setup},
    persist::{finish_saves, load_on_key, save_on_exit, save_on_key, track_visited, SaveSlot, SaveStatus, Saving},
    play::{
        camera::NoclipPlugin,
        cursor::FarPatch,
        tools::{edit, pick_material, place_torch, show_brush, spawn_brush, BuildMaterial},
    },
    render::{
        draw,
        foliage::{impostors::CardMaterial, trees::TreeMaterial},
        light::{cave, torches::TorchPlugin},
        terrain::{climate, material::TerrainMaterial},
    },
    terrain::{
        stream::{stream_terrain, TerrainLod},
        window::{follow_camera_with_window, keep_left_chunks, remesh_dirty_chunks, DirtyChunks, LeftChunks, WindowMove},
    },
    ui::{hud, toggle_menus, Menus},
    visibility::{cull_terrain, Culling},
};

/// Direction towards the sun.
pub(crate) const SUN: Vec3 = Vec3::new(-0.55, 0.62, 0.55);

/// The sky: the clear colour, and the distance fog's.
pub(crate) const SKY: Color = Color::srgb(0.62, 0.77, 0.94);

/// The daylight's distance fog for a view distance of `view` world units: colour, start, end. It ends
/// inside the view, so nothing pops at the horizon. Fogged land and sky don't match exactly on screen:
/// tone mapping is applied to the land only (`docs/memory/rendering.md`).
pub(crate) fn fog(view: f32) -> (Color, f32, f32) {
    (SKY, 260.0, view - 200.0)
}

/// The camera's far plane: past the farthest corner of any chunk in view, at the longest
/// view distance.
pub(crate) const FAR: f32 = {
    let widest = STRIDE as f32 * VOXEL * (1 << (LEVELS - 1)) as f32;
    // √3: the diagonal.
    let past = 12_100.0 + 1.7321 * widest;
    if past > 20_000.0 { past } else { 20_000.0 }
};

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
    /// The player's actions: tools, torches, culling and draw-mode keys,
    /// saves and loads.
    Act,
    /// The terrain catches up: edits remeshed, LOD streamed, culling.
    Terrain,
    /// What is shown: HUD, cave light, climate map, draw mode.
    Show,
}

pub struct AtlasPlugin;

impl Plugin for AtlasPlugin {
    fn build(&self, app: &mut App) {
        crate::settings::report();
        let playing = in_state(AppState::Playing);
        app.add_plugins((
            MaterialPlugin::<TerrainMaterial>::default(),
            MaterialPlugin::<TreeMaterial>::default(),
            MaterialPlugin::<CardMaterial>::default(),
            TorchPlugin,
            crate::dev::console::ConsolePlugin,
            // A scripted view (ATLAS_VIEW) ignores input, so the shot
            // is the one asked for.
            NoclipPlugin { enabled: view_override().is_none() && config().replay.is_none() },
        ))
        .init_state::<AppState>()
        .configure_sets(Update, (Step::Load, Step::Window, Step::Act, Step::Terrain, Step::Show).chain())
        .configure_sets(Update, (Step::Window, Step::Act, Step::Show).run_if(playing.clone()))
        // Resources.
        .insert_resource(ClearColor(SKY))
        .insert_resource(cave::DayFog(fog(config().view_distance)))
        .insert_resource(draw::DrawMode::from_config())
        // ATLAS_DEBUG: start with the F1 page open (screenshot runs).
        .insert_resource(Menus { open: config().debug.then_some(KeyCode::F1) })
        .init_resource::<DirtyChunks>()
        .init_resource::<Culling>()
        .init_resource::<crate::visibility::probe::Probe>()
        .init_resource::<SaveStatus>()
        .init_resource::<Saving>()
        .init_resource::<EditStore>()
        .init_resource::<WindowMove>()
        .init_resource::<LeftChunks>()
        .init_resource::<FarPatch>()
        .init_resource::<BuildMaterial>()
        .init_resource::<SaveSlot>()
        .init_resource::<cave::Underground>()
        .add_systems(Startup, (setup, cave::spawn_lantern, spawn_brush, draw::read_features, draw::lines_everywhere, crate::render::light::no_light_pass))
        // The player's keys as the game's own (`settings/keys.rs`).
        .add_systems(PreUpdate, crate::settings::keys::translate.before(bevy::input::InputSystems))
        // The frame's steps.
        .add_systems(Update, toggle_menus)
        .add_systems(Update, finish_loading.in_set(Step::Load).run_if(in_state(AppState::Loading)))
        .add_systems(Update, (follow_camera_with_window, keep_left_chunks).chain().in_set(Step::Window))
        .add_systems(Update, (edit, show_brush, pick_material, place_torch, toggle_culling, crate::visibility::probe::probe_keys, draw::cycle_draw_mode, save_on_key, finish_saves, load_on_key).chain().in_set(Step::Act))
        .add_systems(
            Update,
            (
                remesh_dirty_chunks.run_if(playing.clone()),
                // Streams from the start-up build on (`TerrainLod::start_all`).
                stream_terrain.run_if(resource_exists::<TerrainLod>),
                // It says what to build from the start.
                cull_terrain.run_if(resource_exists::<TerrainLod>),
                track_visited.run_if(playing.clone()),
            )
                .chain()
                .in_set(Step::Terrain),
        )
        .add_systems(
            Update,
            (
                hud,
                cave::cave_light.after(hud),
                climate::follow_climate.run_if(resource_exists::<climate::ClimateMap>),
                draw::apply_draw_mode.run_if(resource_exists::<TerrainLod>),
                (crate::visibility::probe::show_probe, crate::visibility::probe::aim_probe).chain(),
            )
                .in_set(Step::Show),
        )
        .add_systems(Last, save_on_exit.run_if(playing.clone()));
        // Scripted runs.
        if let Some(v) = fly_velocity() {
            app.insert_resource(Fly { velocity: v, worst: 0.0, frames: 0, slow: 0 })
                .add_systems(Update, fly.before(follow_camera_with_window).in_set(Step::Window));
        }
        if crate::dev::replay::track().is_some() {
            app.add_systems(Update, crate::dev::replay::replay_camera.before(follow_camera_with_window).in_set(Step::Window).run_if(playing.clone()));
        }
        if let Some(script) = scripted_keys() {
            app.insert_resource(script)
                .add_systems(PreUpdate, press_scripted_keys.after(bevy::input::InputSystems).run_if(playing.clone()));
        }
        if config().chunk_log.is_some() {
            use crate::terrain::stream::log::log_chunks;
            app.add_systems(Update, log_chunks.after(cull_terrain).in_set(Step::Terrain).run_if(playing.clone()));
        }
        if config().fps_cap.is_some() {
            app.add_systems(Last, crate::dev::cap_frame_rate);
        }
        // Frame log and recording (ATLAS_FRAME_LOG, ATLAS_RECORD, F8).
        {
            use crate::dev::record::{record_frames, stop_on_exit, toggle_recording, FrameLog, Recorder};
            if let Some(log) = config().frame_log.as_deref().and_then(FrameLog::create) {
                app.insert_resource(log);
            }
            app.insert_resource(Recorder::from_config())
                .add_systems(First, record_frames.after(bevy::time::TimeSystems))
                .add_systems(Update, toggle_recording)
                .add_systems(Last, stop_on_exit);
        }
        if let Some(path) = config().screenshot.clone() {
            app.insert_resource(ScreenshotAfter { path, frames: 0, taken: None, saved: Default::default() })
                .add_systems(Update, screenshot_and_exit.in_set(Step::Show));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use atlas_world::lod::NodeKey;
    use crate::settings::options::VIEW_KM;

    #[test]
    fn the_fog_ends_inside_the_view_and_the_far_plane_takes_in_all_of_it() {
        let top = NodeKey { level: LEVELS - 1, index: IVec3::ZERO };
        let diagonal = top.width() * 3f32.sqrt();
        for tenth in (VIEW_KM.0 * 10.0) as u32..=(VIEW_KM.1 * 10.0) as u32 {
            let view = tenth as f32 * 100.0;
            let (_, start, end) = fog(view);
            assert!(start == 260.0 && end == view - 200.0 && end > start, "{view}: fog {start} to {end}");
            // A chunk is in view if its nearest point is: its farthest is a diagonal more.
            assert!(FAR > view + diagonal, "{view}: the far plane {FAR} is within {}", view + diagonal);
        }
    }
}
