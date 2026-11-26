//! Hard edges by crease splitting, next to the welded mesh and marching cubes.
//!
//! ```text
//! cargo run --example creases
//! ```
//!
//! Three fields -- a box, a sphere and a cliff -- each meshed three ways, left
//! to right: flying edges welded (smooth everywhere), flying edges with its
//! crease pass (the real output: hard where faces meet at more than
//! `CREASE_ANGLE`), and marching cubes (hard everywhere). Drag to orbit,
//! scroll to zoom.
//!
//! With `CREASES_SHOTS=<dir>` set, it saves a few views into `<dir>` and exits.

use bevy::{
    prelude::*,
    render::view::screenshot::{save_to_disk, Screenshot},
};
use bevy_panorbit_camera::{PanOrbitCamera, PanOrbitCameraPlugin};
use bevy_verse::voxel_terrain::isosurface::{
    extract, flying_edges, test_maps, ExtractionJob, Method, Surface, VoxelBuffer, CREASE_ANGLE,
    S_MAX,
};

/// Distance between the meshes on the grid, in samples.
const SPACING: f32 = 40.0;

fn main() {
    let mut app = App::new();
    app.add_plugins((DefaultPlugins, PanOrbitCameraPlugin))
        .add_systems(Startup, setup);
    if let Ok(dir) = std::env::var("CREASES_SHOTS") {
        std::fs::create_dir_all(&dir).expect("can create the screenshot directory");
        app.insert_resource(bevy::winit::WinitSettings {
            focused_mode: bevy::winit::UpdateMode::Continuous,
            unfocused_mode: bevy::winit::UpdateMode::Continuous,
        })
        .insert_resource(Shots { dir, frame: 0 })
        .add_systems(Update, take_shots);
    }
    app.run();
}

/// Hills with a steep-sided plateau, as terrain height in samples.
fn cliff() -> VoxelBuffer {
    let size = 32;
    let mut buffer = VoxelBuffer::new(size);
    for z in 0..size {
        for y in 0..size {
            for x in 0..size {
                let (fx, fz) = (x as f32, z as f32);
                let hills = 7.0 + 1.5 * (fx * 0.25).sin() + 1.2 * (fz * 0.2 + 1.0).cos();
                let r = ((fx - 18.0).powi(2) + (fz - 16.0).powi(2)).sqrt();
                let plateau = 7.0 * (1.0 - (r - 7.0) / 1.5).clamp(0.0, 1.0);
                let s = 7.5 + 3.0 * (hills + plateau - y as f32);
                buffer.set(x, y, z, s.clamp(0.0, S_MAX as f32) as u8);
            }
        }
    }
    buffer
}

fn setup(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let fields = [
        ("box", test_maps::box_sdf(16, 4.3)),
        ("sphere", test_maps::sphere(24, 8.0)),
        ("cliff", cliff()),
    ];
    let colours = [
        Color::srgb(0.75, 0.72, 0.68),
        Color::srgb(0.62, 0.75, 0.55),
        Color::srgb(0.55, 0.65, 0.85),
    ];

    // One row per field, one column per method, on a uniform grid.
    for (row, (name, buffer)) in fields.into_iter().enumerate() {
        let welded = flying_edges::extract(&buffer, true);
        let creased = extract(&ExtractionJob {
            buffer: buffer.clone(),
            method: Method::FlyingEdges,
            interpolate: true,
            crease: true,
        });
        let faceted = extract(&ExtractionJob {
            buffer,
            method: Method::MarchingCubes,
            interpolate: true,
            crease: true,
        });
        info!(
            "{name}: welded {} vertices, creased {} (+{}), marching cubes {}",
            welded.vertex_count(),
            creased.vertex_count(),
            creased.vertex_count() - welded.vertex_count(),
            faceted.vertex_count(),
        );
        let surfaces: [Surface; 3] = [welded, creased, faceted];
        for (column, (surface, colour)) in surfaces.into_iter().zip(colours).enumerate() {
            commands.spawn((
                Mesh3d(meshes.add(surface.into_mesh())),
                MeshMaterial3d(materials.add(StandardMaterial {
                    base_color: colour,
                    perceptual_roughness: 0.85,
                    ..default()
                })),
                Transform::from_xyz(column as f32 * SPACING, 0.0, row as f32 * SPACING),
            ));
        }
    }

    commands.spawn((
        Transform::from_xyz(50.0, 70.0, 140.0),
        PanOrbitCamera {
            focus: Vec3::new(SPACING + 16.0, 8.0, SPACING + 16.0),
            ..default()
        },
    ));
    commands.spawn((
        DirectionalLight {
            illuminance: 9000.0,
            shadows_enabled: true,
            ..default()
        },
        Transform::from_xyz(1.0, 2.0, 0.8).looking_at(Vec3::ZERO, Vec3::Y),
    ));
    commands.insert_resource(AmbientLight {
        brightness: 400.0,
        ..default()
    });
    commands.spawn((
        Text::new(format!(
            "left: welded (smooth)   middle: creased at {CREASE_ANGLE} deg   right: marching cubes\n\
             rows: box, sphere, cliff"
        )),
        TextFont {
            font_size: 15.0,
            ..default()
        },
        Node {
            position_type: PositionType::Absolute,
            top: Val::Px(10.0),
            left: Val::Px(10.0),
            ..default()
        },
    ));
}

#[derive(Resource)]
struct Shots {
    dir: String,
    frame: u32,
}

fn take_shots(
    mut commands: Commands,
    mut shots: ResMut<Shots>,
    mut camera: Query<&mut PanOrbitCamera>,
    mut exit: EventWriter<AppExit>,
) {
    // (name, focus, yaw, pitch, radius): each row of three from the front,
    // then the cliff's creased mesh close. The first is a warm-up.
    let row = |r: f32, size: f32, y: f32| Vec3::new(SPACING + size / 2.0, y, r * SPACING + size / 2.0);
    let views: [(&str, Vec3, f32, f32, f32); 6] = [
        ("box", row(0.0, 16.0, 7.5), 0.0, 0.35, 85.0),
        ("box", row(0.0, 16.0, 7.5), 0.0, 0.35, 85.0),
        ("sphere", row(1.0, 24.0, 11.5), 0.0, 0.3, 100.0),
        ("cliff", row(2.0, 32.0, 9.0), 0.0, 0.5, 115.0),
        ("cliff_close_welded", Vec3::new(18.0, 11.0, 2.0 * SPACING + 16.0), 0.5, 0.45, 32.0),
        ("cliff_close_creased", Vec3::new(SPACING + 18.0, 11.0, 2.0 * SPACING + 16.0), 0.5, 0.45, 32.0),
    ];
    const SETTLE: u32 = 40;
    shots.frame += 1;
    let step = (shots.frame / SETTLE) as usize;
    if shots.frame % SETTLE == 1 && step < views.len() {
        let (_, focus, yaw, pitch, radius) = views[step];
        if let Ok(mut cam) = camera.single_mut() {
            cam.target_focus = focus;
            cam.target_yaw = yaw;
            cam.target_pitch = pitch;
            cam.target_radius = radius;
        }
    }
    if shots.frame % SETTLE == 0 && step >= 2 && step <= views.len() {
        let path = format!("{}/{}_{}.png", shots.dir, step - 1, views[step - 1].0);
        commands.spawn(Screenshot::primary_window()).observe(save_to_disk(path));
    }
    if step > views.len() {
        exit.write(AppExit::Success);
    }
}
