//! One cell of terrain and its moving-water film (`docs/moving-water.md`),
//! configuration by configuration: which corners are rock, which empty
//! corners hold water and whether it flows or falls. The film is
//! `water::film::mesh`: the cell's own marching-cubes triangles, each
//! vertex slid along its grid edge toward the wet empty corner; ceilings
//! stay dry, falling water clings to walls, a falling corner with nothing
//! to cling to hangs as a sheet.
//!
//! cargo run --release --example water_cell                  # a window
//! cargo run --release --example water_cell -- --headless [out_dir]
//!
//! Window: ←/→ configuration, ↑/↓ water level, Space sweeps it, drag to
//! orbit, scroll to zoom, Esc quits. Headless writes `cases.png` (every
//! configuration) and `levels.png` (three at eight levels) into out_dir.
//!
//! Markers: corners green (rock), grey (empty, dry), blue (flowing water),
//! cyan (falling water); film vertices white, orange where it fades out.

use bevy::{
    app::{AppExit, ScheduleRunnerPlugin},
    asset::RenderAssetUsages,
    prelude::*,
    render::{
        camera::RenderTarget,
        mesh::{Indices, PrimitiveTopology},
        render_resource::{Extent3d, PipelineCache, TextureDimension, TextureFormat, TextureUsages},
        view::{
            screenshot::{Screenshot, ScreenshotCaptured},
            RenderLayers,
        },
        Render, RenderApp, RenderPlugin, RenderSet,
    },
    ui::UiTargetCamera,
    window::ExitCondition,
    winit::WinitPlugin,
};
use bevy_panorbit_camera::{PanOrbitCamera, PanOrbitCameraPlugin};
use bevy_verse::voxel_terrain::{
    isosurface::{flying_edges, Material, Sample, VoxelBuffer},
    water::{
        film::mesh as film_mesh,
        render::water_bevy_mesh,
        sim::{Ground, Water, WaterSim},
    },
};
use std::sync::{
    atomic::{AtomicU32, Ordering},
    Arc, Mutex,
};
use std::time::Duration;

/// Water at a corner.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Wet {
    Dry,
    Flowing,
    Falling,
}

#[derive(Clone, Debug)]
struct Case {
    name: String,
    /// Bit i: corner i is rock.
    solid: u8,
    water: [Wet; 8],
    /// Flowing water's level, as a share of full.
    level: f32,
}

const FULL: u8 = 8;

impl Case {
    /// The cell as a 2³ buffer, crossings off the middle a little.
    fn buffer(&self) -> VoxelBuffer {
        VoxelBuffer::from_fn(2, |x, y, z| {
            let i = x + 2 * y + 4 * z;
            let d = if self.solid >> i & 1 == 1 { 190 + 20 * (i as u8 % 3) } else { 40 + 15 * (i as u8 % 4) };
            Sample::new(d, Material::Stone)
        })
    }

    fn sim(&self, g: &VoxelBuffer) -> WaterSim {
        let mut sim = WaterSim::new(g.extent(), FULL - 1);
        let level = ((self.level * FULL as f32).round() as u8).clamp(1, FULL - 1);
        for i in 0..8 {
            let c = IVec3::new(i & 1, i >> 1 & 1, i >> 2 & 1);
            match self.water[i as usize] {
                Wet::Dry => {}
                Wet::Flowing => sim.place(c, if level >= FULL - 1 { Water::Source } else { Water::Flowing(level) }),
                Wet::Falling => sim.place(c, Water::Falling),
            }
        }
        sim
    }

    fn at(&self, level: f32) -> Case {
        Case { level, ..self.clone() }
    }
}

/// Corner masks: bottom 0,1,4,5; top 2,3,6,7.
const BOTTOM: u8 = 0b0011_0011;
const TOP: u8 = 0b1100_1100;

fn cases() -> Vec<Case> {
    let mut v = Vec::new();
    // Water at every empty corner of `solid`, flowing or falling.
    let mut add = |name: &str, solid: u8, wet: &[usize], state: Wet| {
        let mut water = [Wet::Dry; 8];
        for &i in wet {
            assert!(solid >> i & 1 == 0, "{name}: water at rock corner {i}");
            water[i] = state;
        }
        v.push(Case { name: name.to_string(), solid, water, level: 0.6 });
    };
    let empty = |solid: u8| (0..8).filter(|i| solid >> i & 1 == 0).collect::<Vec<_>>();
    add("floor, flowing", BOTTOM, &empty(BOTTOM), Wet::Flowing);
    add("floor, one top corner wet", BOTTOM, &[7], Wet::Flowing);
    add("floor, two top corners wet", BOTTOM, &[6, 7], Wet::Flowing);
    add("floor, three top corners wet", BOTTOM, &[3, 6, 7], Wet::Flowing);
    add("slope: floor + rock at corner 2", BOTTOM | 1 << 2, &empty(BOTTOM | 1 << 2), Wet::Flowing);
    add("steep slope: rock 0 1 4 5 2 6", BOTTOM | 1 << 2 | 1 << 6, &empty(BOTTOM | 1 << 2 | 1 << 6), Wet::Flowing);
    let wall = 0b0101_0101; // x = 0 side
    add("wall (x0 rock), flowing: meniscus", wall, &empty(wall), Wet::Flowing);
    add("wall (x0 rock), falling: runs down it", wall, &empty(wall), Wet::Falling);
    add("ceiling (top rock), flowing: dry", TOP, &empty(TOP), Wet::Flowing);
    add("ceiling (top rock), falling: no hold, a sheet", TOP, &empty(TOP), Wet::Falling);
    add("floor nub (rock corner 0), flowing", 1, &empty(1), Wet::Flowing);
    add("hanging nub (rock corner 7), falling", 1 << 7, &empty(1 << 7), Wet::Falling);
    let g = !(1u8 | 1 << 7);
    add("case g: only 0 and 7 empty, water at 7", g, &[7], Wet::Flowing);
    add("case g: only 0 and 7 empty, water at 0", g, &[0], Wet::Falling);
    let inv = 1u8 | 1 << 7;
    add("inverse: rock 0 and 7, flowing everywhere", inv, &empty(inv), Wet::Flowing);
    add("inverse: rock 0 and 7, falling everywhere", inv, &empty(inv), Wet::Falling);
    let saddle = !(1u8 | 1 << 1 | 1 << 3 | 1 << 4); // case 27: empties 0 1 3 4
    add("saddle (case 27), flowing", saddle, &empty(saddle), Wet::Flowing);
    let pinch = 1u8 | 1 << 1 | 1 << 4 | 1 << 5 | 1 << 2 | 1 << 7; // top face: 3, 6 empty diagonal
    add("diagonal pinch on top (3, 6 empty)", pinch, &empty(pinch), Wet::Flowing);
    add("diagonal pinch, only 3 wet", pinch, &[3], Wet::Flowing);
    add("tunnel slot (rock top and bottom at x0)", 0b0101_0101 | 1 << 1 | 1 << 5, &empty(0b0101_0101 | 1 << 1 | 1 << 5), Wet::Flowing);
    v
}

/// Configurations swept through the levels in `levels.png`.
const SWEPT: [&str; 3] = ["slope: floor", "wall (x0 rock), falling", "inverse: rock 0 and 7, flowing"];
const LEVELS: [f32; 8] = [0.13, 0.25, 0.38, 0.5, 0.63, 0.75, 0.88, 1.0];

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--headless") {
        let out = args.iter().find(|a| *a != "--headless").cloned().unwrap_or_else(|| "/tmp/claude-1000/s/515559327372/scratchpad/water_cell".into());
        headless(out);
    } else {
        windowed();
    }
}

#[derive(Resource)]
struct Look {
    terrain: Handle<StandardMaterial>,
    water: Handle<StandardMaterial>,
    solid: Handle<StandardMaterial>,
    empty: Handle<StandardMaterial>,
    shore: Handle<StandardMaterial>,
    flowing: Handle<StandardMaterial>,
    falling: Handle<StandardMaterial>,
    column: Handle<StandardMaterial>,
    edge: Handle<StandardMaterial>,
    sphere: Handle<Mesh>,
    bar: Handle<Mesh>,
}

fn make_look(meshes: &mut Assets<Mesh>, materials: &mut Assets<StandardMaterial>) -> Look {
    let unlit = |c: Color| StandardMaterial { base_color: c, unlit: true, ..default() };
    Look {
        terrain: materials.add(StandardMaterial {
            base_color: Color::srgba(0.55, 0.42, 0.3, 0.8),
            alpha_mode: AlphaMode::Blend,
            cull_mode: None,
            double_sided: true,
            perceptual_roughness: 0.9,
            ..default()
        }),
        water: materials.add(StandardMaterial {
            base_color: Color::srgba(0.15, 0.45, 0.95, 0.85),
            alpha_mode: AlphaMode::Blend,
            cull_mode: None,
            double_sided: true,
            perceptual_roughness: 0.2,
            ..default()
        }),
        solid: materials.add(unlit(Color::srgb(0.2, 0.8, 0.25))),
        empty: materials.add(unlit(Color::srgb(0.6, 0.6, 0.6))),
        shore: materials.add(unlit(Color::srgb(1.0, 0.55, 0.1))),
        flowing: materials.add(unlit(Color::srgb(0.1, 0.3, 1.0))),
        falling: materials.add(unlit(Color::srgb(0.1, 0.9, 1.0))),
        column: materials.add(unlit(Color::WHITE)),
        edge: materials.add(unlit(Color::srgb(0.15, 0.15, 0.2))),
        sphere: meshes.add(Sphere::new(1.0).mesh().ico(2).unwrap()),
        bar: meshes.add(Cuboid::new(1.0, 1.0, 1.0)),
    }
}

fn to_mesh(positions: Vec<Vec3>, normals: Vec<Vec3>, indices: Vec<u32>) -> Mesh {
    Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default())
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
        .with_inserted_indices(Indices::U32(indices))
}

/// Spawns the cell of `case` under a root on `layer`; returns the root and
/// whether the surface closed, its triangle count.
fn spawn_cell(commands: &mut Commands, meshes: &mut Assets<Mesh>, look: &Look, case: &Case, layer: usize) -> (Entity, bool, usize) {
    let layer = RenderLayers::layer(layer);
    let buffer = case.buffer();
    let terrain = flying_edges::mesh(&buffer, &flying_edges::MeshOptions { owned: None });
    let sim = case.sim(&buffer);
    let water = film_mesh(&sim, &buffer, IVec3::ZERO, IVec3::splat(2));
    let ok = true;
    let root = commands.spawn((Transform::default(), Visibility::default())).id();
    let child = |commands: &mut Commands, b: (Mesh3d, MeshMaterial3d<StandardMaterial>, Transform)| {
        let e = commands.spawn((b, layer.clone())).id();
        commands.entity(root).add_child(e);
    };
    if !terrain.indices.is_empty() {
        child(commands, (Mesh3d(meshes.add(to_mesh(terrain.positions, terrain.normals, terrain.indices))), MeshMaterial3d(look.terrain.clone()), Transform::default()));
    }
    if !water.indices.is_empty() {
        // Plain blue here (the material's), not the game's water shading:
        // the vertex colours carry the shader's data.
        let mut mesh = water_bevy_mesh(&water, Vec3::ZERO);
        mesh.remove_attribute(Mesh::ATTRIBUTE_COLOR);
        child(commands, (Mesh3d(meshes.add(mesh)), MeshMaterial3d(look.water.clone()), Transform::default()));
    }
    for i in 0..8 {
        let p = Vec3::new((i & 1) as f32, (i >> 1 & 1) as f32, (i >> 2 & 1) as f32);
        let solid = buffer.get(i & 1, i >> 1 & 1, i >> 2 & 1).is_solid();
        let m = match (solid, case.water[i]) {
            (true, _) => &look.solid,
            (false, Wet::Dry) => &look.empty,
            (false, Wet::Flowing) => &look.flowing,
            (false, Wet::Falling) => &look.falling,
        };
        child(commands, (Mesh3d(look.sphere.clone()), MeshMaterial3d(m.clone()), Transform::from_translation(p).with_scale(Vec3::splat(0.035))));
    }
    for (k, &p) in water.positions.iter().enumerate() {
        let m = if water.alpha[k] > 0.5 { &look.column } else { &look.shore };
        child(commands, (Mesh3d(look.sphere.clone()), MeshMaterial3d(m.clone()), Transform::from_translation(p).with_scale(Vec3::splat(0.022))));
    }
    // The cell's twelve edges.
    for axis in 0..3 {
        for k in 0..4 {
            let (a, b) = ((axis + 1) % 3, (axis + 2) % 3);
            let mut c = Vec3::splat(0.0);
            c[axis] = 0.5;
            c[a] = (k & 1) as f32;
            c[b] = (k >> 1) as f32;
            let mut s = Vec3::splat(0.008);
            s[axis] = 1.0;
            child(commands, (Mesh3d(look.bar.clone()), MeshMaterial3d(look.edge.clone()), Transform::from_translation(c).with_scale(s)));
        }
    }
    (root, ok, water.triangles())
}

fn describe(case: &Case, _ok: bool, tris: usize) -> String {
    let corners: String = (0..8)
        .map(|i| match (case.solid >> i & 1 == 1, case.water[i]) {
            (true, _) => '#',
            (false, Wet::Dry) => '.',
            (false, Wet::Flowing) => '~',
            (false, Wet::Falling) => '|',
        })
        .collect();
    format!("{}\ncorners 0-7: {corners}  (# rock . dry ~ flowing | falling)\nlevel {:.2}  |  {tris} water triangles", case.name, case.level)
}

const EYE: Vec3 = Vec3::new(1.9, 1.75, 2.35);
const FOCUS: Vec3 = Vec3::new(0.5, 0.4, 0.5);

fn lights(commands: &mut Commands, layers: RenderLayers) {
    commands.spawn((
        DirectionalLight { illuminance: 7000.0, shadows_enabled: false, ..default() },
        Transform::from_xyz(-1.0, 3.0, 2.0).looking_at(Vec3::new(0.5, 0.0, 0.5), Vec3::Y),
        layers,
    ));
    commands.insert_resource(AmbientLight { color: Color::WHITE, brightness: 700.0, ..default() });
}

// ---- window ----

#[derive(Resource)]
struct Viewer {
    cases: Vec<Case>,
    index: usize,
    /// Mean level, or None for the case's own.
    level: Option<f32>,
    sweep: Option<f32>,
    root: Option<Entity>,
    dirty: bool,
}

#[derive(Component)]
struct Hud;

fn windowed() {
    App::new()
        .insert_resource(ClearColor(Color::srgb(0.62, 0.75, 0.9)))
        .add_plugins(DefaultPlugins.set(WindowPlugin { primary_window: Some(Window { title: "water cell".into(), ..default() }), ..default() }))
        .add_plugins(PanOrbitCameraPlugin)
        .insert_resource(Viewer { cases: cases(), index: 0, level: None, sweep: None, root: None, dirty: true })
        .add_systems(Startup, setup_window)
        .add_systems(Update, view_input)
        .run();
}

fn setup_window(mut commands: Commands, mut meshes: ResMut<Assets<Mesh>>, mut materials: ResMut<Assets<StandardMaterial>>) {
    commands.insert_resource(make_look(&mut meshes, &mut materials));
    commands.spawn((Camera3d::default(), Transform::from_translation(EYE).looking_at(FOCUS, Vec3::Y), PanOrbitCamera { focus: FOCUS, ..default() }, RenderLayers::layer(1)));
    lights(&mut commands, RenderLayers::layer(1));
    commands.spawn((
        Text::new(""),
        TextFont { font_size: 15.0, ..default() },
        TextColor(Color::BLACK),
        Node { position_type: PositionType::Absolute, left: Val::Px(10.0), top: Val::Px(8.0), ..default() },
        Hud,
    ));
}

fn view_input(
    mut commands: Commands,
    keys: Res<ButtonInput<KeyCode>>,
    time: Res<Time>,
    mut viewer: ResMut<Viewer>,
    mut meshes: ResMut<Assets<Mesh>>,
    look: Option<Res<Look>>,
    mut hud: Query<&mut Text, With<Hud>>,
    mut exit: EventWriter<AppExit>,
) {
    let Some(look) = look else { return };
    let n = viewer.cases.len();
    if keys.just_pressed(KeyCode::Escape) {
        exit.write(AppExit::Success);
    }
    if keys.just_pressed(KeyCode::ArrowRight) {
        viewer.index = (viewer.index + 1) % n;
        viewer.level = None;
        viewer.dirty = true;
    }
    if keys.just_pressed(KeyCode::ArrowLeft) {
        viewer.index = (viewer.index + n - 1) % n;
        viewer.level = None;
        viewer.dirty = true;
    }
    let current = viewer.level.unwrap_or(viewer.cases[viewer.index].level);
    for (key, step) in [(KeyCode::ArrowUp, 1.0 / 8.0), (KeyCode::ArrowDown, -1.0 / 8.0)] {
        if keys.just_pressed(key) {
            viewer.level = Some((current + step).clamp(1.0 / 8.0, 1.0));
            viewer.sweep = None;
            viewer.dirty = true;
        }
    }
    if keys.just_pressed(KeyCode::Space) {
        viewer.sweep = if viewer.sweep.is_some() { None } else { Some(0.0) };
    }
    if let Some(t) = viewer.sweep.as_mut() {
        *t += time.delta_secs();
        let phase = (*t / 6.0).fract();
        let l = 0.03 + 0.95 * (1.0 - (phase * 2.0 - 1.0).abs());
        viewer.level = Some(l);
        viewer.dirty = true;
    }
    if !viewer.dirty {
        return;
    }
    viewer.dirty = false;
    if let Some(root) = viewer.root.take() {
        commands.entity(root).despawn();
    }
    let case = match viewer.level {
        Some(l) => viewer.cases[viewer.index].at(l),
        None => viewer.cases[viewer.index].clone(),
    };
    let (root, ok, tris) = spawn_cell(&mut commands, &mut meshes, &look, &case, 1);
    viewer.root = Some(root);
    for mut text in &mut hud {
        text.0 = format!(
            "{}/{n}  {}\n←/→ configuration | ↑/↓ level | Space sweep | drag orbit | scroll zoom | Esc quit",
            viewer.index + 1,
            describe(&case, ok, tris)
        );
    }
}

// ---- headless ----

const W: u32 = 420;
const H: u32 = 300;
const PRE_ROLL: u32 = 3;

#[derive(Resource, Clone, Default)]
struct Ready(Arc<AtomicU32>);

fn count_ready(cache: Res<PipelineCache>, ready: Res<Ready>) {
    if cache.waiting_pipelines().next().is_none() {
        ready.0.fetch_add(1, Ordering::Relaxed);
    } else {
        ready.0.store(0, Ordering::Relaxed);
    }
}

/// The sheets to write: name, shots across, the shots' targets.
#[derive(Resource, Default)]
struct Sheets {
    out: String,
    sheets: Vec<(String, usize, Vec<Handle<Image>>)>,
    taken: bool,
}

fn headless(out: String) {
    std::fs::create_dir_all(&out).unwrap();
    let ready = Ready::default();
    let mut app = App::new();
    app.insert_resource(ClearColor(Color::srgb(0.62, 0.75, 0.9)))
        .add_plugins(
            DefaultPlugins
                .set(WindowPlugin { primary_window: None, exit_condition: ExitCondition::DontExit, ..default() })
                .set(RenderPlugin { synchronous_pipeline_compilation: true, ..default() })
                .disable::<WinitPlugin>(),
        )
        .add_plugins(ScheduleRunnerPlugin::run_loop(Duration::ZERO))
        .insert_resource(Sheets { out, ..default() })
        .insert_resource(ready.clone())
        .add_systems(Startup, setup_headless)
        .add_systems(Update, capture);
    app.sub_app_mut(RenderApp).insert_resource(ready).add_systems(Render, count_ready.in_set(RenderSet::Cleanup));
    app.run();
}

fn setup_headless(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut images: ResMut<Assets<Image>>,
    mut sheets: ResMut<Sheets>,
) {
    let look = make_look(&mut meshes, &mut materials);
    let all = cases();
    let mut layer = 0;
    let mut layers = vec![];
    let mut shoot = |commands: &mut Commands, images: &mut Assets<Image>, case: &Case| {
        layer += 1;
        layers.push(layer);
        let (_, ok, tris) = spawn_cell(commands, &mut meshes, &look, case, layer);
        if !ok {
            warn!("{}: the cut didn't close", case.name);
        }
        let mut image = Image::new_fill(Extent3d { width: W, height: H, depth_or_array_layers: 1 }, TextureDimension::D2, &[0; 4], TextureFormat::Rgba8UnormSrgb, default());
        image.texture_descriptor.usage |= TextureUsages::COPY_SRC | TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING;
        let target = images.add(image);
        let camera = commands
            .spawn((
                Camera3d::default(),
                Camera { target: RenderTarget::Image(target.clone().into()), ..default() },
                Transform::from_translation(EYE).looking_at(FOCUS, Vec3::Y),
                RenderLayers::layer(layer),
            ))
            .id();
        commands.spawn((
            Text::new(describe(case, ok, tris)),
            TextFont { font_size: 11.0, ..default() },
            TextColor(Color::BLACK),
            Node { position_type: PositionType::Absolute, left: Val::Px(6.0), top: Val::Px(4.0), ..default() },
            UiTargetCamera(camera),
        ));
        target
    };
    let shots: Vec<_> = all.iter().map(|c| shoot(&mut commands, &mut images, c)).collect();
    let mut sweeps = vec![];
    for name in SWEPT {
        let case = all.iter().find(|c| c.name.starts_with(name)).unwrap_or_else(|| panic!("no case {name}"));
        for l in LEVELS {
            sweeps.push(shoot(&mut commands, &mut images, &case.at(l)));
        }
    }
    sheets.sheets = vec![("cases".into(), 5, shots), ("levels".into(), LEVELS.len(), sweeps)];
    lights(&mut commands, RenderLayers::from_layers(&layers));
    commands.insert_resource(look);
}

fn capture(mut commands: Commands, mut sheets: ResMut<Sheets>, ready: Res<Ready>) {
    if sheets.taken || ready.0.load(Ordering::Relaxed) < PRE_ROLL {
        return;
    }
    sheets.taken = true;
    let total: usize = sheets.sheets.iter().map(|s| s.2.len()).sum();
    let left = Arc::new(AtomicU32::new(total as u32));
    for (name, across, targets) in sheets.sheets.clone() {
        let path = format!("{}/{name}.png", sheets.out);
        let shots: Arc<Mutex<Vec<Option<Vec<u8>>>>> = Arc::new(Mutex::new(vec![None; targets.len()]));
        for (i, target) in targets.into_iter().enumerate() {
            let (shots, path, left) = (shots.clone(), path.clone(), left.clone());
            commands.spawn(Screenshot::image(target)).observe(move |trigger: Trigger<ScreenshotCaptured>, mut exit: EventWriter<AppExit>| {
                let rgba = trigger.event().0.clone().try_into_dynamic().expect("format").to_rgba8().into_raw();
                let mut shots = shots.lock().unwrap();
                shots[i] = Some(rgba);
                if shots.iter().all(Option::is_some) {
                    write_sheet(&path, &shots, across);
                }
                if left.fetch_sub(1, Ordering::Relaxed) == 1 {
                    exit.write(AppExit::Success);
                }
            });
        }
    }
}

impl Clone for Sheets {
    fn clone(&self) -> Self {
        Sheets { out: self.out.clone(), sheets: self.sheets.clone(), taken: self.taken }
    }
}

fn write_sheet(path: &str, shots: &[Option<Vec<u8>>], across: usize) {
    let rows = shots.len().div_ceil(across);
    let (w, h) = (W as usize, H as usize);
    let (sw, sh) = (w * across + across - 1, h * rows + rows - 1);
    let mut data = vec![40u8; sw * sh * 4];
    for (i, shot) in shots.iter().enumerate() {
        let shot = shot.as_ref().unwrap();
        let (ox, oy) = (i % across * (w + 1), i / across * (h + 1));
        for y in 0..h {
            let at = ((oy + y) * sw + ox) * 4;
            data[at..at + w * 4].copy_from_slice(&shot[y * w * 4..(y + 1) * w * 4]);
        }
    }
    let sheet = Image::new(Extent3d { width: sw as u32, height: sh as u32, depth_or_array_layers: 1 }, TextureDimension::D2, data, TextureFormat::Rgba8UnormSrgb, RenderAssetUsages::default());
    sheet.try_into_dynamic().unwrap().to_rgb8().save(path).expect("save sheet");
    info!("wrote {path}");
}
