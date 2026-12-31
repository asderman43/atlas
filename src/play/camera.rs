//! The noclip camera: WASD flies along the view, Space up, Ctrl down, Shift
//! fast, the wheel sets the speed. A click locks the mouse to look around
//! (E/R/Q then aim at the crosshair); Esc frees it. It goes through
//! anything. The window follows the camera itself.

use crate::dev::config::config;
use crate::render::MainCamera;
use bevy::input::mouse::{AccumulatedMouseMotion, AccumulatedMouseScroll};
use bevy::prelude::*;
use bevy::window::{CursorGrabMode, CursorOptions, PrimaryWindow};

/// The wheel keeps the speed in this range.
const SPEED_RANGE: (f32, f32) = (2.0, 400.0);
/// Radians per pixel of mouse motion, times the player's sensitivity.
const LOOK: f32 = 0.0025;

#[derive(Component)]
pub struct NoclipCamera {
    pub yaw: f32,
    pub pitch: f32,
    pub speed: f32,
}

impl NoclipCamera {
    /// Yaw and pitch of a transform's view.
    pub fn from_transform(t: &Transform) -> Self {
        let (yaw, pitch, _) = t.rotation.to_euler(EulerRot::YXZ);
        NoclipCamera { yaw, pitch, speed: config().controls.fly_speed }
    }
}

/// The crosshair, shown while the mouse is locked.
#[derive(Component)]
struct Crosshair;

pub struct NoclipPlugin {
    /// Takes input (scripted views keep their camera still).
    pub enabled: bool,
}

impl Plugin for NoclipPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, spawn_crosshair);
        if self.enabled {
            app.add_systems(Update, (grab_mouse, fly_noclip).chain());
        }
    }
}

/// Whether the mouse is locked to the window (look mode).
pub fn mouse_locked(cursor: &CursorOptions) -> bool {
    cursor.grab_mode != CursorGrabMode::None
}

fn spawn_crosshair(mut commands: Commands) {
    commands.spawn((
        Crosshair,
        Text::new("+"),
        TextFont { font_size: FontSize::Px(22.0), ..default() },
        TextColor(Color::srgba(1.0, 1.0, 1.0, 0.8)),
        Node { position_type: PositionType::Absolute, left: Val::Percent(50.0), top: Val::Percent(50.0), margin: UiRect { left: Val::Px(-6.0), top: Val::Px(-14.0), ..default() }, ..default() },
        Visibility::Hidden,
    ));
}

fn grab_mouse(
    mouse: Res<ButtonInput<MouseButton>>,
    keys: Res<ButtonInput<KeyCode>>,
    mut windows: Query<(&Window, &mut CursorOptions), With<PrimaryWindow>>,
    mut crosshair: Query<&mut Visibility, With<Crosshair>>,
) {
    let Ok((window, mut cursor)) = windows.single_mut() else { return };
    let lock = if keys.just_pressed(KeyCode::Escape) || !window.focused {
        false
    } else if mouse.just_pressed(MouseButton::Left) && !mouse_locked(&cursor) {
        true
    } else {
        mouse_locked(&cursor)
    };
    if lock != mouse_locked(&cursor) {
        // Locked where the platform can; confined (X11) otherwise.
        cursor.grab_mode = if lock { CursorGrabMode::Locked } else { CursorGrabMode::None };
        cursor.visible = !lock;
    }
    if let Ok(mut v) = crosshair.single_mut() {
        v.set_if_neq(if lock { Visibility::Inherited } else { Visibility::Hidden });
    }
}

fn fly_noclip(
    time: Res<Time>,
    keys: Res<ButtonInput<KeyCode>>,
    motion: Res<AccumulatedMouseMotion>,
    scroll: Res<AccumulatedMouseScroll>,
    cursors: Query<&CursorOptions, With<PrimaryWindow>>,
    mut camera: Query<(&mut Transform, &mut NoclipCamera), MainCamera>,
) {
    let Ok((mut t, mut cam)) = camera.single_mut() else { return };
    let locked = cursors.single().is_ok_and(mouse_locked);
    if locked {
        let look = LOOK * config().controls.sensitivity;
        cam.yaw -= motion.delta.x * look;
        cam.pitch = (cam.pitch - motion.delta.y * look).clamp(-1.55, 1.55);
    }
    if scroll.delta.y != 0.0 {
        cam.speed = (cam.speed * 1.2f32.powf(scroll.delta.y.signum())).clamp(SPEED_RANGE.0, SPEED_RANGE.1);
    }
    t.rotation = Quat::from_euler(EulerRot::YXZ, cam.yaw, cam.pitch, 0.0);
    let held = |k: KeyCode| if keys.pressed(k) { 1.0f32 } else { 0.0 };
    let forward = held(KeyCode::KeyW) - held(KeyCode::KeyS);
    let right = held(KeyCode::KeyD) - held(KeyCode::KeyA);
    let up = held(KeyCode::Space) - held(KeyCode::ControlLeft).max(held(KeyCode::ControlRight));
    let dir = *t.forward() * forward + *t.right() * right + Vec3::Y * up;
    if dir != Vec3::ZERO {
        let fast = if keys.pressed(KeyCode::ShiftLeft) || keys.pressed(KeyCode::ShiftRight) { config().controls.fast } else { 1.0 };
        t.translation += dir.normalize() * cam.speed * fast * time.delta_secs().min(0.1);
    }
}
