use bevy::{
    dev_tools::fps_overlay::{FpsOverlayConfig, FpsOverlayPlugin},
    prelude::*,
    window::PresentMode,
};
use bevy_panorbit_camera::PanOrbitCameraPlugin;
use bevy_verse::voxel_terrain::{demo::VoxelWorldPlugin, isosurface::IsosurfacePlugin};

/// mimalloc instead of the system allocator: it keeps freed memory for reuse,
/// so a chunk's new mesh lands on pages that are already mapped.
///
/// Not with `--features dev`: Bevy is then a separate dylib built against the
/// system allocator, and memory allocated on one side and freed on the other
/// aborts with `free(): invalid size`.
#[cfg(not(feature = "dev"))]
#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

#[cfg(feature = "profile")]
mod profile;
#[cfg(target_os = "linux")]
mod workspace;

/// Logging; with `--features profile`, also the slow-update layer.
fn log_plugin() -> bevy::log::LogPlugin {
    #[cfg(feature = "profile")]
    return bevy::log::LogPlugin { custom_layer: profile::layer, ..default() };
    #[cfg(not(feature = "profile"))]
    bevy::log::LogPlugin::default()
}

fn main() {
    // BEVY_VERSE_NOVSYNC: present without waiting for the display, so the
    // FPS counter measures the frame's cost even when the compositor holds
    // frames back (a blanked or hidden screen).
    let present_mode = if std::env::var("BEVY_VERSE_NOVSYNC").is_ok() { PresentMode::AutoNoVsync } else { PresentMode::AutoVsync };
    let mut app = App::new();
    app.add_plugins((
            DefaultPlugins
                .set(WindowPlugin {
                    primary_window: Some(Window { present_mode, ..default() }),
                    ..default()
                })
                .set(log_plugin()),
            IsosurfacePlugin,
            VoxelWorldPlugin,
            FpsOverlayPlugin {
                config: FpsOverlayConfig {
                    text_config: TextFont { font_size: 18.0, ..default() },
                    text_color: Color::srgb(0.0, 1.0, 0.0),
                    enabled: true,
                    ..default()
                },
            },
            PanOrbitCameraPlugin,
        ));
    #[cfg(target_os = "linux")]
    app.add_plugins(workspace::WorkspacePlugin);
    // BEVY_VERSE_GPU_TIMES: time each render pass on the GPU (screenshot
    // runs log the times at the shot). After the render plugin.
    if std::env::var("BEVY_VERSE_GPU_TIMES").is_ok() {
        app.add_plugins(bevy::render::diagnostic::RenderDiagnosticsPlugin);
    }
    app.run();
}
