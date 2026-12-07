//! Renders the water in every configuration, headless, to PNGs: each scene
//! is a small buffer of ground, a few springs and some poured still water
//! settled (`water::still`, `water::rivers`), the terrain meshed by flying
//! edges and the water as a volume (`water::volume`), seen by its own camera
//! into an offscreen image (`docs/volume-water.md`).
//!
//! cargo run --release --example water_cells                  # a window: look round each scene
//! cargo run --release --example water_cells -- --headless [out_dir]
//! cargo run --release --example water_cells -- bench
//!
//! In the window: Left/Right (or 1-9, 0, -, =) pick the scene; drag to orbit
//! (left), pan (right), scroll to zoom; Space pauses the flow; Esc quits.
//! Headless writes `<out_dir>/<scene>.png` and `<out_dir>/sheet.png`.

use bevy::{
    app::{AppExit, ScheduleRunnerPlugin},
    asset::RenderAssetUsages,
    pbr::NotShadowCaster,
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
    window::ExitCondition,
    winit::WinitPlugin,
};
use bevy_panorbit_camera::{PanOrbitCamera, PanOrbitCameraPlugin};
use bevy_verse::voxel_terrain::{
    isosurface::{density_from_distance, flying_edges, Material, Sample, VoxelBuffer},
    water::{
        render::{water_material, WaterMaterial},
        rivers::{step, Rivers},
        still::{Changes, Land, Spring, StillWater},
        volume::{drawn, WaterGrid},
    },
};
use std::sync::{
    atomic::{AtomicU32, Ordering},
    Arc, Mutex,
};
use std::time::Duration;

const W: u32 = 640;
const H: u32 = 400;
const N: usize = 32;
const PRE_ROLL: u32 = 3;

struct Scene {
    name: &'static str,
    ground: VoxelBuffer,
    /// Springs: (x, z), on the lowest open cell; or a full cell.
    sources: Vec<IVec3>,
    eye: Vec3,
    focus: Vec3,
    /// Still water poured: where (as `sources`) and how many levels.
    pours: Vec<(IVec3, u32)>,
}

/// A scene's buffer as land for the water, in its own samples.
struct BufLand<'a>(&'a VoxelBuffer);

impl Land for BufLand<'_> {
    fn inside(&self, c: IVec3) -> bool {
        c.cmpge(IVec3::ZERO).all() && c.cmplt(IVec3::splat(self.0.size() as i32)).all()
    }
    fn solid(&self, c: IVec3) -> bool {
        !self.inside(c) || self.0.get(c.x as usize, c.y as usize, c.z as usize).is_solid()
    }
}

/// The lowest open sample of column (x, z) over ground.
fn on_ground(g: &VoxelBuffer, x: i32, z: i32) -> IVec3 {
    let land = BufLand(g);
    (1..g.size() as i32 - 1).map(|y| IVec3::new(x, y, z)).find(|&c| land.open(c) && !land.open(c - IVec3::Y)).expect("no ground")
}

/// Springs at `springs`, still water poured (8 levels a tick, as F does),
/// run until nothing moves: the still water, the rivers and the ticks.
fn settle(g: &VoxelBuffer, springs: &[IVec3], pours: &[(IVec3, u32)], max: usize) -> (StillWater, Rivers, usize) {
    let land = BufLand(g);
    let n = g.size() as u32;
    let mut still = StillWater::new();
    let mut rivers = Rivers::new(UVec3::splat(n), IVec3::ZERO, 7);
    let placed: Vec<Spring> = springs.iter().map(|&c| Spring { outlet: c, from: c, strength: u32::MAX / 2 }).collect();
    rivers.set_springs(&land, &still, placed.iter());
    let mut left = pours.to_vec();
    let mut ticks = 0;
    while ticks < max {
        ticks += 1;
        let mut changes = Changes::default();
        for (c, l) in &mut left {
            if *l > 0 {
                *l -= still.pour(&land, *c, (*l).min(8) as u8, &mut changes) as u32;
            }
        }
        let (_, _) = step(&mut still, &mut rivers, &land, &placed, changes);
        let moved = rivers.busy();
        if left.iter().all(|l| l.1 == 0) && !still.busy() && !moved {
            break;
        }
    }
    rivers.grow_trees(&land, &still);
    (still, rivers, ticks)
}

/// The water's mesh over a scene's buffer (one chunk).
fn water_mesh(g: &VoxelBuffer, still: &StillWater, rivers: &Rivers) -> Option<Mesh> {
    let mut grid = WaterGrid::new(g);
    let cells: Vec<IVec3> = still.wet().map(|(c, _)| c).chain(rivers.wet().map(|(c, _)| c)).collect();
    for c in cells {
        let (v, f) = drawn(still, rivers, c);
        grid.set(c, v, f);
    }
    grid.snap();
    let land = BufLand(g);
    grid.mesh(g, UVec3::ZERO, |c| rivers.flow(&land, still, c))
}

fn height(f: impl Fn(f32, f32) -> f32) -> VoxelBuffer {
    VoxelBuffer::from_fn(N, |x, y, z| {
        let h = f(x as f32, z as f32);
        let m = if h - y as f32 > 1.5 { Material::Stone } else { Material::Grass };
        Sample::new(density_from_distance(h - y as f32), m)
    })
}

/// Ground by signed distance (positive inside rock).
fn field(f: impl Fn(Vec3) -> f32) -> VoxelBuffer {
    VoxelBuffer::from_fn(N, |x, y, z| Sample::new(density_from_distance(f(Vec3::new(x as f32, y as f32, z as f32))), Material::Stone))
}

/// The lowest open cell of column (x, z) whose cell below is closed.

fn scenes() -> Vec<Scene> {
    let col = |x, z| IVec3::new(x, -1, z);
    let view = |eye: [f32; 3], focus: [f32; 3]| (Vec3::from(eye), Vec3::from(focus));
    let mut s = Vec::new();
    let mut add = |name, ground, sources, (eye, focus): (Vec3, Vec3), pours| s.push(Scene { name, ground, sources, eye, focus, pours });
    add("cliff_fall", height(|x, _| if x < 16.0 { 18.5 } else { 4.5 }), vec![col(8, 16)], view([30.0, 22.0, 34.0], [15.0, 10.0, 16.0]), vec![]);
    add("small_step", height(|x, _| if x < 16.0 { 7.5 } else { 6.5 }), vec![col(12, 16)], view([24.0, 16.0, 30.0], [15.0, 6.0, 16.0]), vec![]);
    add("gentle_slope", height(|x, _| 14.5 - x * 0.22), vec![col(4, 16)], view([26.0, 20.0, 32.0], [14.0, 9.0, 16.0]), vec![]);
    add("steep_slope", height(|x, _| 22.5 - x * 0.75), vec![col(3, 16)], view([28.0, 24.0, 32.0], [14.0, 10.0, 16.0]), vec![]);
    add(
        "slope_into_cliff",
        height(|x, _| if x < 18.0 { 20.5 - x * 0.35 } else { 4.5 }),
        vec![col(3, 16)],
        view([32.0, 22.0, 32.0], [16.0, 10.0, 16.0]),
        vec![],
    );
    // A basin walled on two sides, the source in its corner.
    add(
        "corner",
        height(|x, z| if x < 8.0 || z < 8.0 { 14.5 } else { 5.5 }),
        vec![col(9, 9)],
        view([26.0, 16.0, 26.0], [11.0, 5.0, 11.0]),
        vec![],
    );
    // A channel down a hillside into a round pool.
    add(
        "stream_into_pool",
        height(|x, z| {
            let pool = ((x - 22.0).powi(2) + (z - 16.0).powi(2)).sqrt();
            let hill = 16.5 - x * 0.45;
            let channel = if (z - 16.0).abs() < 2.0 { 1.0 } else { 0.0 };
            if pool < 6.0 { 4.0 + pool * 0.3 } else { (hill - channel).max(6.5) }
        }),
        vec![col(3, 16)],
        view([30.0, 22.0, 34.0], [16.0, 7.0, 16.0]),
        vec![(col(22, 16), 400)],
    );
    // Flat land falling slowly, a 2-cell trench cut along it.
    add(
        "narrow_channel",
        height(|x, z| {
            let ground = 12.5 - x * 0.12;
            if (z - 16.0).abs() < 1.2 { ground - 2.0 } else { ground }
        }),
        vec![col(3, 16)],
        view([16.0, 17.0, 26.0], [12.0, 9.0, 16.0]),
        vec![],
    );
    add(
        "side_by_side_falls",
        height(|x, _| if x < 16.0 { 18.5 } else { 4.5 }),
        vec![col(10, 9), col(10, 15), col(10, 21)],
        view([32.0, 20.0, 30.0], [15.0, 10.0, 15.0]),
        vec![],
    );
    // A cave: a roof over a bowl, walls round three sides, open toward
    // the camera; the pool on its floor.
    add(
        "cave_pool",
        field(|p| {
            let floor = (6.5 + ((p.x - 16.0).powi(2) + (p.z - 14.0).powi(2)) * 0.025).min(8.5) - p.y;
            let roof = p.y - 13.5;
            let walls = (5.0 - p.x).max(p.x - 27.0).max(4.0 - p.z);
            floor.max(roof).max(walls)
        }),
        vec![],
        view([16.0, 11.0, 31.0], [16.0, 7.0, 12.0]),
        vec![(col(16, 14), 500)],
    );
    // A shelf of rock over the ground the water runs out under.
    add(
        "overhang",
        field(|p| {
            let ground = 6.5 - p.y + p.x * -0.05;
            let shelf = if p.x < 20.0 { (2.0 - (p.y - 11.0).abs()).min(20.0 - p.x) } else { -9.0 };
            let wall = 8.0 - p.x;
            ground.max(shelf).max(wall.min(24.0 - p.y))
        }),
        vec![col(10, 16)],
        view([31.0, 8.5, 26.0], [14.0, 6.0, 16.0]),
        vec![],
    );
    // Still water poured into a bowl: a pool, flat.
    add(
        "bowl_pool",
        height(|x, z| 5.5 + ((x - 16.0).powi(2) + (z - 16.0).powi(2)) * 0.03),
        vec![],
        view([22.0, 16.0, 30.0], [16.0, 5.0, 16.0]),
        vec![(col(16, 16), 600)],
    );
    // A crater on a hilltop with a notch in its rim: the pool poured into
    // it trickles out of the notch, a spring, and its river runs down.
    add(
        "hilltop_spring",
        height(|x, z| {
            let r = ((x - 9.0).powi(2) + (z - 16.0).powi(2)).sqrt();
            let hill = 20.5 - (x - 15.0).clamp(0.0, 4.0) * 2.5 - (x - 19.0).max(0.0) * 0.4;
            let crater = if r < 5.0 { 17.5 + r * 0.2 } else { hill };
            let notch = (z - 16.0).abs() < 0.6 && x > 12.0 && x < 20.0;
            if notch { crater.min(18.6) } else { crater }
        }),
        vec![],
        view([32.0, 26.0, 34.0], [15.0, 12.0, 16.0]),
        vec![(col(9, 16), 900)],
    );
    s
}

#[derive(Resource, Clone, Default)]
struct Ready(Arc<AtomicU32>);

fn count_ready(cache: Res<PipelineCache>, ready: Res<Ready>) {
    if cache.waiting_pipelines().next().is_none() {
        ready.0.fetch_add(1, Ordering::Relaxed);
    } else {
        ready.0.store(0, Ordering::Relaxed);
    }
}

#[derive(Resource)]
struct Shots {
    targets: Vec<(String, Handle<Image>)>,
    taken: bool,
    out: String,
    /// Captured RGBA images by scene, for the sheet.
    done: Arc<Mutex<Vec<Option<Vec<u8>>>>>,
}

/// Speed and memory on a whole chunk (64³) of rolling ground with many
/// springs and some pools: `-- bench`.
fn bench() {
    use std::time::Instant;
    let n = 64;
    let g = VoxelBuffer::from_fn(n, |x, y, z| {
        let (x, z) = (x as f32, z as f32);
        let h = 20.0 + (x * 0.11).sin() * 6.0 + (z * 0.07).cos() * 7.0 + (x * 0.31 + z * 0.23).sin() * 2.0;
        Sample::new(density_from_distance(h - y as f32), Material::Grass)
    });
    let springs: Vec<IVec3> = (0..40).map(|i| on_ground(&g, 4 + (i * 37) % 56, 4 + (i * 53) % 56)).collect();
    let pours: Vec<(IVec3, u32)> = (0..10).map(|i| (on_ground(&g, 6 + (i * 29) % 52, 6 + (i * 41) % 52), 200)).collect();
    let t = Instant::now();
    let (still, rivers, ticks) = settle(&g, &springs, &pours, 20_000);
    let settle_time = t.elapsed();
    let t = Instant::now();
    let m = water_mesh(&g, &still, &rivers);
    let mesh_time = t.elapsed();
    let (tris, verts) = m.as_ref().map_or((0, 0), |m| (m.indices().map_or(0, |i| i.len() / 3), m.count_vertices()));
    println!("chunk 64³: {} springs, {} pours of 200 levels", springs.len(), pours.len());
    println!("  settle: {ticks} ticks in {:.2} ms ({:.1} µs a tick)", settle_time.as_secs_f64() * 1e3, settle_time.as_secs_f64() * 1e6 / ticks.max(1) as f64);
    println!("  still: {} samples, {} levels; rivers: {} samples", still.wet().count(), still.total(), rivers.wet().count());
    println!("  mesh the chunk: {:.2} ms, {tris} triangles, {verts} vertices", mesh_time.as_secs_f64() * 1e3);
    println!("  memory: still {} KB, rivers {} KB", still.memory() / 1024, rivers.memory() / 1024);
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("bench") {
        return bench();
    }
    if args.iter().any(|a| a == "--headless") {
        let out = args.iter().find(|a| *a != "--headless").cloned().unwrap_or_else(|| "/tmp/claude-1000/s/515559327372/scratchpad/water".into());
        return headless(out);
    }
    windowed();
}

/// Whether the run renders to images (and exits) or into a window.
#[derive(Resource, Clone, Copy, PartialEq)]
struct Headless(bool);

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
        .add_plugins(MaterialPlugin::<WaterMaterial>::default())
        .add_plugins(ScheduleRunnerPlugin::run_loop(Duration::ZERO))
        .insert_resource(Headless(true))
        .insert_resource(Shots { targets: vec![], taken: false, out, done: default() })
        .insert_resource(ready.clone())
        .add_systems(Startup, setup)
        .add_systems(Update, capture);
    app.sub_app_mut(RenderApp).insert_resource(ready).add_systems(Render, count_ready.in_set(RenderSet::Cleanup));
    app.run();
}

fn windowed() {
    App::new()
        .insert_resource(ClearColor(Color::srgb(0.62, 0.75, 0.9)))
        .add_plugins(DefaultPlugins.set(WindowPlugin {
            primary_window: Some(Window { title: "water cells".into(), ..default() }),
            ..default()
        }))
        .add_plugins((PanOrbitCameraPlugin, MaterialPlugin::<WaterMaterial>::default()))
        .insert_resource(Headless(false))
        .insert_resource(Shots { targets: vec![], taken: false, out: String::new(), done: default() })
        .insert_resource(Viewer::default())
        .add_systems(Startup, setup)
        .add_systems(Update, (pick_scene, flow_water))
        .run();
}

/// The window's scenes: their views, which is shown, the flow's clock.
#[derive(Resource, Default)]
struct Viewer {
    views: Vec<(&'static str, Vec3, Vec3)>,
    current: usize,
    /// Set to show `current` (a new camera on its layer).
    dirty: bool,
    water: Handle<WaterMaterial>,
    paused: bool,
}

#[derive(Component)]
struct ViewCamera;

#[derive(Component)]
struct Hud;

fn pick_scene(
    mut commands: Commands,
    keys: Res<ButtonInput<KeyCode>>,
    mut viewer: ResMut<Viewer>,
    cameras: Query<Entity, With<ViewCamera>>,
    mut hud: Query<&mut Text, With<Hud>>,
    mut exit: EventWriter<AppExit>,
) {
    let n = viewer.views.len();
    if n == 0 {
        return;
    }
    if keys.just_pressed(KeyCode::Escape) {
        exit.write(AppExit::Success);
    }
    if keys.just_pressed(KeyCode::Space) {
        viewer.paused = !viewer.paused;
    }
    let mut pick = None;
    if keys.just_pressed(KeyCode::ArrowRight) {
        pick = Some((viewer.current + 1) % n);
    }
    if keys.just_pressed(KeyCode::ArrowLeft) {
        pick = Some((viewer.current + n - 1) % n);
    }
    let digits = [
        KeyCode::Digit1, KeyCode::Digit2, KeyCode::Digit3, KeyCode::Digit4, KeyCode::Digit5, KeyCode::Digit6,
        KeyCode::Digit7, KeyCode::Digit8, KeyCode::Digit9, KeyCode::Digit0, KeyCode::Minus, KeyCode::Equal,
    ];
    for (i, k) in digits.iter().enumerate() {
        if keys.just_pressed(*k) && i < n {
            pick = Some(i);
        }
    }
    if let Some(i) = pick {
        viewer.current = i;
        viewer.dirty = true;
    }
    if !viewer.dirty {
        return;
    }
    viewer.dirty = false;
    for e in &cameras {
        commands.entity(e).despawn();
    }
    let (name, eye, focus) = viewer.views[viewer.current];
    commands.spawn((
        Camera3d::default(),
        Transform::from_translation(eye).looking_at(focus, Vec3::Y),
        PanOrbitCamera { focus, ..default() },
        RenderLayers::layer(viewer.current + 1),
        ViewCamera,
    ));
    for mut text in &mut hud {
        text.0 = format!(
            "{}/{n}  {name}\n←/→ or 1-9 0 - = scene · drag orbit · right-drag pan · scroll zoom · Space pause flow · Esc quit",
            viewer.current + 1
        );
    }
}

/// Space holds the ripples still (the shader moves them downstream).
fn flow_water(viewer: Res<Viewer>, mut materials: ResMut<Assets<WaterMaterial>>) {
    let rate = if viewer.paused { 0.0 } else { 1.0 };
    if let Some(m) = materials.get_mut(&viewer.water) {
        if m.extension.sky.w != rate {
            m.extension.sky.w = rate;
        }
    }
}

fn terrain_mesh(g: &VoxelBuffer) -> Mesh {
    let s = flying_edges::mesh(g, &flying_edges::MeshOptions { owned: None });
    let colors: Vec<[f32; 4]> = s
        .weights
        .iter()
        .zip(&s.normals)
        .map(|(w, n)| {
            let grass = w.get(Material::Grass.channel().unwrap()).copied().unwrap_or(0.0) > 0.5 && n.y > 0.6;
            if grass { [0.30, 0.52, 0.22, 1.0] } else { [0.50, 0.47, 0.43, 1.0] }
        })
        .collect();
    Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default())
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, s.positions)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, s.normals)
        .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, colors)
        .with_inserted_indices(Indices::U32(s.indices))
}

fn setup(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut water_materials: ResMut<Assets<WaterMaterial>>,
    mut images: ResMut<Assets<Image>>,
    mut shots: ResMut<Shots>,
    headless: Res<Headless>,
    viewer: Option<ResMut<Viewer>>,
) {
    let ground_material = materials.add(StandardMaterial { base_color: Color::WHITE, perceptual_roughness: 0.95, ..default() });
    // Headless sheets hold the ripples still, so runs compare.
    let water_material = water_materials.add(water_material(headless.0));
    let all = scenes();
    let mut views = vec![];
    let mut layers = vec![];
    for (i, scene) in all.iter().enumerate() {
        let layer = RenderLayers::layer(i + 1);
        layers.push(i + 1);
        let at = |s: IVec3| if s.y < 0 { on_ground(&scene.ground, s.x, s.z) } else { s };
        let springs: Vec<IVec3> = scene.sources.iter().map(|&s| at(s)).collect();
        let pours: Vec<(IVec3, u32)> = scene.pours.iter().map(|&(s, l)| (at(s), l)).collect();
        let (still, rivers, ticks) = settle(&scene.ground, &springs, &pours, 6000);
        let mesh = water_mesh(&scene.ground, &still, &rivers);
        let tris = mesh.as_ref().map_or(0, |m| m.indices().map_or(0, |i| i.len() / 3));
        if std::env::var("WATER_CELLS_DUMP").is_ok_and(|v| v == scene.name) {
            for (c, a) in still.wet() {
                info!("still {c} {a}");
            }
            for (c, w) in rivers.wet() {
                info!("river {c} {w:?} parent {:?}", rivers.parent(c));
            }
        }
        views.push((scene.name, scene.eye, scene.focus));
        info!(
            "{}: {} still samples ({} levels), {} river samples, {} springs, settled in {ticks} ticks, {tris} water triangles",
            scene.name,
            still.wet().count(),
            still.total(),
            rivers.wet().count(),
            still.springs().count()
        );
        commands.spawn((Mesh3d(meshes.add(terrain_mesh(&scene.ground))), MeshMaterial3d(ground_material.clone()), layer.clone()));
        if let Some(m) = mesh {
            commands.spawn((Mesh3d(meshes.add(m)), MeshMaterial3d(water_material.clone()), NotShadowCaster, layer.clone()));
        }
        if !headless.0 {
            continue;
        }
        let mut image = Image::new_fill(
            Extent3d { width: W, height: H, depth_or_array_layers: 1 },
            TextureDimension::D2,
            &[0; 4],
            TextureFormat::Rgba8UnormSrgb,
            default(),
        );
        image.texture_descriptor.usage |= TextureUsages::COPY_SRC | TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING;
        let target = images.add(image);
        commands.spawn((
            Camera3d::default(),
            Camera { target: RenderTarget::Image(target.clone().into()), ..default() },
            Transform::from_translation(scene.eye).looking_at(scene.focus, Vec3::Y),
            layer,
        ));
        shots.targets.push((scene.name.to_string(), target));
    }
    shots.done = Arc::new(Mutex::new(vec![None; all.len()]));
    let every = RenderLayers::from_layers(&layers);
    commands.spawn((
        DirectionalLight { illuminance: 9000.0, shadows_enabled: true, ..default() },
        Transform::from_xyz(-10.0, 30.0, 20.0).looking_at(Vec3::new(16.0, 0.0, 16.0), Vec3::Y),
        every,
    ));
    if let Some(mut viewer) = viewer {
        viewer.views = views;
        viewer.water = water_material.clone();
        viewer.dirty = true;
        commands.spawn((
            Text::new(""),
            TextFont { font_size: 16.0, ..default() },
            Node { position_type: PositionType::Absolute, left: Val::Px(10.0), top: Val::Px(8.0), ..default() },
            Hud,
        ));
    }
    commands.insert_resource(AmbientLight { color: Color::srgb(0.8, 0.85, 1.0), brightness: 400.0, ..default() });
}

fn capture(mut commands: Commands, mut shots: ResMut<Shots>, ready: Res<Ready>) {
    if shots.taken || ready.0.load(Ordering::Relaxed) < PRE_ROLL {
        return;
    }
    shots.taken = true;
    let count = shots.targets.len();
    for (i, (name, target)) in shots.targets.clone().into_iter().enumerate() {
        let path = format!("{}/{name}.png", shots.out);
        let done = shots.done.clone();
        let out = shots.out.clone();
        commands.spawn(Screenshot::image(target)).observe(
            move |trigger: Trigger<ScreenshotCaptured>, mut exit: EventWriter<AppExit>| {
                let image = trigger.event().0.clone();
                let rgba = image.clone().try_into_dynamic().expect("format").to_rgba8();
                image.try_into_dynamic().unwrap().to_rgb8().save(&path).expect("save png");
                let mut done = done.lock().unwrap();
                done[i] = Some(rgba.into_raw());
                if done.iter().all(Option::is_some) {
                    write_sheet(&out, &done, count);
                    exit.write(AppExit::Success);
                }
            },
        );
    }
}

/// All the shots in one image, three across.
fn write_sheet(out: &str, shots: &[Option<Vec<u8>>], count: usize) {
    let across = 3;
    let rows = count.div_ceil(across);
    let (sw, sh) = (W as usize * across, H as usize * rows);
    let mut data = vec![255u8; sw * sh * 4];
    for (i, shot) in shots.iter().enumerate() {
        let shot = shot.as_ref().unwrap();
        let (ox, oy) = (i % across * W as usize, i / across * H as usize);
        for y in 0..H as usize {
            let src = &shot[y * W as usize * 4..(y + 1) * W as usize * 4];
            let at = ((oy + y) * sw + ox) * 4;
            data[at..at + W as usize * 4].copy_from_slice(src);
        }
    }
    let sheet = Image::new(
        Extent3d { width: sw as u32, height: sh as u32, depth_or_array_layers: 1 },
        TextureDimension::D2,
        data,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::default(),
    );
    sheet.try_into_dynamic().unwrap().to_rgb8().save(format!("{out}/sheet.png")).expect("save sheet");
    info!("wrote {out}/sheet.png");
}
