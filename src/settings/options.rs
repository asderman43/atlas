//! Every option there is, one row each: its name, what it was called as a
//! variable, where it belongs, what it takes and what it does.
//!
//! `--help` (`launch.rs`), the config files (`files.rs`) and the checks of all
//! three sources read this table; `dev::config::Config` turns the values into
//! what the game asks for. **A new option is a row here and a field there.**

use super::keys;

/// What an option belongs to: a heading in `--help`, and for some a config file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    Graphics,
    Controls,
    Game,
    World,
    Testing,
    Measuring,
}

impl Group {
    pub const ALL: [Group; 6] = [Group::Graphics, Group::Controls, Group::Game, Group::World, Group::Testing, Group::Measuring];

    pub fn title(self) -> &'static str {
        match self {
            Group::Graphics => "Graphics (data/config/graphics.yaml)",
            Group::Controls => "Controls (data/config/controls.yaml)",
            Group::Game => "Game (data/config/game.yaml)",
            Group::World => "World and saves",
            Group::Testing => "Scripted runs, for testing",
            Group::Measuring => "Measuring and comparing",
        }
    }

    /// Its file in `data/config/`; the groups without one are launch options only.
    pub fn file(self) -> Option<&'static str> {
        match self {
            Group::Graphics => Some("graphics.yaml"),
            Group::Controls => Some("controls.yaml"),
            Group::Game => Some("game.yaml"),
            Group::World | Group::Testing | Group::Measuring => None,
        }
    }
}

/// The `ATLAS_*` variable that did an option's work before.
#[derive(Clone, Copy, Debug)]
pub enum Old {
    /// The variable holds the value (or, for a switch, is there at all).
    Is(&'static str),
    /// The variable being there turns the option **off** (`ATLAS_NOVSYNC`: vsync).
    Off(&'static str),
    /// There was none.
    None,
}

impl Old {
    pub fn name(self) -> Option<&'static str> {
        match self {
            Old::Is(name) | Old::Off(name) => Some(name),
            Old::None => None,
        }
    }
}

/// One option.
pub struct Opt {
    /// `fps-cap`: `--fps-cap` at launch, `fps_cap` in a file.
    pub name: &'static str,
    pub old: Old,
    pub group: Group,
    /// What it takes, as `--help` shows it; empty for a switch, which takes nothing.
    pub takes: &'static str,
    /// Whether a value will do; else what was expected.
    pub check: fn(&str) -> Result<(), String>,
    /// Its default as written into its file (unused for a group without one).
    pub default: &'static str,
    /// One line, for `--help` and as the comment in the file.
    pub help: &'static str,
}

impl Opt {
    pub fn is_switch(&self) -> bool {
        self.takes.is_empty()
    }

    /// Takes `on` or `off` (or is a switch, which is on when given).
    pub fn is_on_off(&self) -> bool {
        self.is_switch() || self.takes == ON_OFF
    }

    /// Its name in a config file.
    pub fn key(&self) -> String {
        self.name.replace('-', "_")
    }
}

pub fn by_name(name: &str) -> Option<&'static Opt> {
    OPTIONS.iter().find(|o| o.name == name)
}

pub fn by_old(var: &str) -> Option<&'static Opt> {
    OPTIONS.iter().find(|o| o.old.name() == Some(var))
}

const ON_OFF: &str = "on|off";

/// `on`, `true`, `yes` or their opposites.
pub fn on_off(v: &str) -> Option<bool> {
    match v.trim().to_ascii_lowercase().as_str() {
        "on" | "true" | "yes" => Some(true),
        "off" | "false" | "no" => Some(false),
        _ => None,
    }
}

fn is_on_off(v: &str) -> Result<(), String> {
    on_off(v).map(|_| ()).ok_or_else(|| "expected on or off".into())
}

fn text(v: &str) -> Result<(), String> {
    if v.trim().is_empty() { Err("it is empty".into()) } else { Ok(()) }
}

/// A finite number from `lo` to `hi`.
fn within(v: &str, lo: f32, hi: f32) -> Result<(), String> {
    match v.trim().parse::<f32>() {
        Ok(n) if (lo..=hi).contains(&n) => Ok(()),
        _ if hi >= f32::MAX => Err(format!("expected a number from {lo} up")),
        _ => Err(format!("expected a number from {lo} to {hi}")),
    }
}

/// A whole number from `lo` to `hi`.
fn whole(v: &str, lo: u32, hi: u32) -> Result<(), String> {
    match v.trim().parse::<u32>() {
        Ok(n) if (lo..=hi).contains(&n) => Ok(()),
        _ if hi == u32::MAX => Err(format!("expected a whole number from {lo} up")),
        _ => Err(format!("expected a whole number from {lo} to {hi}")),
    }
}

/// Finite numbers with commas between, as many as `counts` has.
fn list(v: &str, counts: &[usize]) -> Result<(), String> {
    let parts: Vec<Option<f32>> = v.split(',').map(|s| s.trim().parse().ok().filter(|n: &f32| n.is_finite())).collect();
    if counts.contains(&parts.len()) && parts.iter().all(Option::is_some) {
        return Ok(());
    }
    let counts: Vec<String> = counts.iter().map(usize::to_string).collect();
    Err(format!("expected {} numbers with commas between", counts.join(" or ")))
}

/// A window size: `1920x1080`.
pub fn size(v: &str) -> Option<[u32; 2]> {
    let (w, h) = v.trim().split_once('x')?;
    let side = |s: &str| s.trim().parse::<u32>().ok().filter(|n| (64..=16_384).contains(n));
    Some([side(w)?, side(h)?])
}

fn is_size(v: &str) -> Result<(), String> {
    size(v).map(|_| ()).ok_or_else(|| "expected a width and a height, such as 1920x1080".into())
}

fn digs(v: &str) -> Result<(), String> {
    v.split(';').filter(|p| !p.trim().is_empty()).try_for_each(|p| list(p, &[4])).map_err(|_| "expected x,y,z,radius, more of them after a ;".into())
}

fn threads(v: &str) -> Result<(), String> {
    if v.trim() == "auto" { Ok(()) } else { whole(v, 1, 1024).map_err(|_| "expected auto or a whole number from 1".into()) }
}

fn draw_mode(v: &str) -> Result<(), String> {
    crate::render::draw::DrawMode::parse(v).map(|_| ()).ok_or_else(|| "expected normal, faces, wire or off".into())
}

/// None (0), or one that leaves a frame's wait at a second or less.
fn frame_cap(v: &str) -> Result<(), String> {
    within(v, 0.0, f32::MAX)?;
    if v.trim().parse::<f32>().is_ok_and(|n| n > 0.0 && n < 1.0) { Err("expected 0, for no limit, or a number from 1 up".into()) } else { Ok(()) }
}

fn quality(v: &str) -> Result<(), String> {
    if ["high", "low"].contains(&v.trim()) { Ok(()) } else { Err("expected high or low".into()) }
}

/// The least and most `--view-distance` takes, in kilometres.
pub const VIEW_KM: (f32, f32) = (2.0, 12.0);

fn anything(_: &str) -> Result<(), String> {
    Ok(())
}

/// A row for a key binding: all are alike but for the names.
const fn key(name: &'static str, default: &'static str, help: &'static str) -> Opt {
    Opt { name, old: Old::None, group: Group::Controls, takes: "KEY", check: keys::check, default, help }
}

pub const OPTIONS: &[Opt] = &[
    // Graphics.
    Opt { name: "vsync", old: Old::Off("ATLAS_NOVSYNC"), group: Group::Graphics, takes: ON_OFF, check: is_on_off, default: "on", help: "Wait for the screen before showing a frame. Off measures a frame's real cost." },
    Opt { name: "fps-cap", old: Old::Is("ATLAS_FPS_CAP"), group: Group::Graphics, takes: "N", check: frame_cap, default: "80", help: "Frames a second at most; 0 for no limit. Room to spare for the graphics card avoids stutter." },
    Opt { name: "frame-latency", old: Old::Is("ATLAS_FRAME_LATENCY"), group: Group::Graphics, takes: "N", check: |v| whole(v, 1, 3), default: "2", help: "Frames the graphics card may have waiting, 1 to 3. Fewer answer quicker, more run smoother." },
    Opt { name: "fov", old: Old::None, group: Group::Graphics, takes: "DEGREES", check: |v| within(v, 30.0, 75.0), default: "45", help: "How wide the view is from bottom to top, 30 to 75 degrees." },
    Opt { name: "tree-fade", old: Old::Is("ATLAS_TREE_FADE"), group: Group::Graphics, takes: "SECONDS", check: |v| within(v, 0.0, 600.0), default: "0.4", help: "Seconds a tree takes to fade from one level of detail to the next." },
    Opt { name: "texture-quality", old: Old::None, group: Group::Graphics, takes: "high|low", check: quality, default: "high", help: "The terrain's textures: high takes 11 MB of the graphics card's memory, low a quarter of that." },
    Opt { name: "view-distance", old: Old::None, group: Group::Graphics, takes: "KM", check: |v| within(v, VIEW_KM.0, VIEW_KM.1), default: "8", help: "How far the land is drawn, 2 to 12 kilometres; nothing farther is, and the fog ends just before. Takes effect at the next start." },
    // Controls.
    Opt { name: "mouse-sensitivity", old: Old::None, group: Group::Controls, takes: "N", check: |v| within(v, 0.01, 100.0), default: "1", help: "How far the view turns with the mouse; 2 is twice as far." },
    Opt { name: "fly-speed", old: Old::None, group: Group::Controls, takes: "N", check: |v| within(v, 2.0, 400.0), default: "20", help: "Flying speed at the start, 2 to 400 units a second; the mouse wheel changes it." },
    Opt { name: "fast-factor", old: Old::None, group: Group::Controls, takes: "N", check: |v| within(v, 1.0, 100.0), default: "5", help: "How many times faster the fast key makes it." },
    key("key-forward", "W", "Fly forward. Keys are named A to Z, 9, 0, F1 to F12, Space, Shift, Ctrl, Alt, Tab, Up, Down, Left, Right."),
    key("key-back", "S", "Fly back."),
    key("key-left", "A", "Fly left."),
    key("key-right", "D", "Fly right."),
    key("key-up", "Space", "Fly up."),
    key("key-down", "Ctrl", "Fly down."),
    key("key-fast", "Shift", "Fly fast while held."),
    key("key-dig", "E", "Dig, or fell a tree."),
    key("key-build", "R", "Build with the material chosen by 1 to 8."),
    key("key-torch", "Q", "Place a torch, or take it back."),
    key("key-save", "F5", "Save to the slot."),
    key("key-slot", "F6", "The next save slot."),
    key("key-load", "F9", "Load the slot."),
    key("key-debug", "F1", "The debug page."),
    key("key-culling", "C", "Leave out what is out of sight, or draw it."),
    key("key-lines", "F3", "The frozen culling's lines."),
    key("key-freeze", "F4", "Freeze the culling, to fly round it."),
    key("key-draw", "F7", "The next draw mode."),
    key("key-record", "F8", "Start or stop a recording."),
    // Game.
    Opt { name: "build-threads", old: Old::Is("ATLAS_ASYNC_THREADS"), group: Group::Game, takes: "N", check: threads, default: "auto", help: "Threads that build the world: auto (60% of them) or a number." },
    // World and saves.
    Opt { name: "data", old: Old::None, group: Group::World, takes: "DIR", check: text, default: "", help: "Where saves and config are kept (default: data, in the working directory)." },
    Opt { name: "save", old: Old::Is("ATLAS_SAVE"), group: Group::World, takes: "PATH", check: text, default: "", help: "Slot 1's world folder (default: data/saves/world); slots 2 to 4 add -2 to -4. A file such as w.bvs keeps the old layout." },
    Opt { name: "fresh", old: Old::Is("ATLAS_FRESH"), group: Group::World, takes: "", check: is_on_off, default: "", help: "A new world: neither load at the start nor save on exit." },
    Opt { name: "generation", old: Old::None, group: Group::World, takes: "FILE", check: text, default: "", help: "How the world is made, instead of assets/world/generation.yaml. A saved world keeps its seed." },
    // Scripted runs.
    Opt { name: "screenshot", old: Old::Is("ATLAS_SCREENSHOT"), group: Group::Testing, takes: "FILE", check: text, default: "", help: "Take a picture, then exit. Leaves saves alone without --save, and config without --data." },
    Opt { name: "screenshot-after", old: Old::Is("ATLAS_SCREENSHOT_SECS"), group: Group::Testing, takes: "SECONDS", check: |v| within(v, 0.0, f32::MAX), default: "", help: "Seconds to wait for it once the world is ready (6)." },
    Opt { name: "screenshot-frames", old: Old::Is("ATLAS_FRAMES"), group: Group::Testing, takes: "N", check: |v| whole(v, 1, u32::MAX), default: "", help: "Pictures of so many frames in a row: x_000.png and on." },
    Opt { name: "screenshot-move", old: Old::Is("ATLAS_MOVE"), group: Group::Testing, takes: "X,Y,Z,FX,FY,FZ", check: |v| list(v, &[6]), default: "", help: "How far the camera and what it looks at move between those frames." },
    Opt { name: "view", old: Old::Is("ATLAS_VIEW"), group: Group::Testing, takes: "X,Y,Z,FX,FY,FZ", check: |v| list(v, &[6]), default: "", help: "The camera's place and the point it looks at; turns the controls off." },
    Opt { name: "fly", old: Old::Is("ATLAS_FLY"), group: Group::Testing, takes: "VX,VZ[,VY]", check: |v| list(v, &[2, 3]), default: "", help: "Glide at this speed, in units a second." },
    Opt { name: "window", old: Old::None, group: Group::Testing, takes: "WxH", check: is_size, default: "", help: "A window without a frame, of this many pixels, whatever the screen's scale." },
    Opt { name: "press", old: Old::Is("ATLAS_PRESS"), group: Group::Testing, takes: "KEY@S,...", check: keys::check_script, default: "", help: "Press keys at these seconds, by their default names: F6@2,W@4-8 (held from 4 to 8)." },
    Opt { name: "dig", old: Old::Is("ATLAS_DIG"), group: Group::Testing, takes: "X,Y,Z,R;...", check: digs, default: "", help: "Dig balls before the start." },
    Opt { name: "command", old: Old::Is("ATLAS_CMD"), group: Group::Testing, takes: "TEXT;...", check: text, default: "", help: "Console commands to run once the world is ready." },
    Opt { name: "replay", old: Old::Is("ATLAS_REPLAY"), group: Group::Testing, takes: "DIR", check: text, default: "", help: "Play a recording back in a new world, then exit." },
    // Measuring.
    Opt { name: "debug", old: Old::Is("ATLAS_DEBUG"), group: Group::Measuring, takes: "", check: is_on_off, default: "", help: "Start with the debug page open." },
    Opt { name: "draw", old: Old::Is("ATLAS_DRAW"), group: Group::Measuring, takes: "MODE", check: draw_mode, default: "", help: "Start in a draw mode: normal, faces, wire or off (no meshes)." },
    Opt { name: "record", old: Old::Is("ATLAS_RECORD"), group: Group::Measuring, takes: "DIR", check: text, default: "", help: "Record the whole run into this folder." },
    Opt { name: "hitch-ms", old: Old::Is("ATLAS_RECORD_HITCH_MS"), group: Group::Measuring, takes: "MS", check: |v| within(v, 0.0, f32::MAX), default: "", help: "Frames slower than this are a recording's hitches (33)." },
    Opt { name: "frame-log", old: Old::Is("ATLAS_FRAME_LOG"), group: Group::Measuring, takes: "FILE", check: text, default: "", help: "Every frame's time, as CSV." },
    Opt { name: "chunk-log", old: Old::Is("ATLAS_CHUNK_LOG"), group: Group::Measuring, takes: "FILE", check: text, default: "", help: "What happens to every chunk, and when, to a file." },
    Opt { name: "gpu-times", old: Old::Is("ATLAS_GPU_TIMES"), group: Group::Measuring, takes: "", check: is_on_off, default: "", help: "Time every render pass on the graphics card." },
    Opt { name: "profile-ms", old: Old::Is("ATLAS_PROFILE_MS"), group: Group::Measuring, takes: "MS", check: |v| within(v, 0.0, f32::MAX), default: "", help: "Log updates slower than this (25); needs --features profile." },
    Opt { name: "tree-cards", old: Old::Off("ATLAS_NO_CARDS"), group: Group::Measuring, takes: ON_OFF, check: is_on_off, default: "", help: "Far trees as flat cards (on), or as meshes (off)." },
    Opt { name: "all-chunks", old: Old::Is("ATLAS_ALL"), group: Group::Measuring, takes: "", check: is_on_off, default: "", help: "Build and keep every chunk, in sight or not." },
    Opt { name: "gpu-culling", old: Old::Is("ATLAS_GPU_CULL"), group: Group::Measuring, takes: "", check: is_on_off, default: "", help: "Bevy's own culling on the graphics card too." },
    Opt { name: "default-pools", old: Old::Is("ATLAS_DEFAULT_POOLS"), group: Group::Measuring, takes: "", check: is_on_off, default: "", help: "Bevy's thread pools and way of running systems instead of ours." },
    // The names it knows are spread over the code that asks (`dev::exp`), so any will do.
    Opt { name: "experiment", old: Old::Is("ATLAS_EXP"), group: Group::Measuring, takes: "NAME,...", check: anything, default: "", help: "Experiments, such as lit, noshadows, sightlog (docs/guides/commands.md)." },
];
