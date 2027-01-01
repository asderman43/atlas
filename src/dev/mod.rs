//! Scripted runs for checking the game without a person at it: screenshots,
//! fixed views, scripted keys, glides, digs before the start (`ATLAS_*`).

use crate::loading::WorldReady;
use crate::play::tools::DIGITS;
use crate::render::MainCamera;

use bevy::prelude::*;

pub mod config;
pub mod console;
pub mod record;
pub mod replay;

/// Times the rest of the enclosing block as a span named `$name` (with
/// optional `tracing` fields), for Tracy and the profile layer
/// (`docs/guides/perf-tooling.md`). Compiles to nothing without `profile` or
/// `tracy`, so fields must not be the only use of a value.
macro_rules! span {
    ($name:literal $(, $($field:tt)*)?) => {
        #[cfg(any(feature = "profile", feature = "tracy"))]
        let _span = bevy::log::info_span!($name $(, $($field)*)?).entered();
    };
}
pub(crate) use span;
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
    mut exit: MessageWriter<AppExit>,
    diagnostics: Res<bevy::diagnostic::DiagnosticsStore>,
    lod: Res<TerrainLod>,
    culling: Res<crate::visibility::Culling>,
    seen: Query<&bevy::camera::visibility::VisibleEntities, MainCamera>,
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
                let mut passes: Vec<(String, f64, f64)> = diagnostics.iter().filter(|d| d.path().as_str().starts_with("render/")).filter_map(|d| Some((d.path().as_str().to_string(), d.average()?, d.values().copied().fold(f64::MAX, f64::min)))).collect();
                passes.sort_by(|a, b| b.1.total_cmp(&a.1));
                for (path, v, least) in passes.iter().filter(|(p, _, _)| p.ends_with("elapsed_gpu") || p.ends_with("elapsed_cpu")) {
                    // The least is what it takes with nothing else on the card.
                    info!("  {path}: {v:.3} ms, least {least:.3}");
                }
                for level in 0..atlas_world::lod::LEVELS {
                    let (mut nodes, mut hidden, mut triangles) = (0, 0, [0; 2]);
                    for (key, parts) in lod.shown_parts().filter(|(k, _)| k.level == level) {
                        nodes += 1;
                        hidden += culling.hides(key) as usize;
                        parts.iter().for_each(|p| triangles[(p.tree || p.grass) as usize] += p.triangles);
                    }
                    if nodes > 0 {
                        info!("census L{level}: {nodes} chunks, {hidden} hidden, {} k ground triangles, {} k tree triangles", triangles[0] / 1000, triangles[1] / 1000);
                    }
                }
                let [trees, hidden] = lod.tree_counts(&culling);
                let [(meshes, ground, size), (_, foliage, bytes)] = lod.mesh_bytes();
                info!("ground: {} k triangles in {meshes} meshes, {:.1} MB", ground / 1000, size as f32 / 1e6);
                info!("trees: {} k triangles in {} meshes, {:.1} MB; {} k in {} of them hidden; grass {} k, {:.1} MB", trees.1 / 1000, trees.0, trees.2 as f32 / 1e6, hidden.1 / 1000, hidden.0, (foliage - trees.1) / 1000, (bytes - trees.2) as f32 / 1e6);
                let c = culling.stats;
                info!(
                    "culling: {} k of {} k triangles hidden; {} chunks; {} lines, {} us",
                    c.hidden_triangles / 1000,
                    c.triangles / 1000,
                    c.hidden,
                    c.lines,
                    c.micros
                );
                info!("sight: {} out of sight and not in memory; {} KB kept of all chunks; a pass takes {} us", lod.beyond_count(), c.meta / 1024, c.pass);
                // What the camera draws: terrain parts in its frustum, not culled.
                let seen: bevy::platform::collections::HashSet<Entity> = seen.single().map(|v| v.iter(std::any::TypeId::of::<Mesh3d>()).copied().collect()).unwrap_or_default();
                let drawn: usize = lod.drawn_parts().filter(|p| !p.3 && seen.contains(&p.1)).map(|p| p.2).sum();
                let parts = lod.drawn_parts().filter(|p| !p.3).count();
                info!("camera draws {} k terrain triangles; {parts} terrain parts drawn", drawn / 1000);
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
        commands.spawn(Screenshot::primary_window()).observe(move |captured: On<bevy::render::view::screenshot::ScreenshotCaptured>| {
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

/// The camera from `ATLAS_VIEW`, if set: position and focus.
pub(crate) fn view_override() -> Option<(Vec3, Vec3)> {
    config().view
}

/// Scripted key presses, from `ATLAS_PRESS`: `key@seconds` (pressed
/// for one frame) or `key@from-to` (held), separated by `,` (keys F1, F5,
/// F6, F7, F8, F9, C, E, R, Q, W, A, S, D, Space, Shift, 1-8): for testing
/// saves, loads and tools without a keyboard. A replay's keys join them.
#[derive(Resource)]
pub(crate) struct ScriptedKeys {
    /// Key, start, end (`None`: one frame).
    pub(crate) script: Vec<(KeyCode, f32, Option<f32>)>,
    /// Pressed for one frame last frame: released now.
    pub(crate) tapped: Vec<KeyCode>,
}

pub(crate) fn scripted_keys() -> Option<ScriptedKeys> {
    let mut script: Vec<(KeyCode, f32, Option<f32>)> = config()
        .press
        .as_deref()
        .unwrap_or("")
        .split(',')
        .filter_map(|k| {
            let (name, at) = k.split_once('@')?;
            let code = key_code(name.trim())?;
            let (from, to) = match at.split_once('-') {
                Some((a, b)) => (a.trim().parse().ok()?, Some(b.trim().parse().ok()?)),
                None => (at.trim().parse().ok()?, None),
            };
            Some((code, from, to))
        })
        .collect();
    // A replay's keys join the script.
    script.extend(replay::keys());
    (!script.is_empty() || config().press.is_some()).then_some(ScriptedKeys { script, tapped: Vec::new() })
}

/// A key by the name `ATLAS_PRESS` uses, or the recorder writes (Bevy's
/// name less `Key`: `E`, `Digit3`, `ShiftLeft`).
pub(crate) fn key_code(name: &str) -> Option<KeyCode> {
    Some(match name {
        "F1" => KeyCode::F1,
        "F3" => KeyCode::F3,
        "F4" => KeyCode::F4,
        "F5" => KeyCode::F5,
        "F6" => KeyCode::F6,
        "F7" => KeyCode::F7,
        "F8" => KeyCode::F8,
        "F9" => KeyCode::F9,
        "C" => KeyCode::KeyC,
        "E" => KeyCode::KeyE,
        "R" => KeyCode::KeyR,
        "Q" => KeyCode::KeyQ,
        "W" => KeyCode::KeyW,
        "A" => KeyCode::KeyA,
        "S" => KeyCode::KeyS,
        "D" => KeyCode::KeyD,
        "Space" => KeyCode::Space,
        "Shift" | "ShiftLeft" => KeyCode::ShiftLeft,
        d if d.len() == 1 && ("1"..="8").contains(&d) => DIGITS[d.parse::<usize>().ok()? - 1],
        d if d.len() == 6 && d.starts_with("Digit") && ("1"..="8").contains(&&d[5..]) => DIGITS[d[5..].parse::<usize>().ok()? - 1],
        _ => return None,
    })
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
pub(crate) fn toggle_culling(keys: Res<ButtonInput<KeyCode>>, mut culling: ResMut<crate::visibility::Culling>) {
    if keys.just_pressed(KeyCode::KeyC) {
        let on = !culling.on;
        culling.on = on;
        let c = culling.stats;
        info!("culling {}: last frame hid {} chunks ({} k of {} k triangles) in {} µs", if culling.on { "on" } else { "off" }, c.hidden, c.hidden_triangles / 1000, c.triangles / 1000, c.micros);
    }
}
