use bevy::{
    dev_tools::fps_overlay::{FpsOverlayConfig, FpsOverlayPlugin},
    prelude::*,
    window::{PresentMode, WindowResolution},
};
use atlas::{app::AtlasPlugin, dev::config::config};

/// mimalloc instead of the system allocator: it keeps freed memory for reuse,
/// so a chunk's new mesh lands on pages that are already mapped.
///
/// Not with `--features dev`: Bevy is then a separate dylib built against the
/// system allocator, and memory allocated on one side and freed on the other
/// aborts with `free(): invalid size`.
///
/// `--features perf` counts every call (recordings' allocation columns);
/// `--features tracy_memory` reports every one to Tracy (wrapping mimalloc,
/// not Bevy's `trace_tracy_memory`, which swaps in the system allocator).
#[cfg(not(any(feature = "dev", feature = "perf", feature = "tracy_memory")))]
#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;
#[cfg(all(not(feature = "dev"), feature = "perf", not(feature = "tracy_memory")))]
#[global_allocator]
static GLOBAL: atlas_perf::alloc::Counting<mimalloc::MiMalloc> = atlas_perf::alloc::Counting(mimalloc::MiMalloc);
#[cfg(all(not(feature = "dev"), feature = "tracy_memory", not(feature = "perf")))]
#[global_allocator]
static GLOBAL: tracy_client::ProfiledAllocator<mimalloc::MiMalloc> = tracy_client::ProfiledAllocator::new(mimalloc::MiMalloc, 0);
#[cfg(all(not(feature = "dev"), feature = "tracy_memory", feature = "perf"))]
#[global_allocator]
static GLOBAL: tracy_client::ProfiledAllocator<atlas_perf::alloc::Counting<mimalloc::MiMalloc>> =
    tracy_client::ProfiledAllocator::new(atlas_perf::alloc::Counting(mimalloc::MiMalloc), 0);


/// Logging; with `--features profile`, also the slow-update layer.
fn log_plugin() -> bevy::log::LogPlugin {
    #[cfg(feature = "profile")]
    return bevy::log::LogPlugin { custom_layer: atlas::dev::profile::layer, ..default() };
    #[cfg(not(feature = "profile"))]
    bevy::log::LogPlugin::default()
}

/// Bevy's thread pools, sized for streaming. By default async compute (where
/// every node build, the window move and the culling run) gets a quarter of
/// the threads, at most 4, and the compute pool (the frame's systems, edit
/// remeshes) the rest, mostly idle. Here async compute takes 60% (10 of 16),
/// IO (asset loading only) at most 2, and compute what is left (4 of 16).
/// `ATLAS_DEFAULT_POOLS` keeps Bevy's, to compare.
fn task_pools() -> TaskPoolOptions {
    if config().default_pools {
        return TaskPoolOptions::default();
    }
    use bevy::app::TaskPoolThreadAssignmentPolicy as Policy;
    let policy = |min_threads, max_threads, percent| Policy { min_threads, max_threads, percent, on_thread_spawn: None, on_thread_destroy: None };
    TaskPoolOptions {
        io: policy(1, 2, 0.1),
        async_compute: match config().async_threads {
            Some(n) => policy(n, n, 1.0),
            None => policy(1, usize::MAX, 0.6),
        },
        compute: policy(2, usize::MAX, 1.0),
        ..default()
    }
}

/// Where the assets are. Bevy looks under `BEVY_ASSET_ROOT`, else
/// `CARGO_MANIFEST_DIR` (set by `cargo run`), else the binary's folder: a
/// binary started directly (`target/release/atlas`, a benchmark's copy)
/// would find no shaders and draw the terrain not at all. Then this
/// repository's `assets`, as built, is used.
fn asset_path() -> String {
    let set = |k: &str| std::env::var_os(k).is_some();
    let beside = std::env::current_exe().ok().and_then(|e| e.parent().map(|d| d.join("assets").is_dir())).unwrap_or(false);
    if set("BEVY_ASSET_ROOT") || set("CARGO_MANIFEST_DIR") || beside {
        "assets".into()
    } else {
        concat!(env!("CARGO_MANIFEST_DIR"), "/assets").into()
    }
}

fn main() {
    match atlas::settings::launch(std::env::args_os().skip(1)) {
        Ok(None) => {}
        Ok(Some(text)) => return println!("{text}"),
        Err(e) => {
            eprintln!("atlas: {e}\nSee --help for every option.");
            std::process::exit(2);
        }
    }
    // ATLAS_NOVSYNC: present without waiting for the display, so the
    // FPS counter measures the frame's cost even when the compositor holds
    // frames back (a blanked or hidden screen).
    let present_mode = if config().novsync { PresentMode::AutoNoVsync } else { PresentMode::AutoVsync };
    // `--window`: the pixels asked for, whatever the screen's scale, for measuring.
    let sized = config().window.map(|[w, h]| WindowResolution::new(w as f32, h as f32).with_scale_factor_override(1.0));
    let mut app = App::new();
    app.add_plugins((
            DefaultPlugins
                .set(WindowPlugin {
                    primary_window: Some(Window {
                        present_mode,
                        decorations: sized.is_none(),
                        position: if sized.is_some() { WindowPosition::At(IVec2::ZERO) } else { WindowPosition::Automatic },
                        resolution: sized.unwrap_or_default(),
                        desired_maximum_frame_latency: config().frame_latency.and_then(std::num::NonZeroU32::new),
                        ..default()
                    }),
                    ..default()
                })
                .set(log_plugin())
                .set(TaskPoolPlugin { task_pool_options: task_pools() })
                .set(AssetPlugin { file_path: asset_path(), ..default() }),

            AtlasPlugin,
            FpsOverlayPlugin {
                config: FpsOverlayConfig {
                    text_config: TextFont { font_size: 18.0, ..default() },
                    text_color: Color::srgb(0.0, 1.0, 0.0),
                    enabled: true,
                    ..default()
                },
            },
        ));
    // ATLAS_GPU_TIMES: time each render pass on the GPU (screenshot
    // runs log the times at the shot). After the render plugin.
    if config().gpu_times {
        app.add_plugins(bevy::render::diagnostic::RenderDiagnosticsPlugin);
    }
    app.run();
}
