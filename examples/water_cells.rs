//! Renders the meshed water in every configuration, headless, to PNGs: each
//! scene is a small buffer of ground, a few sources settled by the sim
//! (`water::sim`), the terrain meshed by flying edges and the water by
//! `water::mesh`, seen by its own camera into an offscreen image. Water
//! textures are streaks along the flow, so stills show which way it moves.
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
    image::{ImageAddressMode, ImageSampler, ImageSamplerDescriptor},
    pbr::NotShadowCaster,
    prelude::*,
    render::{
        camera::RenderTarget,
        mesh::{Indices, PrimitiveTopology},
        render_resource::{Extent3d, Face, PipelineCache, TextureDimension, TextureFormat, TextureUsages},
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
        mesh::{mesh as water_mesh, mesh_cell, WaterMesh},
        sim::{Ground, WaterSim},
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
    /// Sources: (x, z), on the lowest open cell; or a full cell.
    sources: Vec<IVec3>,
    eye: Vec3,
    focus: Vec3,
    /// Mesh the water in two halves split at this x, tinted apart.
    seam: Option<i32>,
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
fn on_ground(sim: &WaterSim, g: &VoxelBuffer, x: i32, z: i32) -> IVec3 {
    (1..N as i32 - 1).map(|y| IVec3::new(x, y, z)).find(|&c| sim.open(g, c) && !sim.open(g, c - IVec3::Y)).expect("no ground")
}

fn scenes() -> Vec<Scene> {
    let col = |x, z| IVec3::new(x, -1, z);
    let view = |eye: [f32; 3], focus: [f32; 3]| (Vec3::from(eye), Vec3::from(focus));
    let mut s = Vec::new();
    let mut add = |name, ground, sources, (eye, focus): (Vec3, Vec3), seam| s.push(Scene { name, ground, sources, eye, focus, seam });
    add("cliff_fall", height(|x, _| if x < 16.0 { 18.5 } else { 4.5 }), vec![col(8, 16)], view([30.0, 22.0, 34.0], [15.0, 10.0, 16.0]), None);
    add("small_step", height(|x, _| if x < 16.0 { 7.5 } else { 6.5 }), vec![col(12, 16)], view([24.0, 16.0, 30.0], [15.0, 6.0, 16.0]), None);
    add("gentle_slope", height(|x, _| 14.5 - x * 0.22), vec![col(4, 16)], view([26.0, 20.0, 32.0], [14.0, 9.0, 16.0]), None);
    add("steep_slope", height(|x, _| 22.5 - x * 0.75), vec![col(3, 16)], view([28.0, 24.0, 32.0], [14.0, 10.0, 16.0]), None);
    add(
        "slope_into_cliff",
        height(|x, _| if x < 18.0 { 20.5 - x * 0.35 } else { 4.5 }),
        vec![col(3, 16)],
        view([32.0, 22.0, 32.0], [16.0, 10.0, 16.0]),
        None,
    );
    // A basin walled on two sides, the source in its corner.
    add(
        "corner",
        height(|x, z| if x < 8.0 || z < 8.0 { 14.5 } else { 5.5 }),
        vec![col(9, 9)],
        view([26.0, 16.0, 26.0], [11.0, 5.0, 11.0]),
        None,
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
        None,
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
        None,
    );
    add(
        "side_by_side_falls",
        height(|x, _| if x < 16.0 { 18.5 } else { 4.5 }),
        vec![col(10, 9), col(10, 15), col(10, 21)],
        view([32.0, 20.0, 30.0], [15.0, 10.0, 15.0]),
        None,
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
        vec![col(16, 14), col(13, 12)],
        view([16.0, 11.0, 31.0], [16.0, 7.0, 12.0]),
        None,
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
        None,
    );
    add(
        "chunk_seam",
        height(|x, z| 5.5 + ((x - 16.0).powi(2) + (z - 16.0).powi(2)) * 0.03),
        vec![col(16, 16)],
        view([22.0, 16.0, 30.0], [16.0, 5.0, 16.0]),
        Some(16),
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
/// sources: `-- bench`.
fn bench() {
    use std::time::Instant;
    let n = 64;
    let g = VoxelBuffer::from_fn(n, |x, y, z| {
        let (x, z) = (x as f32, z as f32);
        let h = 20.0 + (x * 0.11).sin() * 6.0 + (z * 0.07).cos() * 7.0 + (x * 0.31 + z * 0.23).sin() * 2.0;
        Sample::new(density_from_distance(h - y as f32), Material::Grass)
    });
    let mut sim = WaterSim::new(g.extent(), 7);
    let mut placed = 0;
    for i in 0..40 {
        let (x, z) = (4 + (i * 37) % 56, 4 + (i * 53) % 56);
        if let Some(c) = (1..n as i32 - 1).map(|y| IVec3::new(x, y, z)).find(|&c| sim.open(&g, c) && !sim.open(&g, c - IVec3::Y)) {
            placed += sim.add_source(&g, c) as usize;
        }
    }
    let t = Instant::now();
    let ticks = sim.settle(&g, 10_000);
    let settle = t.elapsed();
    let wet = sim.wet().count();
    let t = Instant::now();
    let m = water_mesh(&sim, &g, IVec3::ZERO, sim.cells().as_ivec3());
    let mesh_time = t.elapsed();
    // One source removed: the ticks until it has receded.
    let c = sim.wet().find(|(_, w)| *w == bevy_verse::voxel_terrain::water::sim::Water::Source).unwrap().0;
    sim.remove_source(c);
    let t = Instant::now();
    let mut changed = 0;
    let mut steps = 0;
    while sim.active_count() > 0 {
        changed += sim.tick(&g).len();
        steps += 1;
    }
    let recede = t.elapsed();
    // Remeshing one changed cell's neighbourhood (3³ cells).
    let t = Instant::now();
    let reps = 1000;
    for _ in 0..reps {
        std::hint::black_box(water_mesh(&sim, &g, c - IVec3::ONE, c + IVec3::splat(2)));
    }
    let local = t.elapsed() / reps;
    println!("chunk 64³: {placed} sources, {wet} wet cells");
    println!("  settle: {ticks} ticks in {:.2} ms ({:.1} µs a tick)", settle.as_secs_f64() * 1e3, settle.as_secs_f64() * 1e6 / ticks.max(1) as f64);
    println!("  mesh whole chunk: {:.2} ms, {} triangles, {} vertices, {} KB", mesh_time.as_secs_f64() * 1e3, m.triangles(), m.positions.len(), m.memory() / 1024);
    println!("  remove a source: recedes in {steps} ticks, {changed} cell changes, {:.2} ms", recede.as_secs_f64() * 1e3);
    println!("  remesh round one cell (3³): {:.1} µs", local.as_secs_f64() * 1e6);
    println!("  sim memory: {} KB ({:.1} B a wet cell)", sim.memory() / 1024, sim.memory() as f64 / wet.max(1) as f64);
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
        .add_plugins(PanOrbitCameraPlugin)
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
    water: Handle<StandardMaterial>,
    paused: bool,
    clock: f32,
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

/// Scrolls the water texture along v, which runs with the flow (down on
/// falls): the 2004 way, one transform for all the water.
fn flow_water(time: Res<Time>, mut viewer: ResMut<Viewer>, mut materials: ResMut<Assets<StandardMaterial>>) {
    if !viewer.paused {
        viewer.clock += time.delta_secs();
    }
    let clock = viewer.clock;
    if let Some(m) = materials.get_mut(&viewer.water) {
        m.uv_transform = bevy::math::Affine2::from_translation(Vec2::new(0.0, -clock * 0.6));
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

/// Streaks along the flow: `v` runs with it, so the texture's streaks
/// (along v) line up with the current; falls get `v` = −y.
fn water_bevy_mesh(m: &WaterMesh, tint: [f32; 4]) -> Mesh {
    let uvs: Vec<[f32; 2]> = m
        .positions
        .iter()
        .zip(&m.flow)
        .zip(&m.normals)
        .map(|((p, f), n)| {
            if n.y.abs() < 0.5 {
                // A curtain: along its face, down.
                let along = if n.x.abs() > n.z.abs() { p.z } else { p.x };
                [along * 0.5, -p.y * 0.25]
            } else {
                let d = Vec2::new(f.x, f.z);
                if d.length() < 0.1 {
                    [p.x * 0.25, p.z * 0.25]
                } else {
                    let d = d.normalize();
                    let side = Vec2::new(-d.y, d.x);
                    [Vec2::new(p.x, p.z).dot(side) * 0.5, Vec2::new(p.x, p.z).dot(d) * 0.25]
                }
            }
        })
        .collect();
    let colors = vec![tint; m.positions.len()];
    Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default())
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, m.positions.clone())
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, m.normals.clone())
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uvs)
        .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, colors)
        .with_inserted_indices(Indices::U32(m.indices.clone()))
}

/// A tiling texture of soft streaks along v, with some ripples.
fn water_texture() -> Image {
    let n = 128;
    let mut data = Vec::with_capacity(n * n * 4);
    for y in 0..n {
        for x in 0..n {
            let u = x as f32 / n as f32 * std::f32::consts::TAU;
            let v = y as f32 / n as f32 * std::f32::consts::TAU;
            let streak = (u * 3.0 + (v * 2.0).sin() * 0.6).sin() * 0.5 + (u * 7.0 + v.sin()).sin() * 0.25;
            let ripple = (v * 4.0 + (u * 2.0).sin()).sin() * 0.15;
            let t = (0.5 + 0.5 * (streak + ripple)).clamp(0.0, 1.0);
            let c = [0.16 + 0.6 * t.powi(4), 0.38 + 0.5 * t.powi(4), 0.62 + 0.35 * t.powi(3)];
            data.extend(c.map(|c| (c.clamp(0.0, 1.0) * 255.0) as u8));
            data.push(255);
        }
    }
    let mut image = Image::new(
        Extent3d { width: n as u32, height: n as u32, depth_or_array_layers: 1 },
        TextureDimension::D2,
        data,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::default(),
    );
    image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::Repeat,
        address_mode_v: ImageAddressMode::Repeat,
        ..ImageSamplerDescriptor::linear()
    });
    image
}

fn setup(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut images: ResMut<Assets<Image>>,
    mut shots: ResMut<Shots>,
    headless: Res<Headless>,
    viewer: Option<ResMut<Viewer>>,
) {
    let ground_material = materials.add(StandardMaterial { base_color: Color::WHITE, perceptual_roughness: 0.95, ..default() });
    let water_material = materials.add(StandardMaterial {
        base_color: Color::srgba(1.0, 1.0, 1.0, 0.82),
        base_color_texture: Some(images.add(water_texture())),
        alpha_mode: AlphaMode::Blend,
        perceptual_roughness: 0.15,
        reflectance: 0.6,
        cull_mode: None::<Face>,
        double_sided: true,
        ..default()
    });
    let all = scenes();
    let mut views = vec![];
    let mut layers = vec![];
    for (i, scene) in all.iter().enumerate() {
        let layer = RenderLayers::layer(i + 1);
        layers.push(i + 1);
        let mut sim = WaterSim::new(scene.ground.extent(), 7);
        for &s in &scene.sources {
            let c = if s.y < 0 { on_ground(&sim, &scene.ground, s.x, s.z) } else { s };
            assert!(sim.add_source(&scene.ground, c), "{}: no source at {c}", scene.name);
        }
        let ticks = sim.settle(&scene.ground, 1000);
        let (min, max) = (IVec3::ZERO, sim.cells().as_ivec3());
        let parts: Vec<(WaterMesh, [f32; 4])> = match scene.seam {
            None => vec![(water_mesh(&sim, &scene.ground, min, max), [1.0; 4])],
            Some(x) => vec![
                (water_mesh(&sim, &scene.ground, min, IVec3::new(x, max.y, max.z)), [1.0, 0.45, 0.45, 1.0]),
                (water_mesh(&sim, &scene.ground, IVec3::new(x, 0, 0), max), [0.45, 1.0, 0.45, 1.0]),
            ],
        };
        let tris: usize = parts.iter().map(|p| p.0.triangles()).sum();
        let mut scratch = WaterMesh::default();
        let failed = sim.wet().filter(|&(c, _)| !mesh_cell(&sim, &scene.ground, c, &mut scratch)).count();
        if failed > 0 {
            warn!("{}: {failed} cells' surfaces didn't close", scene.name);
        }
        if std::env::var("WATER_CELLS_DUMP").is_ok_and(|v| v == scene.name) {
            for (c, w) in sim.wet() {
                info!("{c} {w:?}");
            }
        }
        views.push((scene.name, scene.eye, scene.focus));
        info!("{}: {} wet cells, settled in {ticks} ticks, {tris} water triangles", scene.name, sim.wet().count());
        commands.spawn((Mesh3d(meshes.add(terrain_mesh(&scene.ground))), MeshMaterial3d(ground_material.clone()), layer.clone()));
        for (m, tint) in parts {
            commands.spawn((Mesh3d(meshes.add(water_bevy_mesh(&m, tint))), MeshMaterial3d(water_material.clone()), NotShadowCaster, layer.clone()));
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
