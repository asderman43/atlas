use bevy::{
    core_pipeline::{Core2d, Core3d},
    dev_tools::fps_overlay::{FpsOverlayConfig, FpsOverlayPlugin, FrameTimeGraphConfig},
    ecs::schedule::{ScheduleLabel, SingleThreadedExecutor},
    prelude::*,
    render::{
        settings::{MemoryHints, WgpuSettings},
        ExtractSchedule, Render, RenderApp, RenderPlugin,
    },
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

/// Video memory taken in small blocks: wgpu's own choice, large ones, left 250 to 300 MB of
/// them empty, and was no faster (`docs/decisions/2026-12-26-bevy-0-20.md`).
fn small_blocks() -> RenderPlugin {
    let settings = WgpuSettings { memory_hints: MemoryHints::MemoryUsage, ..default() };
    RenderPlugin { render_creation: settings.into(), ..default() }
}

/// Runs each of the frame's schedules on one thread. They are hundreds of systems of a few
/// microseconds, and to hand those from thread to thread takes longer than to run them: a
/// third of the frame rate in Bevy 0.20 (`docs/decisions/2026-12-26-bevy-0-20.md`). What is
/// worth sharing out still is (`par_iter`, the pools' tasks), and drawing still runs beside
/// the game. `ATLAS_DEFAULT_POOLS` keeps Bevy's way, to compare.
fn one_thread_a_schedule(app: &mut App) {
    if config().default_pools {
        return;
    }
    fn one(app: &mut SubApp, schedule: impl ScheduleLabel) {
        app.edit_schedule(schedule, |s| {
            s.set_executor(SingleThreadedExecutor::new());
        });
    }
    let main = app.main_mut();
    one(main, First);
    one(main, PreUpdate);
    one(main, StateTransition);
    one(main, RunFixedMainLoop);
    one(main, Update);
    one(main, SpawnScene);
    one(main, PostUpdate);
    one(main, Last);
    if let Some(render) = app.get_sub_app_mut(RenderApp) {
        one(render, ExtractSchedule);
        one(render, Render);
        one(render, Core3d);
        one(render, Core2d);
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
    let sized = config().window.map(|[w, h]| WindowResolution::new(w, h).with_scale_factor_override(1.0));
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
                .set(small_blocks())
                .set(TaskPoolPlugin { task_pool_options: task_pools() })
                .set(AssetPlugin { file_path: atlas::asset_path(), ..default() }),

            AtlasPlugin,
            FpsOverlayPlugin {
                config: FpsOverlayConfig {
                    text_config: TextFont { font_size: FontSize::Px(18.0), ..default() },
                    text_color: Color::srgb(0.0, 1.0, 0.0),
                    enabled: true,
                    // The number alone: `--frame-log` and F8 have the times.
                    frame_time_graph_config: FrameTimeGraphConfig { enabled: false, ..default() },
                    ..default()
                },
            },
        ));
    // ATLAS_GPU_TIMES: time each render pass on the GPU (screenshot
    // runs log the times at the shot). After the render plugin.
    if config().gpu_times {
        app.add_plugins(bevy::render::diagnostic::RenderDiagnosticsPlugin);
    }
    one_thread_a_schedule(&mut app);
    app.run();
}
