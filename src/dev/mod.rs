//! Scripted runs for checking the game without a person at it: screenshots,
//! fixed views, scripted keys, glides, digs before the start (`ATLAS_*`).

use crate::loading::WorldReady;
use crate::play::tools::DIGITS;
use crate::render::MainCamera;

use bevy::prelude::*;

pub mod config;
#[cfg(feature = "profile")]
pub mod profile;

use config::config;

use crate::terrain::stream::TerrainLod;

#[derive(Resource)]
pub(crate) struct ScreenshotAfter {
    pub(crate) path: String,
    pub(crate) frames: u32,
    pub(crate) taken: Option<u32>,
    /// Screenshots written so far: the app exits once all are (a fixed
    /// count of frames could end it before a capture had come back).
    pub(crate) saved: std::sync::Arc<std::sync::atomic::AtomicU32>,
}

/// Lets the world settle for a few seconds, saves one screenshot, exits.
///
/// With `ATLAS_FRAMES=n`, saves `n` consecutive frames instead
/// (`path` with `_000`, `_001`, ... before the extension), to look for
/// flicker and stepping; with `ATLAS_MOVE=dx,dy,dz,fx,fy,fz` the
/// camera and its focus move that much per frame meanwhile (with
/// `ATLAS_VIEW`, which keeps the mouse out of it).
#[allow(clippy::too_many_arguments)]
pub(crate) fn screenshot_and_exit(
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
    let count = config().frames;
    shot.frames += 1;
    match shot.taken {
        None if time.elapsed_secs() - ready.at > shot_delay() && shot.frames > 30 => {
            shot.taken = Some(shot.frames);
            // The frame time when the shot is taken (smoothed), for
            // comparing settings in a scripted run.
            use bevy::diagnostic::FrameTimeDiagnosticsPlugin;
            if let Some(ms) = diagnostics.get(&FrameTimeDiagnosticsPlugin::FRAME_TIME).and_then(|d| d.average()) {
                info!("frame time at the shot: {ms:.2} ms (average of the last {} frames)", diagnostics.get(&FrameTimeDiagnosticsPlugin::FRAME_TIME).map_or(0, |d| d.history_len()));
                // With ATLAS_GPU_TIMES, each render pass's times.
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

/// `ATLAS_FLY=vx,vz[,vy]`: the camera and its focus glide at this
/// speed (units per second), to watch the window follow (`vy` climbs, so it
/// changes height bands); frame times are logged.
#[derive(Resource)]
pub(crate) struct Fly {
    pub(crate) velocity: Vec3,
    pub(crate) worst: f32,
    pub(crate) frames: u32,
    pub(crate) slow: u32,
}

/// `ATLAS_FRAME_LOG`'s file: one line per frame from the start.
#[derive(Resource)]
pub(crate) struct FrameLog {
    out: std::io::BufWriter<std::fs::File>,
    frame: u64,
}

impl FrameLog {
    pub(crate) fn create(path: &std::path::Path) -> Option<Self> {
        let file = std::fs::File::create(path).map_err(|e| warn!("frame log {}: {e}", path.display())).ok()?;
        let mut out = std::io::BufWriter::new(file);
        use std::io::Write;
        writeln!(
            out,
            "frame,t_s,frame_ms,building,playing,installed,installed_tris,retired,despawned,window_moved,queue,cull_changes,select_ms,install_ms,queue_ms,swap_ms,window_ms,top_systems,gpu_passes"
        )
        .ok()?;
        Some(FrameLog { out, frame: 0 })
    }
}

/// Writes the frame that just ended, at the start of the next (`First`,
/// after the clock): its real duration (not `Time`'s, which caps at
/// 250 ms), the builds in flight, whether the world was playing, the
/// streaming work it did ([`StreamStats`](crate::terrain::stream::StreamStats),
/// taken), and with `--features profile` its slowest systems.
pub(crate) fn log_frames(
    time: Res<Time<Real>>,
    mut log: ResMut<FrameLog>,
    lod: Option<ResMut<crate::terrain::stream::TerrainLod>>,
    state: Res<State<crate::app::AppState>>,
    diagnostics: Res<bevy::diagnostic::DiagnosticsStore>,
) {
    use std::io::Write;
    log.frame += 1;
    if log.frame == 1 {
        return;
    }
    let frame = log.frame - 1;
    let (building, s) = match lod {
        Some(mut lod) => (lod.building(), std::mem::take(&mut lod.stats)),
        None => (0, Default::default()),
    };
    let playing = *state.get() == crate::app::AppState::Playing;
    #[cfg(feature = "profile")]
    let top = crate::dev::profile::last_top();
    #[cfg(not(feature = "profile"))]
    let top = String::new();
    // With ATLAS_GPU_TIMES: the slowest render passes' latest GPU times
    // (they arrive a few frames late).
    let mut passes: Vec<(&str, f64)> = diagnostics
        .iter()
        .filter(|d| d.path().as_str().starts_with("render/") && d.path().as_str().ends_with("elapsed_gpu"))
        .filter_map(|d| Some((d.path().as_str().trim_start_matches("render/").trim_end_matches("/elapsed_gpu"), d.value()?)))
        .collect();
    passes.sort_by(|a, b| b.1.total_cmp(&a.1));
    let total: f64 = passes.iter().map(|p| p.1).sum();
    let gpu = if passes.is_empty() { String::new() } else { format!("{total:.2} total; ") + &passes.iter().take(4).map(|(p, v)| format!("{v:.2} {p}")).collect::<Vec<_>>().join("; ") };
    let line = format!(
        "{frame},{:.4},{:.3},{building},{},{},{},{},{},{},{},{},{:.3},{:.3},{:.3},{:.3},{:.3},\"{top}\",\"{gpu}\"",
        time.elapsed_secs_f64() - time.delta_secs_f64(),
        time.delta_secs_f64() * 1000.0,
        playing as u8,
        s.installed,
        s.installed_triangles,
        s.retired,
        s.despawned,
        s.window_moved as u8,
        s.queue,
        s.cull_changes,
        s.select_ms,
        s.install_ms,
        s.queue_ms,
        s.swap_ms,
        s.window_ms,
    );
    let _ = writeln!(log.out, "{line}");
    if frame.is_multiple_of(60) {
        let _ = log.out.flush();
    }
}

/// Whether `ATLAS_EXP` holds `flag`.
pub fn exp(flag: &str) -> bool {
    config().exp.iter().any(|f| f == flag)
}

/// `ATLAS_FPS_CAP`: sleeps out the rest of a frame's share of a second.
pub(crate) fn cap_frame_rate(mut last: Local<Option<std::time::Instant>>) {
    let Some(cap) = config().fps_cap else { return };
    let period = std::time::Duration::from_secs_f32(1.0 / cap);
    if let Some(t) = *last {
        let target = t + period;
        let now = std::time::Instant::now();
        if target > now {
            std::thread::sleep(target - now);
        }
        // Late frames don't bank time for later ones.
        *last = Some(target.max(now));
    } else {
        *last = Some(std::time::Instant::now());
    }
}

/// Without a frame log, the streaming stats are dropped each frame.
pub(crate) fn drop_stream_stats(lod: Option<ResMut<crate::terrain::stream::TerrainLod>>) {
    if let Some(mut lod) = lod {
        lod.stats = Default::default();
    }
}

pub(crate) fn fly_velocity() -> Option<Vec3> {
    config().fly
}

pub(crate) fn fly(time: Res<Time>, mut state: ResMut<Fly>, mut camera: Query<&mut Transform, MainCamera>) {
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
    if let Ok(mut t) = camera.single_mut() {
        t.translation += step;
    }
}

/// Camera and focus motion per captured frame: `ATLAS_MOVE`.
pub(crate) fn move_per_frame() -> Option<(Vec3, Vec3)> {
    config().move_per_frame
}

/// Seconds before the screenshot: `ATLAS_SCREENSHOT_SECS`, default 6.
pub(crate) fn shot_delay() -> f32 {
    config().screenshot_secs
}

/// The clock: from [`sky::daylight::START`](crate::render::sky::daylight::START)
/// or `ATLAS_TIME` (0 sunrise, 0.25 noon, 0.5 sunset, 0.75 midnight);
/// still in screenshot runs, so they compare.
pub(crate) fn day_cycle() -> crate::render::sky::daylight::DayCycle {
    use crate::render::sky::daylight::{DayCycle, START};
    DayCycle::new(config().time.unwrap_or(START), !config().scripted())
}

/// The weather: `ATLAS_WEATHER=rain` (or a strength 0..1) holds it,
/// `clearing` starts with a shower ending, `storm` with a downpour and
/// lightning;
/// screenshot runs hold it clear; otherwise spells come and go.
pub(crate) fn weather() -> crate::render::sky::weather::Weather {
    use crate::render::sky::weather::Weather;
    let asked = config().weather.as_deref();
    if asked == Some("storm") {
        // Pouring, with lightning (the spells go on, so nothing is held).
        let mut w = Weather::new(None);
        w.rain = 1.0;
        w.target = 1.0;
        return w;
    }
    if asked == Some("clearing") {
        // A shower just clearing (rainbow by day), then the spells as usual.
        let mut w = Weather::new(None);
        w.rain = 0.3;
        return w;
    }
    let held = match asked {
        Some("rain") => Some(1.0),
        Some("clear") => Some(0.0),
        Some(v) => v.parse().ok(),
        None => config().scripted().then_some(0.0),
    };
    Weather::new(held)
}

/// The camera from `ATLAS_VIEW`, if set: position and focus.
pub(crate) fn view_override() -> Option<(Vec3, Vec3)> {
    config().view
}

/// Scripted key presses, from `ATLAS_PRESS`: `key@seconds` (pressed
/// for one frame) or `key@from-to` (held), separated by `,` (keys F5, F6,
/// F9, G, T, V, Tab, W, A, S, D, Space, Shift): for testing saves, loads
/// and the character without a keyboard.
#[derive(Resource)]
pub(crate) struct ScriptedKeys {
    /// Key, start, end (`None`: one frame).
    pub(crate) script: Vec<(KeyCode, f32, Option<f32>)>,
    /// Pressed for one frame last frame: released now.
    pub(crate) tapped: Vec<KeyCode>,
}

pub(crate) fn scripted_keys() -> Option<ScriptedKeys> {
    let v = config().press.as_deref()?;
    let script = v
        .split(',')
        .filter_map(|k| {
            let (name, at) = k.split_once('@')?;
            let code = match name.trim() {
                "F1" => KeyCode::F1,
                "F5" => KeyCode::F5,
                "F6" => KeyCode::F6,
                "F9" => KeyCode::F9,
                "C" => KeyCode::KeyC,
                "E" => KeyCode::KeyE,
                "R" => KeyCode::KeyR,
                "Q" => KeyCode::KeyQ,
                "N" => KeyCode::KeyN,
                "M" => KeyCode::KeyM,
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
pub(crate) fn press_scripted_keys(time: Res<Time>, ready: Res<WorldReady>, mut script: ResMut<ScriptedKeys>, mut keys: ResMut<ButtonInput<KeyCode>>) {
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

/// Spheres to dig before starting, from `ATLAS_DIG`: `x,y,z,r` each,
/// separated by `;`.
pub(crate) fn dig_override() -> Vec<(Vec3, f32)> {
    config().dig.clone()
}

/// C: culling hidden terrain on or off (`docs/culling.md`), to compare.
pub(crate) fn toggle_culling(keys: Res<ButtonInput<KeyCode>>, mut lod: ResMut<TerrainLod>) {
    if keys.just_pressed(KeyCode::KeyC) {
        let on = !lod.culling;
        lod.set_culling(on);
        let c = lod.cull_stats;
        info!("culling {}: last pass hid {} nodes ({} k of {} k triangles) in {} µs", if lod.culling { "on" } else { "off" }, c.hidden, c.hidden_triangles / 1000, c.triangles / 1000, c.micros);
    }
}
