//! `ATLAS_REPLAY=dir`: a recording played back (`atlas_perf::replay`,
//! `docs/guides/perf-tooling.md`). The camera follows the recorded path (the
//! noclip camera is off), E and R are held as they were and the other
//! action keys pressed when they were (through [`super::ScriptedKeys`]), on
//! a fresh world whose start-up window is built where the path starts. At
//! the path's end the game exits, unless a screenshot run ends it.
//!
//! Combine with `ATLAS_RECORD` to record the replay, `ATLAS_FPS_CAP=0` and
//! `ATLAS_NOVSYNC=1` to measure it (`scripts/perf.py` does).

use std::sync::OnceLock;

use atlas_perf::replay::Track;
use bevy::prelude::*;

use super::config::config;
use super::key_code;
use crate::loading::WorldReady;
use crate::render::MainCamera;

/// Keys a replay presses for a frame. Movement keys aren't: the camera is
/// set from the path; E and R are held (`held`); F8 would start a
/// recording inside the replay.
const TAPS: [&str; 15] = ["Q", "C", "F1", "F5", "F6", "F7", "F9", "Digit1", "Digit2", "Digit3", "Digit4", "Digit5", "Digit6", "Digit7", "Digit8"];

/// The recording to play back, read once (exits with a message if it can't be).
pub(crate) fn track() -> Option<&'static Track> {
    static TRACK: OnceLock<Option<Track>> = OnceLock::new();
    TRACK
        .get_or_init(|| {
            let path = config().replay.as_ref()?;
            let file = if path.is_dir() { path.join("frames.csv") } else { path.clone() };
            let track = std::fs::read_to_string(&file).map_err(|e| e.to_string()).and_then(|text| Track::from_frames_csv(&text));
            match track {
                Ok(t) => {
                    info!("replay: {} ({:.1} s, {} poses, {} key presses, {} holds)", file.display(), t.duration(), t.poses.len(), t.taps.len(), t.holds.len());
                    Some(t)
                }
                Err(e) => {
                    error!("ATLAS_REPLAY: can't read {}: {e}", file.display());
                    std::process::exit(2);
                }
            }
        })
        .as_ref()
}

/// The camera and its focus where the path starts: the start-up window is
/// built round it.
pub(crate) fn start_view() -> Option<(Vec3, Vec3)> {
    let p = track()?.pose_at(0.0)?;
    let eye = Vec3::from(p.pos);
    Some((eye, eye + Quat::from_euler(EulerRot::YXZ, p.yaw, p.pitch, 0.0) * Vec3::NEG_Z))
}

/// The replay's keys as scripted keys: (key, from, until).
pub(crate) fn keys() -> Vec<(KeyCode, f32, Option<f32>)> {
    let Some(track) = track() else { return Vec::new() };
    let taps = track.taps.iter().filter(|(_, k)| TAPS.contains(&k.as_str())).filter_map(|(t, k)| Some((key_code(k)?, *t as f32, None)));
    // A hold lasts at least a frame past its start.
    let holds = track.holds.iter().filter_map(|(k, from, to)| Some((key_code(k)?, *from as f32, Some((*to as f32).max(*from as f32 + 0.001)))));
    taps.chain(holds).collect()
}

/// Puts the camera where the recording had it; ends the run after the path.
pub(crate) fn replay_camera(time: Res<Time>, ready: Res<WorldReady>, mut camera: Query<&mut Transform, MainCamera>, mut exit: EventWriter<AppExit>, mut done: Local<bool>) {
    let Some(track) = track() else { return };
    let now = (time.elapsed_secs() - ready.at) as f64;
    match track.pose_at(now) {
        Some(p) => {
            if let Ok(mut t) = camera.single_mut() {
                t.translation = Vec3::from(p.pos);
                t.rotation = Quat::from_euler(EulerRot::YXZ, p.yaw, p.pitch, 0.0);
            }
        }
        None if !*done => {
            *done = true;
            info!("replay finished after {:.1} s", track.duration());
            if config().screenshot.is_none() {
                exit.write(AppExit::Success);
            }
        }
        None => {}
    }
}
