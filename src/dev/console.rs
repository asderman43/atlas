//! The dev console: ` (backquote) opens it at the top of the screen; type a
//! command and Enter. While it is open the game gets no keys (camera,
//! tools, menus): they are cleared before any system reads them.
//!
//! Commands are rows of [`COMMANDS`]: a name, its usage, and a function on
//! the whole world, so a new one is a row and a function. `help` lists
//! them. `ATLAS_CMD="trees off;culling off"` runs commands once the world
//! is ready (screenshot runs).

use bevy::{
    input::{
        keyboard::{Key, KeyboardInput},
        InputSystems,
    },
    prelude::*,
};

use crate::{
    app::AppState,
    dev::config::config,
    loading::WorldReady,
    play::camera::NoclipCamera,
    render::{
        draw::DrawMode,
        foliage::{impostors::CardMaterial, models::{ModelMaterial, TreeInstances}, trees::TreeMaterial},
        MainCamera,
    },
    terrain::stream::TerrainLod,
    ui::Menus,
    visibility::Culling,
};

/// Lines of output kept and shown.
const LOG_LINES: usize = 24;

#[derive(Resource, Default)]
pub(crate) struct Console {
    open: bool,
    input: String,
    log: Vec<String>,
    /// Commands entered, oldest first, and where Up/Down are in them.
    history: Vec<String>,
    back: Option<usize>,
    /// Entered, not run yet ([`run_commands`] has the world).
    queued: Vec<String>,
}

impl Console {
    pub(crate) fn print(&mut self, line: impl Into<String>) {
        for l in line.into().lines() {
            self.log.push(l.to_string());
        }
        let n = self.log.len().saturating_sub(LOG_LINES);
        self.log.drain(..n);
    }
}

/// Frames [`apply_foliage`] still runs for, after the foliage was shown or hidden:
/// what is spawned from then on is as it should be (`TerrainLod::foliage`), but a
/// frame's spawns are there only the next.
#[derive(Resource, Default)]
struct FoliageChanged(u32);

#[derive(Component)]
struct ConsolePanel;

#[derive(Component)]
struct ConsoleText;

pub(crate) struct ConsolePlugin;

impl Console {
    pub(crate) fn is_open(&self) -> bool {
        self.open
    }
}

impl Plugin for ConsolePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Console>()
            .init_resource::<FoliageChanged>()
            .add_systems(Startup, spawn_console)
            // After the keyboard's state is updated, before anything reads it.
            .add_systems(PreUpdate, type_into_console.after(InputSystems))
            .add_systems(Update, (run_commands, apply_foliage, show_console).chain())
            .add_systems(Update, run_scripted.run_if(in_state(AppState::Playing)));
    }
}

fn spawn_console(mut commands: Commands) {
    commands
        .spawn((
            ConsolePanel,
            Node {
                position_type: PositionType::Absolute,
                top: Val::Px(30.0),
                left: Val::Px(0.0),
                right: Val::Px(0.0),
                padding: UiRect::all(Val::Px(8.0)),
                ..default()
            },
            BackgroundColor(Color::srgba(0.02, 0.03, 0.05, 0.82)),
            GlobalZIndex(10),
            Visibility::Hidden,
        ))
        .with_children(|p| {
            p.spawn((ConsoleText, Text::new(""), TextFont { font_size: FontSize::Px(17.0), ..default() }, TextColor(Color::srgb(0.85, 0.92, 0.85))));
        });
}

/// Typing: ` opens and closes, Enter runs, Up/Down go through the
/// history, Esc closes. While open (and on the key that closes it) the
/// game's keys are cleared.
fn type_into_console(mut events: MessageReader<KeyboardInput>, mut console: ResMut<Console>, mut keys: ResMut<ButtonInput<KeyCode>>) {
    let was_open = console.open;
    for ev in events.read() {
        if !ev.state.is_pressed() {
            continue;
        }
        if ev.key_code == KeyCode::Backquote {
            console.open = !console.open;
            continue;
        }
        if !console.open {
            continue;
        }
        match (&ev.logical_key, ev.key_code) {
            (_, KeyCode::Escape) => console.open = false,
            (_, KeyCode::Enter | KeyCode::NumpadEnter) => {
                let line = std::mem::take(&mut console.input);
                let line = line.trim().to_string();
                console.back = None;
                if !line.is_empty() {
                    if console.history.last() != Some(&line) {
                        console.history.push(line.clone());
                    }
                    console.queued.push(line);
                }
            }
            (_, KeyCode::Backspace) => {
                console.input.pop();
            }
            (_, KeyCode::ArrowUp) => {
                let at = console.back.map_or(console.history.len(), |b| b).saturating_sub(1);
                if let Some(line) = console.history.get(at).cloned() {
                    console.back = Some(at);
                    console.input = line;
                }
            }
            (_, KeyCode::ArrowDown) => {
                if let Some(b) = console.back {
                    let at = b + 1;
                    console.back = (at < console.history.len()).then_some(at);
                    console.input = console.history.get(at).cloned().unwrap_or_default();
                }
            }
            (Key::Space, _) => console.input.push(' '),
            (Key::Character(s), _) => console.input.extend(s.chars().filter(|c| !c.is_control() && *c != '`')),
            _ => {}
        }
    }
    if console.open || was_open {
        keys.reset_all();
    }
}

/// `ATLAS_CMD`: its commands, once, when the world is ready.
fn run_scripted(ready: Option<Res<WorldReady>>, mut console: ResMut<Console>, mut done: Local<bool>) {
    if *done || ready.is_none() {
        return;
    }
    *done = true;
    console.queued.extend(config().commands.iter().cloned());
}

fn run_commands(world: &mut World) {
    let queued = std::mem::take(&mut world.resource_mut::<Console>().queued);
    for line in queued {
        world.resource_mut::<Console>().print(format!("> {line}"));
        let out = run(world, &line);
        info!("console: {line}: {}", out.as_deref().unwrap_or_else(|e| e));
        let text = match out {
            Ok(s) => s,
            Err(e) => format!("error: {e}"),
        };
        if !text.is_empty() {
            world.resource_mut::<Console>().print(text);
        }
    }
}

/// Runs one command line.
fn run(world: &mut World, line: &str) -> Result<String, String> {
    let words: Vec<&str> = line.split_whitespace().collect();
    let Some((&name, args)) = words.split_first() else {
        return Ok(String::new());
    };
    let name = name.to_lowercase();
    let (_, _, _, f) = COMMANDS.iter().find(|(n, aliases, ..)| *n == name || aliases.contains(&name.as_str())).ok_or_else(|| format!("no command `{name}` (help lists them)"))?;
    f(world, args)
}

type Command = fn(&mut World, &[&str]) -> Result<String, String>;

/// Every command: name, aliases, usage, function.
const COMMANDS: &[(&str, &[&str], &str, Command)] = &[
    ("help", &["?"], "help: this list", help),
    ("trees", &["foliage"], "trees on|off: trees, cards, grass and mushrooms", trees),
    ("culling", &[], "culling on|off: hiding terrain out of sight (C)", culling),
    ("shadows", &[], "shadows on|off: the sun's shadows", shadows),
    ("debug", &[], "debug on|off: the F1 page", debug),
    ("draw", &["view"], "draw normal|faces|wire|off: debug draw mode (F7; no argument: the next)", draw),
    ("tp", &["teleport"], "tp x y z: move the camera there", teleport),
    ("speed", &[], "speed n: the camera's speed (units/s)", speed),
    ("where", &["pos"], "where: the camera's position", position),
    ("freeze", &["probe"], "freeze [on|off|at x y z|chunks|sight|all|none|xray]: hold the culling here and fly round it (F4; F3 the lines)", freeze),
    ("clear", &["cls"], "clear: empty this log", clear),
];

/// `on`/`off` (or 1/0, true/false); no argument flips `current`.
fn switch(args: &[&str], current: bool) -> Result<bool, String> {
    match args.first().map(|a| a.to_lowercase()).as_deref() {
        None => Ok(!current),
        Some("on" | "1" | "true" | "yes") => Ok(true),
        Some("off" | "0" | "false" | "no") => Ok(false),
        Some(other) => Err(format!("`{other}`: on or off")),
    }
}

fn on_off(on: bool) -> &'static str {
    if on { "on" } else { "off" }
}

fn floats<const N: usize>(args: &[&str]) -> Result<[f32; N], String> {
    let v: Vec<f32> = args.iter().map(|a| a.parse::<f32>().map_err(|_| format!("`{a}` is not a number"))).collect::<Result<_, _>>()?;
    v.try_into().map_err(|_| format!("{N} numbers expected"))
}

fn help(_: &mut World, _: &[&str]) -> Result<String, String> {
    Ok(COMMANDS.iter().map(|(_, _, usage, _)| format!("  {usage}")).collect::<Vec<_>>().join("\n"))
}

fn trees(world: &mut World, args: &[&str]) -> Result<String, String> {
    let mut lod = world.get_resource_mut::<TerrainLod>().ok_or("no terrain yet")?;
    let on = switch(args, lod.foliage)?;
    lod.foliage = on;
    world.resource_mut::<FoliageChanged>().0 = 3;
    Ok(format!("trees {}", on_off(on)))
}

fn culling(world: &mut World, args: &[&str]) -> Result<String, String> {
    let mut culling = world.resource_mut::<Culling>();
    let on = switch(args, culling.on)?;
    culling.on = on;
    Ok(format!("culling {}", on_off(on)))
}

fn shadows(world: &mut World, args: &[&str]) -> Result<String, String> {
    let mut q = world.query::<&mut DirectionalLight>();
    let current = q.iter(world).next().ok_or("no sun")?.shadow_maps_enabled;
    let on = switch(args, current)?;
    for mut light in q.iter_mut(world) {
        light.shadow_maps_enabled = on;
    }
    Ok(format!("shadows {}", on_off(on)))
}

fn debug(world: &mut World, args: &[&str]) -> Result<String, String> {
    let mut menus = world.resource_mut::<Menus>();
    let on = switch(args, menus.open == Some(KeyCode::F1))?;
    menus.open = on.then_some(KeyCode::F1);
    Ok(format!("debug page {}", on_off(on)))
}

fn draw(world: &mut World, args: &[&str]) -> Result<String, String> {
    let current = *world.resource::<DrawMode>();
    let mode = match args.first() {
        None => current.next(),
        Some(name) => DrawMode::parse(name).ok_or_else(|| format!("`{name}`: normal, faces, wire or off"))?,
    };
    if !mode.supported() {
        return Err(format!("this device can't draw {}", mode.name()));
    }
    *world.resource_mut::<DrawMode>() = mode;
    Ok(format!("draw {}", mode.name()))
}

fn teleport(world: &mut World, args: &[&str]) -> Result<String, String> {
    let [x, y, z] = floats::<3>(args)?;
    let mut q = world.query_filtered::<&mut Transform, MainCamera>();
    let mut t = q.single_mut(world).map_err(|_| "no camera")?;
    t.translation = Vec3::new(x, y, z);
    Ok(format!("camera at {x} {y} {z}"))
}

fn speed(world: &mut World, args: &[&str]) -> Result<String, String> {
    let [s] = floats::<1>(args)?;
    let mut q = world.query::<&mut NoclipCamera>();
    let mut cam = q.single_mut(world).map_err(|_| "no noclip camera (a scripted view?)")?;
    cam.speed = s.max(0.1);
    Ok(format!("speed {}", cam.speed))
}

fn position(world: &mut World, _: &[&str]) -> Result<String, String> {
    let mut q = world.query_filtered::<&Transform, MainCamera>();
    let t = q.single(world).map_err(|_| "no camera")?;
    let p = t.translation;
    Ok(format!("camera at {:.1} {:.1} {:.1}", p.x, p.y, p.z))
}

fn freeze(world: &mut World, args: &[&str]) -> Result<String, String> {
    crate::visibility::probe::command(world, args)
}

fn clear(world: &mut World, _: &[&str]) -> Result<String, String> {
    world.resource_mut::<Console>().log.clear();
    Ok(String::new())
}

/// Shows or hides the foliage that is there.
/// The foliage parts' `Visibility` is free: the culling moves only ground
/// parts, and by their layer.
#[allow(clippy::type_complexity)]
fn apply_foliage(mut changed: ResMut<FoliageChanged>, lod: Option<Res<TerrainLod>>, mut foliage: Query<&mut Visibility, Or<(With<MeshMaterial3d<TreeMaterial>>, With<MeshMaterial3d<CardMaterial>>, With<MeshMaterial3d<ModelMaterial>>, With<TreeInstances>)>>) {
    let Some(lod) = lod.filter(|_| changed.0 > 0) else { return };
    changed.0 -= 1;
    let want = if lod.foliage { Visibility::Inherited } else { Visibility::Hidden };
    for mut v in &mut foliage {
        v.set_if_neq(want);
    }
    for e in lod.waiting_trees() {
        if let Ok(mut v) = foliage.get_mut(e) {
            v.set_if_neq(Visibility::Hidden);
        }
    }
}

fn show_console(console: Res<Console>, mut panel: Query<&mut Visibility, With<ConsolePanel>>, mut text: Query<&mut Text, With<ConsoleText>>) {
    if !console.is_changed() {
        return;
    }
    for mut v in &mut panel {
        v.set_if_neq(if console.open { Visibility::Inherited } else { Visibility::Hidden });
    }
    let mut shown = if console.log.is_empty() { "help lists the commands".to_string() } else { console.log.join("\n") };
    shown.push('\n');
    shown.push_str(&format!("> {}_", console.input));
    for mut t in &mut text {
        if t.0 != shown {
            t.0 = shown.clone();
        }
    }
}
