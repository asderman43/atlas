//! Every setting of this run, read once into [`Config`].
//!
//! Where they come from (launch options, `ATLAS_*` variables, the files in
//! `data/config/`) is `src/settings/`'s to know; its table (`options.rs`) names
//! and checks them. Nothing else reads the environment: systems and builders
//! ask [`config()`]. The fields name the variable; `docs/guides/commands.md`
//! has the launch option for each.

use std::{path::PathBuf, sync::OnceLock};

use atlas_world::lod::VIEW;
use bevy::math::Vec3;

use crate::settings::{keys::Bindings, Sources, DATA};

/// The frame-rate cap unless `ATLAS_FPS_CAP` says otherwise (the user's
/// choice, 2026-12-12): headroom for the GPU in heavy views.
pub const FPS_CAP: f32 = 80.0;

/// The camera's view from bottom to top, degrees, unless `--fov` says otherwise (Bevy's default).
const FOV: f32 = 45.0;

/// How the camera answers the player (`data/config/controls.yaml`).
#[derive(Clone, Debug, Default)]
pub struct Controls {
    /// `--mouse-sensitivity`: the view turns this many times as far (1).
    pub sensitivity: f32,
    /// `--fly-speed`: units per second at the start (20).
    pub fly_speed: f32,
    /// `--fast-factor`: the fast key multiplies the speed (5).
    pub fast: f32,
}

/// How this run was asked to behave. All `None`/`false` (but the cap): a
/// normal game.
#[derive(Clone, Debug, Default)]
pub struct Config {
    /// `--data`: where saves and config are (`data`).
    pub data: PathBuf,
    pub controls: Controls,
    /// `--key-...`: what the player's keys stand for.
    pub bindings: Bindings,
    /// `--fov`: the view from bottom to top, degrees (45).
    pub fov: f32,
    /// `--texture-quality`: texels a side of each terrain texture.
    pub texture_side: usize,
    /// `--view-distance`, in world units, 1000 a kilometre ([`VIEW`]).
    pub view_distance: f32,
    /// `ATLAS_SCREENSHOT=path`: take a shot (or [`frames`](Self::frames))
    /// after [`screenshot_secs`](Self::screenshot_secs), then exit.
    /// Screenshot runs also hold the wind still, hide the brush, and leave
    /// the user's saves alone.
    pub screenshot: Option<String>,
    /// `ATLAS_SCREENSHOT_SECS`: seconds after the world is ready (6).
    pub screenshot_secs: f32,
    /// `ATLAS_FRAMES=n`: `n` consecutive shots (1).
    pub frames: u32,
    /// `ATLAS_MOVE=dx,dy,dz,fx,fy,fz`: camera and focus motion per shot frame.
    pub move_per_frame: Option<(Vec3, Vec3)>,
    /// `ATLAS_VIEW=x,y,z,fx,fy,fz`: the camera and its focus; input is off.
    pub view: Option<(Vec3, Vec3)>,
    /// `--window`: a frameless window of this many pixels.
    pub window: Option<[u32; 2]>,
    /// `ATLAS_FLY=vx,vz[,vy]`: a glide, units per second.
    pub fly: Option<Vec3>,
    /// `ATLAS_PRESS`: scripted keys, as written (`dev::scripted_keys`
    /// parses them). Set, the cursor aims at the screen centre.
    pub press: Option<String>,
    /// `ATLAS_DIG=x,y,z,r;...`: spheres dug before the start.
    pub dig: Vec<(Vec3, f32)>,
    /// `ATLAS_SAVE=path`: slot 1's world folder, or its file in the old layout
    /// (default `data/saves/world`; `persist/files.rs`).
    pub save: Option<PathBuf>,
    /// `ATLAS_FRESH`: neither load nor save. Set by `ATLAS_REPLAY` too.
    pub fresh: bool,
    /// `--generation`: how the world is made, instead of the game's own file (`settings::generation`).
    pub generation: Option<PathBuf>,
    /// `ATLAS_REPLAY=dir`: play a recording back (`dev/replay.rs`): its
    /// camera path and keys, on a fresh world; exits at its end.
    pub replay: Option<PathBuf>,
    /// `ATLAS_DEBUG`: start with the F1 page open.
    pub debug: bool,
    /// `ATLAS_CMD="trees off;culling off"`: console commands run once the
    /// world is ready (`dev/console.rs`), separated by `;`.
    pub commands: Vec<String>,
    /// `ATLAS_DRAW=faces|wire`: start in that debug draw mode (F7 cycles
    /// them; `render/draw.rs` parses the name).
    pub draw: Option<String>,
    /// `ATLAS_NOVSYNC`: present without vsync.
    pub novsync: bool,
    /// `ATLAS_GPU_TIMES`: time each render pass on the GPU.
    pub gpu_times: bool,
    /// `ATLAS_GPU_CULL`: Bevy's experimental GPU occlusion culling too.
    pub gpu_cull: bool,
    /// `ATLAS_NO_CARDS`: far trees as meshes, not impostor cards.
    pub no_cards: bool,
    /// `ATLAS_ALL`: build and keep every node, in sight or not, to compare.
    pub all: bool,
    /// `ATLAS_TREE_FADE`: seconds of a level change's tree crossfade (0.4).
    pub tree_fade: f32,
    /// `ATLAS_FRAME_LOG=path`: every frame's real duration to a CSV
    /// (`dev::record::record_frames`).
    pub frame_log: Option<PathBuf>,
    /// `ATLAS_CHUNK_LOG=path`: what happens to every chunk, and when
    /// (`terrain::stream::log`).
    pub chunk_log: Option<PathBuf>,
    /// `ATLAS_RECORD=dir`: record the whole run into `dir` (`dev::record`;
    /// F8 records in any run).
    pub record: Option<PathBuf>,
    /// `ATLAS_RECORD_HITCH_MS`: frames slower than this go in a recording's
    /// `hitches.txt` (33).
    pub record_hitch_ms: f32,
    /// `ATLAS_FPS_CAP=n`: hold frames to at most `n` a second (sleeping at
    /// the end of the frame); default [`FPS_CAP`], 0 runs flat out. Run flat
    /// out (where the panel's refresh is beyond the GPU, so vsync never
    /// holds it back) the GPU stays at 100% and in heavy views frames back
    /// up into bursts of 35–55 ms; a cap with headroom ends them
    /// (`docs/research/frame-pacing.md`).
    pub fps_cap: Option<f32>,
    /// `ATLAS_EXP=flag,...`: GPU cost experiments (`dev::exp`): fullshadows,
    /// noshadows, notrees, noprepass, nopatches (chunks not closed off where detail changes: open seams); the
    /// terrain shader's flatterrain, leastterrain, oneterrain, bareterrain, bandterrain; nobc; nofarcache (far chunks neither read from disk nor saved).
    pub exp: Vec<String>,
    /// `ATLAS_ASYNC_THREADS=n`: async compute pool size (default 60% of the
    /// threads); IO keeps 2, compute takes the rest.
    pub async_threads: Option<usize>,
    /// `ATLAS_FRAME_LATENCY=n`: frames the GPU may queue (wgpu's
    /// `desired_maximum_frame_latency`, 1–3; Bevy's default 2).
    pub frame_latency: Option<u32>,
    /// `ATLAS_DEFAULT_POOLS`: Bevy's default thread pools (async compute at
    /// most 4), not `main.rs`'s, to compare.
    pub default_pools: bool,
    /// `ATLAS_PROFILE_MS`: with `--features profile`, log updates slower
    /// than this (25).
    pub profile_ms: f64,
}

impl Config {
    /// Reads the environment alone.
    pub fn from_env() -> Self {
        Self::from_sources(&Sources { launch: Vec::new(), var: |name: &str| std::env::var(name).ok(), file: Vec::new() }).0
    }

    /// The settings as the sources together say, and what to warn about.
    pub fn from_sources(sources: &Sources<impl Fn(&str) -> Option<String>>) -> (Self, Vec<String>) {
        let (bindings, warnings) = Bindings::new(|name| sources.get(name));
        (Config { bindings, ..Self::from_vars(|name| sources.get(name)) }, warnings)
    }

    /// Reads the settings from `get` (the sources together, or a test's map): by the variable's
    /// name, or the launch option's where there never was a variable.
    pub fn from_vars(get: impl Fn(&str) -> Option<String>) -> Self {
        let set = |name: &str| get(name).is_some();
        let parse = |name: &str| get(name).and_then(|v| v.trim().parse::<f32>().ok());
        let floats = |name: &str| -> Option<Vec<f32>> { Some(get(name)?.split(',').filter_map(|s| s.trim().parse().ok()).collect()) };
        let pair = |v: Vec<f32>| (v.len() == 6).then(|| (Vec3::new(v[0], v[1], v[2]), Vec3::new(v[3], v[4], v[5])));
        Config {
            data: get("data").map_or_else(|| DATA.into(), PathBuf::from),
            controls: Controls {
                sensitivity: parse("mouse-sensitivity").unwrap_or(1.0),
                fly_speed: parse("fly-speed").unwrap_or(20.0),
                fast: parse("fast-factor").unwrap_or(5.0),
            },
            bindings: Bindings::new(&get).0,
            fov: parse("fov").unwrap_or(FOV),
            texture_side: if get("texture-quality").is_some_and(|v| v.trim() == "low") { 512 } else { 1024 },
            view_distance: parse("view-distance").map_or(VIEW, |km| km * 1000.0),
            screenshot: get("ATLAS_SCREENSHOT"),
            screenshot_secs: parse("ATLAS_SCREENSHOT_SECS").unwrap_or(6.0),
            frames: get("ATLAS_FRAMES").and_then(|s| s.trim().parse().ok()).unwrap_or(1u32).max(1),
            move_per_frame: floats("ATLAS_MOVE").and_then(pair),
            view: floats("ATLAS_VIEW").and_then(pair),
            window: get("window").and_then(|v| crate::settings::options::size(&v)),
            fly: floats("ATLAS_FLY").and_then(|v| (v.len() == 2 || v.len() == 3).then(|| Vec3::new(v[0], v.get(2).copied().unwrap_or(0.0), v[1]))),
            press: get("ATLAS_PRESS"),
            dig: get("ATLAS_DIG").map_or_else(Vec::new, |spec| {
                spec.split(';')
                    .filter_map(|part| {
                        let v: Vec<f32> = part.split(',').filter_map(|s| s.trim().parse().ok()).collect();
                        (v.len() == 4).then(|| (Vec3::new(v[0], v[1], v[2]), v[3]))
                    })
                    .collect()
            }),
            save: get("ATLAS_SAVE").filter(|p| !p.is_empty()).map(PathBuf::from),
            fresh: set("ATLAS_FRESH") || set("ATLAS_REPLAY"),
            generation: get("generation").map(PathBuf::from),
            replay: get("ATLAS_REPLAY").map(PathBuf::from),
            debug: set("ATLAS_DEBUG"),
            commands: get("ATLAS_CMD").map_or_else(Vec::new, |c| c.split(';').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect()),
            draw: get("ATLAS_DRAW"),
            novsync: set("ATLAS_NOVSYNC"),
            gpu_times: set("ATLAS_GPU_TIMES"),
            gpu_cull: set("ATLAS_GPU_CULL"),
            no_cards: set("ATLAS_NO_CARDS"),
            all: set("ATLAS_ALL"),
            tree_fade: parse("ATLAS_TREE_FADE").unwrap_or(0.4).max(0.01),
            frame_log: get("ATLAS_FRAME_LOG").map(PathBuf::from),
            chunk_log: get("ATLAS_CHUNK_LOG").map(PathBuf::from),
            record: get("ATLAS_RECORD").map(PathBuf::from),
            record_hitch_ms: parse("ATLAS_RECORD_HITCH_MS").unwrap_or(33.0),
            default_pools: set("ATLAS_DEFAULT_POOLS"),
            fps_cap: parse("ATLAS_FPS_CAP").map_or(Some(FPS_CAP), |f| (f > 0.0).then_some(f.max(1.0))),
            exp: get("ATLAS_EXP").map_or_else(Vec::new, |v| v.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect()),
            async_threads: get("ATLAS_ASYNC_THREADS").and_then(|v| v.trim().parse().ok()),
            frame_latency: get("ATLAS_FRAME_LATENCY").and_then(|v| v.trim().parse().ok()),
            profile_ms: parse("ATLAS_PROFILE_MS").map_or(25.0, f64::from),
        }
    }

    /// A screenshot run: [`screenshot`](Self::screenshot) is set.
    pub fn scripted(&self) -> bool {
        self.screenshot.is_some()
    }
}

static CONFIG: OnceLock<Config> = OnceLock::new();

/// This run's configuration: what `settings::launch` read, or in tests and examples, which
/// don't call it, the environment.
pub fn config() -> &'static Config {
    CONFIG.get_or_init(Config::from_env)
}

/// Sets this run's configuration, before anything asks for it.
pub(crate) fn set(config: Config) {
    if CONFIG.set(config).is_err() {
        panic!("config() was asked before settings::launch had read the settings");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn with(vars: &[(&str, &str)]) -> Config {
        let map: HashMap<String, String> = vars.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        Config::from_vars(|k| map.get(k).cloned())
    }

    #[test]
    fn nothing_set_is_a_normal_game() {
        let c = with(&[]);
        assert!(!c.scripted() && c.view.is_none() && c.dig.is_empty() && !c.fresh);
        assert_eq!((c.screenshot_secs, c.frames, c.tree_fade, c.profile_ms), (6.0, 1, 0.4, 25.0));
        assert_eq!(c.fps_cap, Some(FPS_CAP));
        assert_eq!(with(&[("ATLAS_FPS_CAP", "60")]).fps_cap, Some(60.0));
        assert_eq!(with(&[("ATLAS_FPS_CAP", "0")]).fps_cap, None);
    }

    #[test]
    fn values_parse_as_documented() {
        let c = with(&[
            ("ATLAS_SCREENSHOT", "/tmp/x.png"),
            ("ATLAS_VIEW", "60,100,85,22,48,30"),
            ("ATLAS_FLY", "60,25"),
            ("ATLAS_DIG", "160,21,145,6;1,2,3,4"),
            ("ATLAS_FRAMES", "0"),
        ]);
        assert!(c.scripted());
        assert_eq!(c.view, Some((Vec3::new(60.0, 100.0, 85.0), Vec3::new(22.0, 48.0, 30.0))));
        assert_eq!(c.fly, Some(Vec3::new(60.0, 0.0, 25.0)));
        assert_eq!(c.dig.len(), 2);
        assert_eq!(c.frames, 1);
        assert_eq!(with(&[("ATLAS_FLY", "1,2,3")]).fly, Some(Vec3::new(1.0, 3.0, 2.0)));
        assert_eq!(with(&[("ATLAS_VIEW", "1,2")]).view, None);
        // A replay runs on a fresh world.
        let r = with(&[("ATLAS_REPLAY", "recordings/x")]);
        assert!(r.fresh && r.replay.is_some());
        assert_eq!(with(&[("ATLAS_DRAW", "wire")]).draw.as_deref(), Some("wire"));
    }
}
