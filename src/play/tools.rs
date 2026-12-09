//! The tools: dig and build (E, R, 1-8 for the material), torches (Q), the
//! brush preview.

use crate::play::cursor::CURSOR_REACH;
use crate::play::cursor::CursorHit;
use crate::play::cursor::FarPatch;
use crate::play::cursor::copy_box;
use crate::play::cursor::cursor_hit;
use crate::play::cursor::cursor_ray;
use crate::terrain::window::DirtyChunks;
use crate::terrain::window::WindowMove;
use crate::render::MainCamera;

use bevy::prelude::*;

use atlas_voxel::{Material, CHANNELS};
use atlas_world::{edits::EditStore, lod::NodeKey, terrain::{brush, Terrain}};
use crate::{render::light::torches::{Torches, TAKE_REACH}, terrain::stream::TerrainLod};

/// Brush speed: density units per second at the brush centre. A sample
/// goes from empty to solid in about half a second.
pub(crate) const BRUSH_RATE: f32 = 520.0;

/// How far past the brush radius building stops short of the camera and
/// the character's capsule axis.
pub(crate) const BUILD_CLEARANCE: f32 = 1.5;

/// What R builds with: keys 1–8 pick one of [`Material::SOLID`].
#[derive(Resource, Clone, Copy)]
pub struct BuildMaterial(pub Material);

impl Default for BuildMaterial {
    fn default() -> Self {
        BuildMaterial(Material::Stone)
    }
}

pub(crate) const DIGITS: [KeyCode; CHANNELS] = [
    KeyCode::Digit1,
    KeyCode::Digit2,
    KeyCode::Digit3,
    KeyCode::Digit4,
    KeyCode::Digit5,
    KeyCode::Digit6,
    KeyCode::Digit7,
    KeyCode::Digit8,
];

/// The brush preview: a faint dome where E or R would act, in the window.
#[derive(Component)]
pub(crate) struct Brush;

pub(crate) fn spawn_brush(mut commands: Commands, mut meshes: ResMut<Assets<Mesh>>, mut materials: ResMut<Assets<StandardMaterial>>) {
    commands.spawn((
        Brush,
        Mesh3d(meshes.add(Sphere::new(1.0).mesh().ico(3).unwrap())),
        MeshMaterial3d(materials.add(StandardMaterial {
            base_color: Color::srgba(1.0, 1.0, 1.0, 0.12),
            unlit: true,
            alpha_mode: AlphaMode::Blend,
            ..default()
        })),
        Transform::default(),
        Visibility::Hidden,
        bevy::pbr::NotShadowCaster,
        bevy::pbr::NotShadowReceiver,
    ));
}

/// Puts the brush dome on the window's ground under the cursor, sized to
/// the brush held (dig 3, build 2.2) and tinted by the action held; hidden
/// off the window, in the free camera's flight over nothing, and in
/// screenshot runs. Window only: a far hit would build a far patch on the
/// main thread just for hovering.
pub(crate) fn show_brush(
    keys: Res<ButtonInput<KeyCode>>,
    windows: Query<&Window>,
    cameras: Query<(&Camera, &GlobalTransform), MainCamera>,
    terrain: Res<Terrain>,
    mut brush: Query<(&mut Transform, &mut Visibility, &MeshMaterial3d<StandardMaterial>), With<Brush>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let Ok((mut at, mut shown, material)) = brush.single_mut() else { return };
    let hit = (std::env::var_os("ATLAS_SCREENSHOT").is_none())
        .then(|| cursor_ray(&windows, &cameras))
        .flatten()
        .and_then(|(origin, dir)| {
            let o = terrain.origin().as_vec3();
            terrain.raycast(origin - o, dir, 400.0).map(|h| h + o)
        });
    let Some(hit) = hit else {
        shown.set_if_neq(Visibility::Hidden);
        return;
    };
    shown.set_if_neq(Visibility::Visible);
    let radius = if keys.pressed(KeyCode::KeyE) { 3.0 } else { 2.2 };
    *at = Transform::from_translation(hit).with_scale(Vec3::splat(radius));
    let colour = if keys.pressed(KeyCode::KeyE) {
        Color::srgba(1.0, 0.45, 0.35, 0.18)
    } else {
        Color::srgba(1.0, 1.0, 1.0, 0.12)
    };
    if materials.get(&material.0).is_some_and(|m| m.base_color != colour) {
        if let Some(m) = materials.get_mut(&material.0) {
            m.base_color = colour;
        }
    }
}

pub(crate) fn pick_material(keys: Res<ButtonInput<KeyCode>>, mut build: ResMut<BuildMaterial>) {
    if let Some(i) = DIGITS.iter().position(|&k| keys.just_pressed(k)) {
        build.0 = Material::SOLID[i];
    }
}

#[allow(clippy::too_many_arguments)]
/// Q: a torch where the cursor points, or the one there taken back.
pub(crate) fn place_torch(
    keys: Res<ButtonInput<KeyCode>>,
    windows: Query<&Window>,
    cameras: Query<(&Camera, &GlobalTransform), MainCamera>,
    terrain: Res<Terrain>,
    lod: Res<TerrainLod>,
    edits: Res<EditStore>,
    mut patch: ResMut<FarPatch>,
    mut torches: ResMut<Torches>,
) {
    if !keys.just_pressed(KeyCode::KeyQ) {
        return;
    }
    let Some((hit, dir)) = cursor_hit(&windows, &cameras, &terrain, &lod.gen, &edits, &mut patch) else { return };
    let at = match hit {
        CursorHit::Window(h) => h + terrain.origin().as_vec3(),
        CursorHit::Far(h) => match patch.0.as_ref() {
            Some(p) => h + p.origin().as_vec3(),
            None => return,
        },
    };
    if !torches.take_near(at, TAKE_REACH) {
        // Its foot a little out of the ground, toward the camera.
        torches.0.push(at - dir * 0.25);
    }
}

/// E dig, R build, where the cursor points: in the window, or beyond it (a
/// [`FarPatch`]: edits are recorded and remeshed as edits beside the window
/// are).
pub(crate) type EditExtras<'w> = (ResMut<'w, Torches>, Res<'w, BuildMaterial>);

#[allow(clippy::too_many_arguments)]
pub(crate) fn edit(
    keys: Res<ButtonInput<KeyCode>>,
    time: Res<Time>,
    windows: Query<&Window>,
    cameras: Query<(&Camera, &GlobalTransform), MainCamera>,
    mut terrain: ResMut<Terrain>,
    mut edits: ResMut<EditStore>,
    mut dirty: ResMut<DirtyChunks>,
    mut moving: ResMut<WindowMove>,
    mut lod: ResMut<TerrainLod>,
    mut patch: ResMut<FarPatch>,
    (mut torches, build): EditExtras,
) {
    let Some(action) = [KeyCode::KeyE, KeyCode::KeyR].into_iter().find(|&k| keys.pressed(k)) else {
        return;
    };
    if moving.0.as_ref().is_some_and(|job| job.load) {
        return;
    }
    let found = cursor_hit(&windows, &cameras, &terrain, &lod.gen, &edits, &mut patch);
    let dig = action == KeyCode::KeyE;
    // E on a tree fells it, if it is nearer than the ground.
    if dig {
        if let Some((origin, ray)) = cursor_ray(&windows, &cameras) {
            let ground = found.as_ref().map_or(CURSOR_REACH, |(hit, _)| match hit {
                CursorHit::Window(h) => (*h + terrain.origin().as_vec3()).distance(origin),
                CursorHit::Far(h) => patch.0.as_ref().map_or(CURSOR_REACH, |p| (*h + p.origin().as_vec3()).distance(origin)),
            });
            if let Some((key, tree, _)) = lod.tree_hit(origin, ray, ground) {
                if lod.fell(&tree) {
                    dirty.0.insert(key);
                }
                return;
            }
        }
    }
    let Some((hit, _)) = found else { return };
    let dt = time.delta_secs().min(0.05);
    let (radius, strength) = (if dig { 3.0 } else { 2.2 }, BRUSH_RATE * dt);
    // Never build into the camera: held, R grows a column
    // toward the eye until the camera sits inside it.
    if action == KeyCode::KeyR {
        let world = match hit {
            CursorHit::Window(h) => h + terrain.origin().as_vec3(),
            CursorHit::Far(h) => patch.0.as_ref().map_or(Vec3::splat(f32::MAX), |p| h + p.origin().as_vec3()),
        };
        let clear = radius + BUILD_CLEARANCE;
        let eye = cameras.single().map(|(_, t)| t.translation());
        let near_eye = eye.is_ok_and(|e| e.distance(world) < clear);
        if near_eye {
            return;
        }
    }

    // The touched box, in world samples.
    let (min, max) = match hit {
        CursorHit::Window(hit) => {
            let (min, max) = brush(&mut terrain, hit, radius, dig, build.0, strength);
            edits.record(&terrain, min, max);
            let o = terrain.origin();
            // The far patch's copy of these samples follows.
            if let Some(far) = patch.0.as_mut() {
                copy_box(&terrain, far, min + o, max + o);
            }
            (min + o, max + o)
        }
        CursorHit::Far(hit) => {
            let Some(far) = patch.0.as_mut() else { return };
            let po = far.origin();
            let (min, max) = brush(far, hit, radius, dig, build.0, strength);
            edits.record(far, min, max);
            let (min, max) = (min + po, max + po);
            // Any of it inside the window: the window takes it too.
            copy_box(far, &mut terrain, min, max);
            (min, max)
        }
    };
    dirty.0.extend(NodeKey::level_zero_reading(min, max));
    lod.edited(min, max);
    // Torches go with the ground dug from under them (respawned only if one did).
    if dig && torches.bypass_change_detection().take_in(min.as_vec3() - 0.5, max.as_vec3() + 0.5) {
        torches.set_changed();
    }
    if let Some(job) = &mut moving.0 {
        job.edited.push((min, max));
    }
}
