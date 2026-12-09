//! The game: every plugin, resource and system put together.
//!
//! The demo app: a generated world, meshed per chunk, with editing.
//!
//! Controls (aim with the mouse cursor, or the crosshair while the mouse is
//! locked):
//! - **E**: dig, **R**: build stone. Hold the key: the brush works
//!   continuously, a little every frame.
//! - Fly with the noclip camera (`camera.rs`): WASD, Space up, Ctrl down,
//!   Shift fast, the wheel the speed; click to look with the mouse.
//!
//! `ATLAS_SCREENSHOT=out.png` saves a screenshot after a few seconds and
//! exits (after `ATLAS_SCREENSHOT_SECS`, default 6);
//! `ATLAS_VIEW=x,y,z,fx,fy,fz` sets the camera position and focus;
//! `ATLAS_DIG=x,y,z,r;...` digs spheres into the world before it
//! starts, to look at exposed ground.
//!
//! The window (the editable box) follows the camera's focus
//! ([`LodWindow::follow`]): when it moves, the edits stay in the
//! [`EditStore`], and the new window is generated with them laid back over
//! it.

use crate::dev::Fly;
use crate::dev::ScreenshotAfter;
use crate::dev::day_cycle;
use crate::dev::fly;
use crate::dev::fly_velocity;
use crate::dev::press_scripted_keys;
use crate::dev::screenshot_and_exit;
use crate::dev::scripted_keys;
use crate::dev::toggle_culling;
use crate::dev::view_override;
use crate::dev::weather;
use crate::loading::finish_loading;
use crate::loading::setup;
use crate::loading::world_ready;
use crate::persist::SaveSlot;
use crate::persist::SaveStatus;
use crate::persist::load_on_key;
use crate::persist::save_on_exit;
use crate::persist::save_on_key;
use crate::persist::track_visited;
use crate::play::cursor::FarPatch;
use crate::play::tools::BuildMaterial;
use crate::play::tools::edit;
use crate::play::tools::pick_material;
use crate::play::tools::place_torch;
use crate::play::tools::show_brush;
use crate::play::tools::spawn_brush;
use crate::terrain::window::DirtyChunks;
use crate::terrain::window::WindowMove;
use crate::terrain::window::follow_camera_with_window;
use crate::terrain::window::remesh_dirty_chunks;
use crate::ui::Menus;
use crate::ui::hud;
use crate::ui::toggle_menus;

use bevy::{
    pbr::MaterialPlugin,
    prelude::*,
};

use atlas_world::edits::EditStore;
use crate::{render::{
        terrain::material::TerrainMaterial,
        sky::dome::{follow_camera, SkyMaterial},
    }, play::camera::NoclipPlugin, terrain::stream::{cull_terrain, stream_terrain, TerrainLod}};

/// Direction towards the sun.
pub(crate) const SUN: Vec3 = Vec3::new(-0.55, 0.62, 0.55);

/// Distance fog: colour, start, end. It ends inside the LOD view distance (`lod::VIEW`), so nothing pops at the
/// horizon.
pub(crate) const FOG: (Color, f32, f32) = (Color::srgb(0.62, 0.77, 0.94), 260.0, 3200.0);

/// The camera's far plane: beyond the fog and the sky dome.
pub(crate) const FAR: f32 = 12_000.0;

pub struct AtlasPlugin;

impl Plugin for AtlasPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            MaterialPlugin::<TerrainMaterial>::default(),
            MaterialPlugin::<SkyMaterial>::default(),
            MaterialPlugin::<crate::render::foliage::trees::TreeMaterial>::default(),
            MaterialPlugin::<crate::render::foliage::impostors::CardMaterial>::default(),
            MaterialPlugin::<crate::render::sky::weather::PrecipMaterial> { prepass_enabled: false, shadows_enabled: false, ..default() },
            MaterialPlugin::<crate::render::sky::fireflies::FireflyMaterial> { prepass_enabled: false, shadows_enabled: false, ..default() },
            crate::render::light::torches::TorchPlugin,
            // A scripted view (ATLAS_VIEW) ignores input, so the shot
            // is the one asked for.
            NoclipPlugin { enabled: view_override().is_none() },
        ))
        .insert_resource(ClearColor(Color::srgb(0.56, 0.74, 0.93)))
        .init_resource::<DirtyChunks>()
        .init_resource::<SaveStatus>()
        // ATLAS_DEBUG: start with the F1 page open (screenshot runs).
        .insert_resource(Menus { open: std::env::var("ATLAS_DEBUG").is_ok().then_some(KeyCode::F1) })
        .add_systems(Update, toggle_menus)
        .add_systems(Update, crate::render::terrain::climate::follow_climate.run_if(world_ready).run_if(resource_exists::<crate::render::terrain::climate::ClimateMap>))
        .init_resource::<EditStore>()
        .init_resource::<WindowMove>()
        .init_resource::<FarPatch>()
        .init_resource::<BuildMaterial>()
        .init_resource::<SaveSlot>()
        .add_systems(Last, save_on_exit.run_if(world_ready))
        .insert_resource(crate::render::light::cave::DayFog(FOG, 1.0))
        .insert_resource(day_cycle())
        .insert_resource(weather())
        .init_resource::<crate::render::light::cave::Underground>()
        .add_systems(Startup, (setup, crate::render::light::cave::spawn_lantern, spawn_brush))
        .add_systems(Update, crate::render::light::cave::cave_light.after(hud).after(crate::render::sky::daylight::run_day).run_if(world_ready))
        .add_systems(Update, crate::render::sky::daylight::run_day.after(crate::render::sky::weather::run_weather).run_if(world_ready))
        .add_systems(Update, crate::render::sky::weather::run_weather.run_if(world_ready))
        .add_systems(Startup, crate::render::sky::weather::spawn_precip)
        .init_resource::<crate::render::sky::fireflies::Swarm>()
        .add_systems(Startup, crate::render::sky::fireflies::spawn_fireflies)
        .add_systems(Update, crate::render::sky::fireflies::run_fireflies.after(crate::render::sky::weather::run_weather).run_if(world_ready))
        .add_systems(Startup, crate::play::animals::setup_herd)
        .add_systems(Update, (crate::play::animals::spawn_animals, crate::play::animals::move_animals).chain().run_if(world_ready))
        .add_systems(Update, finish_loading.before(follow_camera_with_window))
        // Streams from the start-up build on (`TerrainLod::start_all`).
        .add_systems(Update, stream_terrain.after(remesh_dirty_chunks).before(cull_terrain).run_if(resource_exists::<TerrainLod>))
        .add_systems(
            PostUpdate,
            follow_camera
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
                toggle_culling,
                save_on_key,
                load_on_key,
                remesh_dirty_chunks,
                cull_terrain,
                track_visited,
                hud,
            )
                .chain()
                .run_if(world_ready),
        );
        if let Some(v) = fly_velocity() {
            app.insert_resource(Fly { velocity: v, worst: 0.0, frames: 0, slow: 0 })
                .add_systems(Update, fly.before(follow_camera_with_window).run_if(world_ready));
        }
        if let Some(script) = scripted_keys() {
            app.insert_resource(script)
                .add_systems(PreUpdate, press_scripted_keys.after(bevy::input::InputSystem).run_if(world_ready));
        }
        if let Ok(path) = std::env::var("ATLAS_SCREENSHOT") {
            app.insert_resource(ScreenshotAfter { path, frames: 0, taken: None, saved: Default::default() })
                .add_systems(Update, screenshot_and_exit.run_if(world_ready));
        }
    }
}
