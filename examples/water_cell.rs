//! One cell of terrain and water, for checking the water mesher case by case.
//!
//! ```text
//! cargo run --example water_cell
//! ```
//!
//! The cell walks the 256 marching-cubes cases. Case `N` is the solid mask:
//! bit `c` set means corner `c` is solid (`s = 15`), clear means empty
//! (`s = 0`), so `51` is `00110011`. The terrain's own table row is `!N`.
//! With rock at only 0 or 15, every terrain vertex is exactly halfway along
//! its edge.
//!
//! Water stands at one of three levels, filled to the level wherever it fits
//! (none under a floor, a full pocket under a ledge). Water is stored in
//! fifteenths of a cell, so the levels are the nearest to 0.25, 0.5 and 0.75:
//! 3.5/15, 7.5/15 and 11.5/15.
//!
//! - `←` / `→`: previous / next case
//! - type a case number (`0`–`255`) and press `Enter`; `Backspace` and `Esc`
//!   edit or clear it
//! - `↑` / `↓`: raise / lower the water (none, 0.233, 0.5, 0.767)
//! - `Shift` + `1`–`8`: select a corner (corner index + 1)
//! - `W` / `S`: more / less rock at the selected corner
//! - `E` / `D`: more / less water at the selected corner
//! - `R`: undo the edits, back to the case as generated
//! - `I`: toggle interpolation, `O`: toggle the shore overlap
//! - `C`: copy the cell to the clipboard (and print it), for bug reports
//! - drag to orbit, scroll to zoom
//!
//! With `WATER_CELL_SHOTS=<dir>` set, it instead steps through every case at
//! each of the three water levels, saves a screenshot of each into `<dir>`,
//! and exits.
//!
//! The terrain is drawn see-through brown, the water blue. Spheres mark the
//! corners (green solid, grey empty, yellow selected) with a blue bar for their
//! water. White markers are the water's own vertices on vertical edges (`V`),
//! orange ones its shoreline points (`F`); cyan lines are the vertical edges
//! carrying the surface.

use bevy::{
    color::palettes::css::{AQUA, BLUE, GRAY, LIME, ORANGE, WHITE, YELLOW},
    prelude::*,
    render::view::screenshot::{save_to_disk, Screenshot},
};
use bevy_panorbit_camera::{PanOrbitCamera, PanOrbitCameraPlugin};
use bevy_verse::voxel_terrain::{
    isosurface::{flying_edges, tables::VERTEX_POSITIONS, Surface, VoxelBuffer, S_MAX, marching_cubes},
    water::{
        debug::describe_cell,
        mesher::extract_with_overlap,
        tables::{VERT_EDGE, VERT_T},
        SHORE_OVERLAP, W_MAX,
    },
};

/// The water levels, as `b_lo + b_hi` on an open vertical edge: the surface
/// stands `(n − 7.5) / 15` up it, so 11, 15 and 19 are 3.5/15, 7.5/15 and
/// 11.5/15. `None` is no water.
const LEVELS: [Option<u8>; 4] = [None, Some(11), Some(15), Some(19)];

/// The level the demo starts at: 0.5.
const MID_LEVEL: usize = 2;

const CASES: usize = 256;

/// The cell for case `case` (the solid mask) with water at `level`: each
/// vertical edge filled to it from the bottom, the lower corner first, where
/// there is no rock in the way. A solid corner holds no water, so a level
/// under a floor leaves the edge dry, and under a ledge the pocket fills.
fn case_cell(case: u8, level: Option<u8>) -> ([u8; 8], [u8; 8]) {
    let solid = |c: usize| (case >> c) & 1 == 1;
    let s = std::array::from_fn(|c| if solid(c) { S_MAX } else { 0 });
    let mut w = [0; 8];
    if let Some(n) = level {
        for (lo, hi) in VERT_EDGE {
            if !solid(lo) {
                w[lo] = n.min(W_MAX);
            }
            if !solid(hi) {
                w[hi] = n.saturating_sub(W_MAX);
            }
        }
    }
    (s, w)
}

fn level_name(level: usize) -> String {
    match LEVELS[level] {
        None => "none".into(),
        Some(n) => format!("{:.3} ({}/15)", VERT_T[n as usize], n as f32 - 7.5),
    }
}

fn main() {
    let mut app = App::new();
    app.add_plugins((DefaultPlugins, PanOrbitCameraPlugin))
        .insert_resource(Demo::new())
        .add_systems(Startup, setup)
        .add_systems(Update, (input, rebuild, draw_gizmos, update_labels).chain());

    if let Ok(dir) = std::env::var("WATER_CELL_SHOTS") {
        std::fs::create_dir_all(&dir).expect("can create the screenshot directory");
        // Keep rendering at full rate while the window is in the background.
        app.insert_resource(bevy::winit::WinitSettings {
            focused_mode: bevy::winit::UpdateMode::Continuous,
            unfocused_mode: bevy::winit::UpdateMode::Continuous,
        })
        .insert_resource(Shots { dir, frame: 0 })
        .add_systems(Update, take_shots.after(update_labels));
    }
    app.run();
}

/// Screenshot mode: one shot per case and water level, then exit.
#[derive(Resource)]
struct Shots {
    dir: String,
    frame: u32,
}

/// Shot `i` is case `i % 256` at water level `1 + i / 256`.
fn shot_cell(i: usize) -> (usize, usize) {
    (i % CASES, 1 + i / CASES)
}

fn take_shots(
    mut commands: Commands,
    mut shots: ResMut<Shots>,
    mut demo: ResMut<Demo>,
    mut exit: EventWriter<AppExit>,
) {
    // Give each cell time to rebuild and render before the shot, and the
    // shot time to land before moving on.
    const SETTLE: u32 = 20;
    let total = CASES * (LEVELS.len() - 1);
    shots.frame += 1;
    if shots.frame == 1 {
        let (case, level) = shot_cell(0);
        demo.load(case, level);
    }
    if shots.frame % SETTLE != 0 {
        return;
    }
    let shot = (shots.frame / SETTLE) as usize - 1;
    if shot >= total {
        exit.write(AppExit::Success);
        return;
    }
    let path = format!("{}/case_{:03}_level_{}.png", shots.dir, demo.case, demo.level);
    commands.spawn(Screenshot::primary_window()).observe(save_to_disk(path));
    if shot + 1 < total {
        let (case, level) = shot_cell(shot + 1);
        demo.load(case, level);
    }
}

#[derive(Resource)]
struct Demo {
    /// The marching-cubes case: the solid mask.
    case: usize,
    /// Index into [`LEVELS`].
    level: usize,
    s: [u8; 8],
    w: [u8; 8],
    selected: usize,
    /// Digits typed toward a case number, not yet entered.
    typed: String,
    interpolate: bool,
    overlap: bool,
    dirty: bool,
    /// The last water mesh, for the markers.
    water: Surface,
    /// Held for the app's lifetime: on X11 and Wayland the copied text lives
    /// only as long as its owner. `None` if there is no clipboard.
    clipboard: Option<arboard::Clipboard>,
    /// The last copy's or case entry's outcome, shown in the panel.
    message: Option<String>,
}

impl Demo {
    fn new() -> Self {
        let mut demo = Demo {
            case: 0,
            level: MID_LEVEL,
            s: [0; 8],
            w: [0; 8],
            selected: 0,
            typed: String::new(),
            interpolate: true,
            overlap: true,
            dirty: true,
            water: Surface::default(),
            clipboard: arboard::Clipboard::new().ok(),
            message: None,
        };
        demo.load(0, MID_LEVEL);
        demo
    }

    fn load(&mut self, case: usize, level: usize) {
        self.case = case % CASES;
        self.level = level.min(LEVELS.len() - 1);
        (self.s, self.w) = self.generated();
        self.dirty = true;
        self.message = None;
    }

    /// The cell as the case and level make it, before any edits.
    fn generated(&self) -> ([u8; 8], [u8; 8]) {
        case_cell(self.case as u8, LEVELS[self.level])
    }

    /// Whether the corners still match the case, or have been edited.
    fn edited(&self) -> bool {
        (self.s, self.w) != self.generated()
    }

    /// The cell's name, as the panel and the bug report show it.
    fn title(&self) -> String {
        format!(
            "case {} (solid {:08b}, table row {})  water {}{}",
            self.case,
            self.case,
            !(self.case as u8),
            level_name(self.level),
            if self.edited() { "  (edited)" } else { "" },
        )
    }

    /// The cell as text to paste into a bug report: the arrays go straight
    /// into a preset.
    fn report(&self) -> String {
        let (solid, water) = self.buffers();
        let info = describe_cell(&solid, &water, (0, 0, 0), self.interpolate);
        format!(
            "water_cell: {}\n\
             s: {:?}\n\
             w: {:?}\n\
             S {:08b}  O {:08b}  M {:08b}  Q {:04b}  triangles {}\n\
             interpolate {}  overlap {}",
            self.title(),
            self.s,
            self.w,
            info.solid,
            info.inside,
            info.wet,
            info.surface_slots,
            self.water.triangle_count(),
            self.interpolate,
            self.overlap,
        )
    }

    fn copy(&mut self) {
        let report = self.report();
        println!("{report}");
        let result = match self.clipboard.as_mut() {
            Some(clipboard) => clipboard.set_text(report).map_err(|e| e.to_string()),
            None => Err("no clipboard".into()),
        };
        self.message = Some(match result {
            Ok(()) => "copied to the clipboard".into(),
            Err(e) => format!("not copied ({e}); printed to the terminal"),
        });
    }

    /// Goes to the typed case number, if it is one.
    fn enter(&mut self) {
        let typed = std::mem::take(&mut self.typed);
        match typed.parse::<usize>() {
            Ok(case) if case < CASES => self.load(case, self.level),
            _ if typed.is_empty() => {}
            _ => self.message = Some(format!("no case {typed}: cases run 0-255")),
        }
    }

    fn buffers(&self) -> (VoxelBuffer, VoxelBuffer) {
        (
            VoxelBuffer::from_samples(self.s.to_vec(), 2),
            VoxelBuffer::from_samples(self.w.to_vec(), 2),
        )
    }
}

#[derive(Resource)]
struct Handles {
    terrain: Entity,
    water: Entity,
}

#[derive(Component)]
struct Panel;

#[derive(Component)]
struct CornerLabel(usize);

fn setup(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    commands.spawn((
        Transform::from_xyz(2.4, 2.0, 2.8),
        PanOrbitCamera {
            focus: Vec3::splat(0.5),
            ..default()
        },
    ));
    commands.insert_resource(AmbientLight {
        brightness: 600.0,
        ..default()
    });
    commands.spawn((
        DirectionalLight {
            illuminance: 4000.0,
            ..default()
        },
        Transform::from_xyz(1.0, 3.0, 2.0).looking_at(Vec3::ZERO, Vec3::Y),
    ));

    let terrain = commands
        .spawn((
            Mesh3d(meshes.add(Mesh::from(Cuboid::default()))),
            MeshMaterial3d(materials.add(StandardMaterial {
                base_color: Color::srgba(0.55, 0.4, 0.25, 0.55),
                alpha_mode: AlphaMode::Opaque,
                cull_mode: None,
                double_sided: true,
                ..default()
            })),
        ))
        .id();
    let water = commands
        .spawn((
            Mesh3d(meshes.add(Mesh::from(Cuboid::default()))),
            MeshMaterial3d(materials.add(StandardMaterial {
                base_color: Color::srgba(0.15, 0.45, 0.95, 0.7),
                alpha_mode: AlphaMode::Blend,
                cull_mode: None,
                double_sided: true,
                ..default()
            })),
        ))
        .id();
    commands.insert_resource(Handles { terrain, water });

    commands.spawn((
        Text::new(""),
        TextFont {
            font_size: 15.0,
            ..default()
        },
        Node {
            position_type: PositionType::Absolute,
            bottom: Val::Px(10.0),
            left: Val::Px(10.0),
            ..default()
        },
        Panel,
    ));
    for c in 0..8 {
        commands.spawn((
            Text::new(""),
            TextFont {
                font_size: 13.0,
                ..default()
            },
            Node {
                position_type: PositionType::Absolute,
                ..default()
            },
            CornerLabel(c),
        ));
    }
}

fn input(keys: Res<ButtonInput<KeyCode>>, mut demo: ResMut<Demo>) {
    if keys.just_pressed(KeyCode::ArrowRight) {
        let (next, level) = (demo.case + 1, demo.level);
        demo.load(next, level);
    }
    if keys.just_pressed(KeyCode::ArrowLeft) {
        let (previous, level) = (demo.case + CASES - 1, demo.level);
        demo.load(previous, level);
    }
    if keys.just_pressed(KeyCode::ArrowUp) && demo.level + 1 < LEVELS.len() {
        let (case, level) = (demo.case, demo.level + 1);
        demo.load(case, level);
    }
    if keys.just_pressed(KeyCode::ArrowDown) && demo.level > 0 {
        let (case, level) = (demo.case, demo.level - 1);
        demo.load(case, level);
    }

    // Digits type a case number; with Shift, 1-8 select a corner instead.
    let shift = keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]);
    let digits = [
        (KeyCode::Digit0, KeyCode::Numpad0),
        (KeyCode::Digit1, KeyCode::Numpad1),
        (KeyCode::Digit2, KeyCode::Numpad2),
        (KeyCode::Digit3, KeyCode::Numpad3),
        (KeyCode::Digit4, KeyCode::Numpad4),
        (KeyCode::Digit5, KeyCode::Numpad5),
        (KeyCode::Digit6, KeyCode::Numpad6),
        (KeyCode::Digit7, KeyCode::Numpad7),
        (KeyCode::Digit8, KeyCode::Numpad8),
        (KeyCode::Digit9, KeyCode::Numpad9),
    ];
    for (d, (key, numpad)) in digits.into_iter().enumerate() {
        if shift && keys.just_pressed(key) && (1..=8).contains(&d) {
            demo.selected = d - 1;
        } else if (!shift && keys.just_pressed(key)) || keys.just_pressed(numpad) {
            if demo.typed.len() < 3 {
                demo.typed.push(char::from(b'0' + d as u8));
            }
        }
    }
    if keys.any_just_pressed([KeyCode::Enter, KeyCode::NumpadEnter]) {
        demo.enter();
    }
    if keys.just_pressed(KeyCode::Backspace) {
        demo.typed.pop();
    }
    if keys.just_pressed(KeyCode::Escape) {
        demo.typed.clear();
    }

    // Rock and water share the slab: s + w <= S_MAX.
    let c = demo.selected;
    let (s, w) = (demo.s[c], demo.w[c]);
    let edit = if keys.just_pressed(KeyCode::KeyW) && s + w < S_MAX {
        Some((s + 1, w))
    } else if keys.just_pressed(KeyCode::KeyS) && s > 0 {
        Some((s - 1, w))
    } else if keys.just_pressed(KeyCode::KeyE) && s + w < S_MAX {
        Some((s, w + 1))
    } else if keys.just_pressed(KeyCode::KeyD) && w > 0 {
        Some((s, w - 1))
    } else {
        None
    };
    if let Some((s, w)) = edit {
        demo.s[c] = s;
        demo.w[c] = w;
        demo.dirty = true;
        demo.message = None;
    }
    if keys.just_pressed(KeyCode::KeyR) {
        let (case, level) = (demo.case, demo.level);
        demo.load(case, level);
    }

    if keys.just_pressed(KeyCode::KeyC) {
        demo.copy();
    }

    if keys.just_pressed(KeyCode::KeyI) {
        demo.interpolate = !demo.interpolate;
        demo.dirty = true;
    }
    if keys.just_pressed(KeyCode::KeyO) {
        demo.overlap = !demo.overlap;
        demo.dirty = true;
    }
}

fn rebuild(
    mut demo: ResMut<Demo>,
    handles: Res<Handles>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut query: Query<(&mut Mesh3d, &mut Visibility)>,
) {
    if !demo.dirty {
        return;
    }
    demo.dirty = false;

    let (solid, water) = demo.buffers();
    let terrain = marching_cubes::extract(&solid, demo.interpolate);
    let overlap = if demo.overlap { SHORE_OVERLAP } else { 0.0 };
    let water_surface = extract_with_overlap(&solid, &water, demo.interpolate, overlap);
    demo.water = water_surface.clone();

    for (entity, surface) in [(handles.terrain, terrain), (handles.water, water_surface)] {
        let Ok((mut mesh, mut visibility)) = query.get_mut(entity) else {
            continue;
        };
        if surface.is_empty() {
            *visibility = Visibility::Hidden;
            continue;
        }
        *visibility = Visibility::Inherited;
        // A new asset each time, not the old one changed in place: editing it
        // in place flickered now and then, which looked like Bevy re-uploading
        // the mesh.
        mesh.0 = meshes.add(surface.into_mesh());
    }
}

fn draw_gizmos(demo: Res<Demo>, mut gizmos: Gizmos) {
    gizmos.cuboid(Transform::from_translation(Vec3::splat(0.5)), GRAY);

    let (solid, water) = demo.buffers();
    let info = describe_cell(&solid, &water, (0, 0, 0), demo.interpolate);

    for c in 0..8 {
        let p = VERTEX_POSITIONS[c];
        let colour = if c == demo.selected {
            YELLOW
        } else if info.solid >> c & 1 == 1 {
            LIME
        } else {
            GRAY
        };
        gizmos.sphere(p, if c == demo.selected { 0.05 } else { 0.035 }, colour);
        if demo.w[c] > 0 {
            let bar = Vec3::new(0.06, 0.0, 0.06);
            let top = Vec3::Y * (demo.w[c] as f32 / S_MAX as f32) * 0.45;
            gizmos.line(p + bar, p + bar + top, BLUE);
        }
    }

    for k in 0..4 {
        if info.surface_slots >> k & 1 == 1 {
            let (lo, hi) = VERT_EDGE[k];
            gizmos.line(VERTEX_POSITIONS[lo], VERTEX_POSITIONS[hi], AQUA);
        }
    }

    for &p in &demo.water.positions {
        let on_vertical_edge = p.x.fract() == 0.0 && p.z.fract() == 0.0;
        let colour = if on_vertical_edge { WHITE } else { ORANGE };
        gizmos.sphere(p, 0.02, colour);
    }
}

fn update_labels(
    demo: Res<Demo>,
    camera: Query<(&Camera, &GlobalTransform)>,
    mut panel: Query<&mut Text, (With<Panel>, Without<CornerLabel>)>,
    mut labels: Query<(&CornerLabel, &mut Text, &mut Node), Without<Panel>>,
) {
    let (solid, water) = demo.buffers();
    let info = describe_cell(&solid, &water, (0, 0, 0), demo.interpolate);

    if let Ok(mut text) = panel.single_mut() {
        let mask = |m: u8| format!("{m:08b}");
        let typed = if demo.typed.is_empty() {
            String::new()
        } else {
            format!("go to case: {}_   (Enter)", demo.typed)
        };
        text.0 = format!(
            "{}\n{}\n\n\
             S (solid)  {}\n\
             O (inside) {}\n\
             M (wet)    {}\n\
             Q (slots)  {:04b}   triangles {}\n\
             interpolate {}   overlap {}   {}\n\n\
             <- -> case   0-9 Enter go to case   up/down water   Shift+1-8 corner   \
             W/S rock   E/D water   R reset   I interpolate   O overlap   C copy",
            demo.title(),
            typed,
            mask(info.solid),
            mask(info.inside),
            mask(info.wet),
            info.surface_slots,
            demo.water.triangle_count(),
            demo.interpolate,
            demo.overlap,
            demo.message.as_deref().unwrap_or(""),
        );
    }

    let Ok((camera, transform)) = camera.single() else {
        return;
    };
    for (label, mut text, mut node) in &mut labels {
        let c = label.0;
        let Ok(at) = camera.world_to_viewport(transform, VERTEX_POSITIONS[c]) else {
            continue;
        };
        node.left = Val::Px(at.x + 8.0);
        node.top = Val::Px(at.y - 8.0);
        text.0 = format!("{c}: s {} w {}  b {}", demo.s[c], demo.w[c], info.bottom_fill[c]);
    }
}
