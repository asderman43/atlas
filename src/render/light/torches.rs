//! Torches you place (`docs/design/caves-and-mountains.md` §3): Q at the cursor
//! leaves one, or takes back the one there. Each is a stick with a glowing
//! flame, left behind. The terrain has their light in its vertices
//! (`render/relight/spread.rs`), any number of them. They are saved with the
//! world (save version 12) and go with the ground dug from under them.
//!
//! In the old lighting (`--experiment lit`) each is a point light, and those
//! are capped: only the [`LIT`] torches nearest the camera, within
//! [`LIT_REACH`], shine; the rest show their flame alone. Clustered forward
//! lighting copes with a few dozen point lights, not with hundreds.

use crate::render::MainCamera;
use bevy::{light::NotShadowCaster, prelude::*};

/// Every torch, by the world point at its foot.
#[derive(Resource, Default, Clone, Debug, PartialEq)]
pub struct Torches(pub Vec<Vec3>);

impl Torches {
    /// Takes back the torch nearest `p` within `reach`, if any.
    pub fn take_near(&mut self, p: Vec3, reach: f32) -> bool {
        let nearest = self.0.iter().enumerate().map(|(i, t)| (i, t.distance(p))).filter(|&(_, d)| d < reach).min_by(|a, b| a.1.total_cmp(&b.1));
        nearest.map(|(i, _)| self.0.swap_remove(i)).is_some()
    }

    /// Takes back every torch whose foot is in the world box `lo..=hi`.
    /// Returns whether any was.
    pub fn take_in(&mut self, lo: Vec3, hi: Vec3) -> bool {
        let n = self.0.len();
        self.0.retain(|t| t.cmplt(lo).any() || t.cmpgt(hi).any());
        self.0.len() != n
    }
}

/// Where the flame of a torch with its foot at `foot` is.
pub(crate) fn flame(foot: Vec3) -> Vec3 {
    foot + Vec3::Y * FLAME
}

const FLAME: f32 = 0.92;

/// How close to a torch Q must point to take it back.
pub const TAKE_REACH: f32 = 1.5;
/// Torches lit at once: the nearest to the camera.
pub const LIT: usize = 24;
/// No torch farther than this from the camera is lit.
pub const LIT_REACH: f32 = 160.0;
/// A torch's light: intensity, reach, colour (the lantern's colour).
const LIGHT: (f32, f32, Color) = (900_000.0, 22.0, Color::srgb(1.0, 0.72, 0.42));

/// A torch's entity; its light is a child.
#[derive(Component)]
pub struct Torch(Vec3);

#[derive(Component)]
pub struct TorchLight;

/// Meshes and materials shared by every torch.
#[derive(Resource)]
pub struct TorchAssets {
    stick: Handle<Mesh>,
    flame: Handle<Mesh>,
    wood: Handle<StandardMaterial>,
    fire: Handle<StandardMaterial>,
}

pub struct TorchPlugin;

impl Plugin for TorchPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Torches>().add_systems(Startup, make_assets).add_systems(Update, (spawn_torches, light_nearest).chain());
    }
}

fn make_assets(mut commands: Commands, mut meshes: ResMut<Assets<Mesh>>, mut materials: ResMut<Assets<StandardMaterial>>) {
    commands.insert_resource(TorchAssets {
        stick: meshes.add(Cuboid::new(0.12, 0.8, 0.12)),
        flame: meshes.add(Cuboid::new(0.2, 0.2, 0.2)),
        wood: materials.add(StandardMaterial { base_color: Color::srgb(0.36, 0.22, 0.11), perceptual_roughness: 0.9, unlit: !super::lit(), ..default() }),
        fire: materials.add(StandardMaterial {
            base_color: Color::srgb(1.0, 0.75, 0.3),
            emissive: LinearRgba::rgb(14.0, 6.0, 1.2),
            unlit: true,
            ..default()
        }),
    });
}

/// Keeps one entity per torch: respawns them all when the list changes (a
/// few dozen at most, on a key press or a load).
fn spawn_torches(mut commands: Commands, torches: Res<Torches>, assets: Option<Res<TorchAssets>>, existing: Query<Entity, With<Torch>>) {
    let Some(assets) = assets else { return };
    if !torches.is_changed() {
        return;
    }
    for e in &existing {
        commands.entity(e).despawn();
    }
    for &foot in &torches.0 {
        commands
            .spawn((Torch(foot), Transform::from_translation(foot), Visibility::Inherited))
            .with_children(|t| {
                t.spawn((Mesh3d(assets.stick.clone()), MeshMaterial3d(assets.wood.clone()), Transform::from_xyz(0.0, 0.4, 0.0), NotShadowCaster));
                // A diamond: the cube on its corner.
                let tilt = Quat::from_rotation_y(std::f32::consts::FRAC_PI_4) * Quat::from_rotation_x(0.6155);
                t.spawn((Mesh3d(assets.flame.clone()), MeshMaterial3d(assets.fire.clone()), Transform::from_xyz(0.0, FLAME, 0.0).with_rotation(tilt), NotShadowCaster));
                t.spawn((
                    TorchLight,
                    PointLight { intensity: LIGHT.0, range: LIGHT.1, color: LIGHT.2, shadow_maps_enabled: false, ..default() },
                    Transform::from_xyz(0.0, 1.1, 0.0),
                    Visibility::Hidden,
                ));
            });
    }
}

/// Lights the nearest torches, each flickering a little on its own.
fn light_nearest(
    time: Res<Time>,
    camera: Query<&GlobalTransform, MainCamera>,
    torches: Query<(&Torch, &Children)>,
    mut lights: Query<(&mut Visibility, &mut PointLight), With<TorchLight>>,
) {
    // Torches shine only in the old lighting.
    if !super::lit() {
        return;
    }
    let Ok(eye) = camera.single().map(|t| t.translation()) else { return };
    let mut near: Vec<(f32, &Children, Vec3)> = torches.iter().map(|(t, c)| (t.0.distance(eye), c, t.0)).filter(|(d, _, _)| *d < LIT_REACH).collect();
    near.sort_by(|a, b| a.0.total_cmp(&b.0));
    let lit: Vec<Entity> = near.iter().take(LIT).flat_map(|(_, c, _)| c.iter()).collect();
    let phase: Vec<(Entity, f32)> = near.iter().take(LIT).flat_map(|(_, c, p)| c.iter().map(move |e| (e, p.x * 0.37 + p.z * 0.61))).collect();
    let t = time.elapsed_secs();
    for (_, children) in torches.iter() {
        for e in children.iter() {
            let Ok((mut vis, mut light)) = lights.get_mut(e) else { continue };
            let on = lit.contains(&e);
            let want = if on { Visibility::Inherited } else { Visibility::Hidden };
            if *vis != want {
                *vis = want;
            }
            if let Some(&(_, ph)) = phase.iter().find(|(x, _)| *x == e) {
                let flicker = 0.9 + 0.06 * (t * 7.3 + ph).sin() + 0.04 * (t * 13.1 + ph * 2.0).sin();
                light.intensity = LIGHT.0 * flicker;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn torches_are_taken_back_by_point_and_by_box() {
        let mut t = Torches(vec![Vec3::new(0.0, 10.0, 0.0), Vec3::new(5.0, 10.0, 0.0), Vec3::new(5.0, 10.0, 5.0)]);
        assert!(!t.take_near(Vec3::new(2.5, 10.0, 0.0), TAKE_REACH));
        assert!(t.take_near(Vec3::new(4.6, 10.2, 0.1), TAKE_REACH));
        assert_eq!(t.0.len(), 2);
        assert!(t.take_in(Vec3::new(4.0, 8.0, 4.0), Vec3::new(6.0, 12.0, 6.0)));
        assert_eq!(t.0, vec![Vec3::new(0.0, 10.0, 0.0)]);
        assert!(!t.take_in(Vec3::new(4.0, 8.0, 4.0), Vec3::new(6.0, 12.0, 6.0)));
    }
}
