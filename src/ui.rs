//! The HUD, the menus (F1, F2, F10-F12) and the debug page.

use crate::persist::SaveSlot;
use crate::persist::SaveStatus;
use crate::play::tools::BuildMaterial;
use crate::terrain::window::WORLD_CHUNKS;
use crate::render::MainCamera;

use bevy::prelude::*;

use atlas_voxel::size::units;
use atlas_world::{lod::NodeKey, terrain::STRIDE};
use crate::terrain::stream::TerrainLod;

#[derive(Component)]
pub(crate) struct Hud;

/// Menus on the function keys, Minecraft-style: each key opens its page
/// top left and pressing it again closes it. F1 is the debug view; the
/// other free keys (F3 and F4 are the frozen culling's, F5, F6 and F9 saves, F7
/// the draw mode, F8 records)
/// open pages not bound yet.
#[derive(Resource, Default)]
pub(crate) struct Menus {
    pub(crate) open: Option<KeyCode>,
}

pub(crate) const MENU_KEYS: [(KeyCode, &str); 5] = [
    (KeyCode::F1, "F1"),
    (KeyCode::F2, "F2"),
    (KeyCode::F10, "F10"),
    (KeyCode::F11, "F11"),
    (KeyCode::F12, "F12"),
];

/// The bottom line or the menu page (`Has<MenuPanel>`), for `hud`.
pub(crate) type HudText = (&'static mut Text, &'static mut Visibility, Has<MenuPanel>);

pub(crate) type HudFilter = Or<(With<Hud>, With<MenuPanel>)>;

/// The open menu's page.
#[derive(Component)]
pub(crate) struct MenuPanel;

pub(crate) fn toggle_menus(keys: Res<ButtonInput<KeyCode>>, mut menus: ResMut<Menus>) {
    for (key, _) in MENU_KEYS {
        if keys.just_pressed(key) {
            menus.open = if menus.open == Some(key) { None } else { Some(key) };
        }
    }
}

/// Eight compass names for a horizontal direction (yaw 0 = -Z, 90 = +X).
pub(crate) fn facing(yaw: f32) -> &'static str {
    const NAMES: [&str; 8] = ["-Z", "+X -Z", "+X", "+X +Z", "+Z", "-X +Z", "-X", "-X -Z"];
    NAMES[((yaw.rem_euclid(360.0) + 22.5) / 45.0) as usize % 8]
}

pub(crate) type HudExtras<'w, 's> = (
    Res<'w, Menus>,
    Res<'w, bevy::diagnostic::DiagnosticsStore>,
    Query<'w, 's, &'static bevy::camera::visibility::VisibleEntities, MainCamera>,
    Res<'w, BuildMaterial>,
    Res<'w, crate::dev::record::Recorder>,
    Res<'w, crate::render::draw::DrawMode>,
    Res<'w, crate::visibility::Culling>,
    Res<'w, crate::visibility::probe::Probe>,
);

#[allow(clippy::too_many_arguments)]
pub(crate) fn hud(
    lod: Res<TerrainLod>,
    time: Res<Time>,
    status: Res<SaveStatus>,
    slot: Res<SaveSlot>,
    camera: Query<&GlobalTransform, MainCamera>,
    (menus, diagnostics, seen, build, recorder, draw, culling, probe): HudExtras,
    mut next: Local<f32>,
    mut texts: Query<HudText, HudFilter>,
) {
    // Four times a second: a new string relays the text.
    if time.elapsed_secs() < *next {
        return;
    }
    *next = time.elapsed_secs() + 0.25;
    let key = |option: &str| crate::dev::config::config().bindings.label(option);
    let fly = ["key-forward", "key-left", "key-back", "key-right"].map(key);
    let fly = fly.join(if fly.iter().all(|k| k.len() == 1) { "" } else { "/" });
    let mut controls = format!(
        "{fly} fly  {} up  {} down  {} fast  wheel speed  click look (Esc frees)   {} dig   {} build ({:?}, 1-8)   {} torch   {} culling ({})   {} save / {} load slot {} ({})   {} record{}   {} draw ({})   {} debug   {} freeze culling{}   ` console",
        key("key-up"),
        key("key-down"),
        key("key-fast"),
        key("key-dig"),
        key("key-build"),
        build.0,
        key("key-torch"),
        key("key-culling"),
        if culling.on { "on" } else { "off" },
        key("key-save"),
        key("key-load"),
        slot.0,
        key("key-slot"),
        key("key-record"),
        if recorder.on.is_some() { " (REC)" } else { "" },
        key("key-draw"),
        draw.name(),
        key("key-debug"),
        key("key-freeze"),
        if culling.frozen().is_some() { " (FROZEN)" } else { "" },
    );
    if time.elapsed_secs() < status.shown_until {
        controls.push_str(&format!("\n{}", status.message));
    }

    let page = match menus.open {
        None => None,
        Some(KeyCode::F1) => Some(debug_page(&lod, &culling, &camera, &diagnostics, &seen)),
        Some(key) => {
            let name = MENU_KEYS.iter().find(|(k, _)| *k == key).map_or("?", |(_, n)| *n);
            Some(format!("{name}: nothing bound yet"))
        }
    };
    let page = match (page, crate::visibility::probe::page(&culling, &probe)) {
        (Some(a), Some(b)) => Some(format!("{b}\n\n{a}")),
        (a, b) => a.or(b),
    };
    for (mut text, mut visibility, panel) in &mut texts {
        let shown = if panel { page.clone().unwrap_or_default() } else { controls.clone() };
        let visible = if panel && page.is_none() { Visibility::Hidden } else { Visibility::Inherited };
        visibility.set_if_neq(visible);
        if text.0 != shown {
            text.0 = shown;
        }
    }
}

/// The F1 page: where the camera is and looks (as `--view` takes
/// it, so a view can be taken again), frame times, and the world's counts.
pub(crate) fn debug_page(
    lod: &TerrainLod,
    culling: &crate::visibility::Culling,
    camera: &Query<&GlobalTransform, MainCamera>,
    diagnostics: &bevy::diagnostic::DiagnosticsStore,
    seen: &Query<&bevy::camera::visibility::VisibleEntities, MainCamera>,
) -> String {
    use bevy::diagnostic::FrameTimeDiagnosticsPlugin;
    use std::fmt::Write;
    let mut out = String::from("Debug (F1)\n");
    if let Ok(transform) = camera.single() {
        let eye = transform.translation();
        let focus = eye + transform.forward() * 10.0;
        let look = (focus - eye).normalize_or(Vec3::NEG_Z);
        let yaw = look.x.atan2(-look.z).to_degrees();
        let pitch = look.y.asin().to_degrees();
        let chunk = NodeKey::at(eye, 0).index;
        let _ = writeln!(out, "eye {:.1} / {:.1} / {:.1}   chunk [{}, {}, {}]", eye.x, eye.y, eye.z, chunk.x, chunk.y, chunk.z);
        let _ = writeln!(out, "focus {:.1} / {:.1} / {:.1}   {:.0} away", focus.x, focus.y, focus.z, eye.distance(focus));
        let _ = writeln!(out, "facing {} (yaw {:.0}, pitch {:.0})", facing(yaw), yaw, pitch);
        let _ = writeln!(
            out,
            "--view={:.0},{:.0},{:.0},{:.0},{:.0},{:.0}",
            eye.x, eye.y, eye.z, focus.x, focus.y, focus.z
        );
    }
    if let Some(frame) = diagnostics.get(&FrameTimeDiagnosticsPlugin::FRAME_TIME) {
        let worst = frame.measurements().map(|m| m.value).fold(0.0, f64::max);
        let _ = writeln!(
            out,
            "frame {:.1} ms average, {:.1} ms worst (last {} frames), {:.0} fps",
            frame.average().unwrap_or(0.0),
            worst,
            frame.history_len(),
            1000.0 / frame.average().unwrap_or(1000.0).max(0.001),
        );
    }
    let _ = writeln!(
        out,
        "terrain {} chunks, {} building, {} out of sight and not in memory; {} hidden",
        lod.counts().0,
        lod.counts().1,
        lod.beyond_count(),
        culling.stats.hidden,
    );
    let _ = writeln!(
        out,
        "triangles {} k, {} k of them hidden; culling took {} us, a pass of {} lines {} us in the background; {} KB kept of the chunks",
        culling.stats.triangles / 1000,
        culling.stats.hidden_triangles / 1000,
        culling.stats.micros,
        culling.stats.lines,
        culling.stats.pass,
        culling.stats.meta / 1024,
    );
    // Triangles per level: resident, and in view (what the camera draws:
    // in its frustum and not culled, its `VisibleEntities`); trees apart.
    let seen: bevy::platform::collections::HashSet<Entity> = seen.single().map(|v| v.iter(std::any::TypeId::of::<Mesh3d>()).copied().collect()).unwrap_or_default();
    let mut levels = [[0usize; 2]; 16];
    let mut trees = [0usize; 2];
    let mut nodes = [0usize; 16];
    for key in lod.drawn_keys() {
        nodes[key.level.min(15) as usize] += 1;
    }
    for (level, entity, triangles, tree) in lod.drawn_parts() {
        let visible = seen.contains(&entity);
        let row = if tree { &mut trees } else { &mut levels[level.min(15) as usize] };
        row[0] += triangles;
        row[1] += triangles * visible as usize;
    }
    let total_seen: usize = levels.iter().map(|l| l[1]).sum::<usize>() + trees[1];
    let _ = write!(out, "in view {} k triangles; by level (in view / resident, k):", total_seen / 1000);
    for (level, [all, visible]) in levels.iter().enumerate().filter(|(_, l)| l[0] > 0) {
        let _ = write!(out, "  L{level} {}/{} ({} nodes)", visible / 1000, all / 1000, nodes[level]);
    }
    let _ = writeln!(out, "  trees {}/{}", trees[1] / 1000, trees[0] / 1000);
    let _ = writeln!(
        out,
        "window at chunk {} (y {}..{})",
        lod.window.origin,
        units(lod.window.origin.y * STRIDE as i32),
        units((lod.window.origin.y + WORLD_CHUNKS.y as i32) * STRIDE as i32),
    );
    // GPU pass times, when ATLAS_GPU_TIMES turned them on.
    let mut passes: Vec<(String, f64)> = diagnostics
        .iter()
        .filter(|d| d.path().as_str().ends_with("elapsed_gpu"))
        .filter_map(|d| Some((d.path().as_str().trim_start_matches("render/").trim_end_matches("/elapsed_gpu").to_string(), d.average()?)))
        .filter(|(_, ms)| *ms > 0.05)
        .collect();
    if passes.is_empty() {
        out.push_str("GPU pass times: run with --gpu-times");
    } else {
        passes.sort_by(|a, b| b.1.total_cmp(&a.1));
        let total: f64 = passes.iter().map(|p| p.1).sum();
        let _ = write!(out, "GPU {total:.1} ms:");
        for (name, ms) in passes {
            let _ = write!(out, "\n  {ms:5.2} ms  {name}");
        }
    }
    out
}
