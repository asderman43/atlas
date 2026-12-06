//! The playable character (`docs/character.md`): a kinematic capsule that
//! walks, jumps and swims, colliding with the level-0 terrain meshes
//! ([`TerrainLod::colliders_near`]). The orbit camera's focus follows its
//! head, so the window follows it too. Tab switches to the free camera and
//! back.

use crate::voxel_terrain::render::MainCamera;
use bevy::prelude::*;
use bevy_panorbit_camera::PanOrbitCamera;

use super::{
    stream::TerrainLod,
    water::render::WaterField,
    world::{
        collide::{resolve_capsule, Capsule},
        terrain::Terrain,
    },
};

/// Capsule radius and full height, in world units (a cell is a metre).
pub const RADIUS: f32 = 0.4;
pub const HEIGHT: f32 = 1.8;
/// Seconds to wait for ground under the focus before placing the character
/// on whatever is under a point high above it.
const PLACE_WAIT: f32 = 2.0;
/// The camera's focus above the feet.
const EYE: f32 = 1.6;

const WALK: f32 = 5.0;
const RUN: f32 = 9.0;
const GROUND_ACCEL: f32 = 40.0;
const AIR_ACCEL: f32 = 8.0;
const GRAVITY: f32 = 25.0;
const JUMP: f32 = 8.5;
/// A contact normal at least this far up (cos 50°) is ground.
const GROUND_NORMAL: f32 = 0.64;
/// Swimming: speed, the push up while the shoulders are under, gravity
/// left over, drag per second, and the stroke up with Space.
const SWIM: f32 = 3.5;
const BUOYANCY: f32 = 30.0;
const WATER_GRAVITY: f32 = 6.0;
const WATER_DRAG: f32 = 3.0;
const STROKE: f32 = 14.0;
/// Where the body counts as in water, and where it floats, above the feet.
const CHEST: f32 = 1.0;
const SHOULDERS: f32 = 1.35;
/// Fallen this far under the lowest ground loaded: put back on top.
const FALL_LIMIT: f32 = 300.0;
/// A camera focus moved further than this from where the character put it
/// (a save loaded) takes the character with it.
const TELEPORT: f32 = 3.0;

/// Whether the character is played (else the free camera, as before).
#[derive(Resource)]
pub struct PlayMode {
    pub on: bool,
}

/// The character: its feet, velocity and state.
#[derive(Component, Default)]
pub struct Player {
    pub feet: Vec3,
    pub velocity: Vec3,
    pub grounded: bool,
    pub swimming: bool,
    /// Put on the ground yet (it waits until the terrain under it is built).
    placed: bool,
    /// The focus it last gave the camera.
    focus: Vec3,
    /// How long it has waited to be placed with no ground under the focus.
    waited: f32,
}

impl Player {
    fn capsule(&self) -> Capsule {
        Capsule { bottom: self.feet + Vec3::Y * RADIUS, top: self.feet + Vec3::Y * (HEIGHT - RADIUS), radius: RADIUS }
    }
}

pub struct PlayerPlugin {
    /// Start in the character (else the free camera: scripted runs).
    pub play: bool,
}

impl Plugin for PlayerPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(PlayMode { on: self.play })
            .add_systems(Startup, spawn_player)
            .add_systems(Update, (toggle_play, move_player).chain().run_if(crate::voxel_terrain::demo::world_ready));
    }
}

fn spawn_player(mut commands: Commands, mut meshes: ResMut<Assets<Mesh>>, mut materials: ResMut<Assets<StandardMaterial>>) {
    let body = materials.add(StandardMaterial { base_color: Color::srgb(0.85, 0.25, 0.2), perceptual_roughness: 0.8, ..default() });
    let visor = materials.add(StandardMaterial { base_color: Color::srgb(0.95, 0.9, 0.6), perceptual_roughness: 0.6, ..default() });
    let visor = (
        Mesh3d(meshes.add(Cuboid::new(0.5, 0.18, 0.2))),
        MeshMaterial3d(visor),
        // Facing -z, like a camera: the front of the head.
        Transform::from_xyz(0.0, 0.5, -0.33),
    );
    commands.spawn((
        Name::new("Player"),
        Player::default(),
        Mesh3d(meshes.add(Capsule3d::new(RADIUS, HEIGHT - 2.0 * RADIUS))),
        MeshMaterial3d(body),
        Transform::default(),
        Visibility::Hidden,
        children![visor],
    ));
}

/// Tab: the character or the free camera.
fn toggle_play(keys: Res<ButtonInput<KeyCode>>, mut mode: ResMut<PlayMode>, mut players: Query<&mut Player>) {
    if keys.just_pressed(KeyCode::Tab) {
        mode.on = !mode.on;
        // Back in the character: it takes the camera's focus, wherever the
        // free camera went.
        if mode.on {
            for mut p in &mut players {
                p.placed = false;
            }
        }
    }
}

/// The highest ground in the loaded colliders under `p`, searching down
/// from `p.y + above`.
fn ground_under(lod: &TerrainLod, p: Vec3, above: f32) -> Option<f32> {
    let top = p.y + above;
    let lo = Vec3::new(p.x - 0.01, top - 400.0, p.z - 0.01);
    let hi = Vec3::new(p.x + 0.01, top, p.z + 0.01);
    let mut best: Option<f32> = None;
    for c in lod.colliders_near(lo, hi) {
        c.for_each_near(lo, hi, |&[a, b, d]| {
            // The vertical line through p against the triangle, in xz.
            let (u, v, w) = (a.xz(), b.xz(), d.xz());
            let det = (v - u).perp_dot(w - u);
            if det.abs() < 1e-9 {
                return;
            }
            let q = p.xz() - u;
            let (s, t) = ((q).perp_dot(w - u) / det, (v - u).perp_dot(q) / det);
            if s < 0.0 || t < 0.0 || s + t > 1.0 {
                return;
            }
            let y = a.y + s * (b.y - a.y) + t * (d.y - a.y);
            if y <= top && best.is_none_or(|b| y > b) {
                best = Some(y);
            }
        });
    }
    best
}

type OrbitCamera = (&'static Transform, &'static mut PanOrbitCamera);

#[allow(clippy::too_many_arguments)]
fn move_player(
    time: Res<Time>,
    keys: Res<ButtonInput<KeyCode>>,
    mode: Res<PlayMode>,
    lod: Res<TerrainLod>,
    terrain: Res<Terrain>,
    field: Res<WaterField>,
    mut players: Query<(&mut Player, &mut Transform, &mut Visibility)>,
    mut camera: Query<OrbitCamera, (MainCamera, Without<Player>)>,
) {
    let Ok((mut player, mut transform, mut visibility)) = players.single_mut() else { return };
    let Ok((camera, mut orbit)) = camera.single_mut() else { return };
    if !mode.on {
        return;
    }
    let p = &mut *player;

    // Placed at the camera's focus (the start, a load, back from the free
    // camera), once the ground there is built.
    if p.placed && (orbit.target_focus - p.focus).length() > TELEPORT {
        p.placed = false;
    }
    if !p.placed {
        let at = orbit.target_focus;
        if !lod.level_zero_built(at) {
            return;
        }
        // Ground under the focus first. Its colliders may still be coming
        // (a cave below the window, which then moves down to it), so give
        // them a moment before looking from high above (a focus inside the
        // ground: terrain that changed under a save).
        let below = ground_under(&lod, at, 2.0);
        if below.is_none() {
            p.waited += time.delta_secs();
        }
        let Some(y) = below.or_else(|| (p.waited > PLACE_WAIT).then(|| ground_under(&lod, at, 200.0)).flatten()) else { return };
        p.waited = 0.0;
        p.feet = Vec3::new(at.x, y + 0.05, at.z);
        p.velocity = Vec3::ZERO;
        p.placed = true;
        *visibility = Visibility::Inherited;
    }
    // The ground under it is being rebuilt or isn't loaded: wait.
    if !lod.level_zero_built(p.feet) {
        return;
    }

    let dt = time.delta_secs().min(0.05);
    // Input, relative to the camera's heading.
    let forward = (camera.forward().as_vec3() * Vec3::new(1.0, 0.0, 1.0)).normalize_or(Vec3::NEG_Z);
    let right = forward.cross(Vec3::Y);
    let mut wish = Vec3::ZERO;
    for (key, dir) in [(KeyCode::KeyW, forward), (KeyCode::KeyS, -forward), (KeyCode::KeyD, right), (KeyCode::KeyA, -right)] {
        if keys.pressed(key) {
            wish += dir;
        }
    }
    let wish = wish.normalize_or_zero();
    let running = keys.pressed(KeyCode::ShiftLeft) || keys.pressed(KeyCode::ShiftRight);

    // In water at the chest: swim.
    let local = |h: f32| p.feet + Vec3::Y * h - terrain.origin().as_vec3();
    p.swimming = field.value_at(local(CHEST)) > 0.0;
    if p.swimming {
        let target = wish * SWIM * if running { 1.6 } else { 1.0 };
        let h = p.velocity.xz().move_towards(target.xz(), GROUND_ACCEL * 0.5 * dt);
        p.velocity.x = h.x;
        p.velocity.z = h.y;
        let under = field.value_at(local(SHOULDERS)) > 0.0;
        p.velocity.y += (if under { BUOYANCY } else { 0.0 } - WATER_GRAVITY) * dt;
        if keys.pressed(KeyCode::Space) {
            p.velocity.y += STROKE * dt;
        }
        p.velocity *= (1.0 - WATER_DRAG * dt).max(0.0);
    } else {
        let speed = if running { RUN } else { WALK };
        let accel = if p.grounded { GROUND_ACCEL } else { AIR_ACCEL };
        let h = p.velocity.xz().move_towards(wish.xz() * speed, accel * dt);
        p.velocity.x = h.x;
        p.velocity.z = h.y;
        p.velocity.y -= GRAVITY * dt;
        if p.grounded && keys.just_pressed(KeyCode::Space) {
            p.velocity.y = JUMP;
        }
    }

    // Move in substeps of at most half a radius, pushing out of the
    // terrain after each.
    let travel = p.velocity * dt;
    let steps = ((travel.length() / (RADIUS * 0.5)).ceil() as usize).clamp(1, 32);
    let mut grounded = false;
    for _ in 0..steps {
        p.feet += travel / steps as f32;
        let capsule = p.capsule();
        let reach = Vec3::splat(RADIUS + 0.5);
        let colliders = lod.colliders_near(capsule.bottom.min(capsule.top) - reach, capsule.bottom.max(capsule.top) + reach);
        let near = |lo: Vec3, hi: Vec3, f: &mut dyn FnMut(&[Vec3; 3])| {
            for c in &colliders {
                c.for_each_near(lo, hi, &mut *f);
            }
        };
        let (mut moved, contacts) = resolve_capsule(capsule, 6, &near);
        // Pushed up off a slope: straight up instead, by as much as reaches
        // the same plane, so standing on a slope doesn't slide down it.
        if moved.length_squared() > 0.0 && moved.normalize().y > GROUND_NORMAL {
            moved = Vec3::Y * (moved.length_squared() / moved.y);
        }
        p.feet += moved;
        for c in contacts {
            if c.normal.y > GROUND_NORMAL {
                grounded = true;
            }
            let into = p.velocity.dot(c.normal);
            if into < 0.0 {
                p.velocity -= c.normal * into;
            }
        }
    }
    p.grounded = grounded;
    // On the ground with no input: stop, instead of creeping.
    if p.grounded && wish == Vec3::ZERO && !p.swimming {
        p.velocity.x *= (1.0 - 12.0 * dt).max(0.0);
        p.velocity.z *= (1.0 - 12.0 * dt).max(0.0);
    }

    // Fell out of the world (through a hole in the meshes): back on top.
    if p.feet.y < terrain.origin().y as f32 - FALL_LIMIT {
        p.placed = false;
    }

    // The body faces where it is going.
    transform.translation = p.feet + Vec3::Y * HEIGHT * 0.5;
    let heading = p.velocity.xz();
    if heading.length() > 0.5 {
        let target = Quat::from_rotation_y(f32::atan2(-heading.x, -heading.y));
        transform.rotation = transform.rotation.slerp(target, (12.0 * dt).min(1.0));
    }

    // The camera follows the head: its target, which it glides to (setting
    // `focus` too would skip its update: it moves only toward a target).
    let focus = p.feet + Vec3::Y * EYE;
    orbit.target_focus = focus;
    p.focus = focus;
}
