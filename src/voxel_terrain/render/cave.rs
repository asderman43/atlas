//! Caves after dark (`docs/caves-and-mountains.md` §3): underground, the
//! distance fog closes in and turns near black, and the character carries
//! a lantern.
//!
//! A point is under rock when the window has rock above it in its column.
//! Both fade in and out over about a second, so walking into a cave mouth
//! doesn't switch the light.

use crate::voxel_terrain::render::MainCamera;
use bevy::{pbr::FogFalloff, prelude::*};

use crate::voxel_terrain::{
    player::{PlayMode, Player},
    stream::TerrainLod,
    world::{generator::WorldGen, terrain::Terrain},
};

/// Fog in a cave: colour, start, end.
pub const CAVE_FOG: (Color, f32, f32) = (Color::srgb(0.012, 0.016, 0.022), 6.0, 90.0);

/// The lantern's light, its reach and colour.
pub const LANTERN: (f32, f32, Color) = (1_500_000.0, 32.0, Color::srgb(1.0, 0.78, 0.5));

/// How fast "underground" fades in or out, per second.
const FADE: f32 = 1.2;

/// Whether world point `p` is under rock: a solid sample over it in its
/// column, up to the window's top. `None` outside the window.
pub fn under_rock(terrain: &Terrain, p: Vec3) -> Option<bool> {
    let local = (p - terrain.origin().as_vec3()).floor().as_ivec3();
    let [nx, ny, nz] = terrain.dims().map(|d| d as i32);
    if local.cmplt(IVec3::ZERO).any() || local.x >= nx || local.z >= nz {
        return None;
    }
    Some((local.y + 1..ny).any(|y| terrain.solid(IVec3::new(local.x, y, local.z))))
}

/// How enclosed world point `p` is, 0 to 1: the share of points round it
/// (a 5×5 grid 3 units apart, at its height) that are under rock, so a
/// small arch or overhang barely counts and a tunnel fully. `None` outside
/// the window, where `beyond` answers instead.
pub fn enclosure(terrain: &Terrain, p: Vec3, beyond: impl Fn(Vec3) -> Option<bool>) -> Option<f32> {
    let at = |q: Vec3| under_rock(terrain, q).or_else(|| beyond(q));
    at(p)?;
    let (mut under, mut all) = (0, 0);
    for dz in -2..=2 {
        for dx in -2..=2 {
            if let Some(u) = at(p + Vec3::new(dx as f32, 0.0, dz as f32) * 3.0) {
                all += 1;
                under += u as u32;
            }
        }
    }
    Some(under as f32 / all as f32)
}

/// Outside the window (below it: it never goes under band 0, where the
/// deep caves are), whether `p` is under the generated ground by more than
/// a few units. Edits there don't count.
pub fn under_ground(gen: &WorldGen, p: Vec3) -> bool {
    p.y < gen.shape(p.x, p.z).height - 4.0
}

/// How far underground the eye and the lantern are, 0 to 1, eased; and
/// the fog the scene's materials were last given.
#[derive(Resource, Default)]
pub struct Underground {
    pub eye: f32,
    pub lantern: f32,
    fog: Option<(Color, f32, f32)>,
    /// The last enclosures worked out, and where: they are recomputed only
    /// when their point moves (each is 25 column scans, or generator
    /// columns outside the window).
    targets: [Option<(Vec3, Option<f32>)>; 2],
}

/// The lantern: a point light following the character (the camera in the
/// free view).
#[derive(Component)]
pub struct Lantern;

pub fn spawn_lantern(mut commands: Commands) {
    commands.spawn((
        Lantern,
        PointLight { intensity: 0.0, range: LANTERN.1, color: LANTERN.2, shadows_enabled: false, ..default() },
        Transform::default(),
    ));
}

/// The fog between `day` and the cave's, `t` of the way.
pub fn fog_at(day: (Color, f32, f32), t: f32) -> (Color, f32, f32) {
    let t = t * t * (3.0 - 2.0 * t);
    let (a, b) = (day.0.to_linear(), CAVE_FOG.0.to_linear());
    let colour = Color::LinearRgba(a.mix(&b, t));
    // Distances blend in log space, so the cave's short fog arrives
    // smoothly instead of all at the end.
    let lerp = |x: f32, y: f32| (x.ln() + (y.ln() - x.ln()) * t).exp();
    (colour, lerp(day.1, CAVE_FOG.1), lerp(day.2, CAVE_FOG.2))
}

#[allow(clippy::too_many_arguments)]
pub fn cave_light(
    day: Res<DayFog>,
    time: Res<Time>,
    terrain: Res<Terrain>,
    lod: Option<Res<TerrainLod>>,
    mode: Res<PlayMode>,
    mut under: ResMut<Underground>,
    mut cameras: Query<(&GlobalTransform, &mut DistanceFog), MainCamera>,
    players: Query<&Player>,
    mut lanterns: Query<(&mut Transform, &mut PointLight), With<Lantern>>,
) {
    let Ok((eye, mut fog)) = cameras.single_mut() else { return };
    let eye = eye.translation();
    let carrier = match players.single() {
        Ok(p) if mode.on => p.feet + Vec3::Y * 1.5,
        _ => eye,
    };
    let step = FADE * time.delta_secs();
    let ease = |v: &mut f32, target: Option<f32>| {
        let Some(t) = target else { return };
        *v += (t - *v).clamp(-step, step);
    };
    let beyond = |q: Vec3| lod.as_ref().map(|l| under_ground(&l.gen, q));
    let mut target = |k: usize, p: Vec3| match under.targets[k] {
        Some((at, t)) if at.distance_squared(p) < 0.25 => t,
        _ => {
            let t = enclosure(&terrain, p, beyond);
            under.targets[k] = Some((p, t));
            t
        }
    };
    let (te, tl) = (target(0, eye), target(1, carrier));
    ease(&mut under.eye, te);
    ease(&mut under.lantern, tl);
    if let Ok((mut at, mut light)) = lanterns.single_mut() {
        // Held up and a little ahead of the face, so it lights the floor.
        at.translation = carrier + Vec3::Y * 0.4;
        // Lit underground, and at night anywhere.
        let night = 1.0 - day.1;
        light.intensity = LANTERN.0 * under.lantern.max(night * 0.7);
    }
    let want = fog_at(day.0, under.eye);
    if under.fog.is_some_and(|f| f == want) {
        return;
    }
    under.fog = Some(want);
    fog.color = want.0;
    fog.falloff = FogFalloff::Linear { start: want.1, end: want.2 };
}

/// The daylight fog the cave fog blends from, and how much it is day (1)
/// or night (0) (`render/daylight.rs`).
#[derive(Resource)]
pub struct DayFog(pub (Color, f32, f32), pub f32);

#[cfg(test)]
mod tests {
    use super::*;

    /// A one-chunk window at world chunk (1, 0, 1), ground at y 0, with a
    /// rock roof (y 3..5) over x < 20: a cave there, open sky elsewhere.
    fn half_roofed() -> Terrain {
        use crate::voxel_terrain::isosurface::{Material, Sample};
        let mut terrain = Terrain::new_at(UVec3::ONE, IVec3::new(1, 0, 1));
        let [nx, _, nz] = terrain.dims();
        let rock = Sample::new(255, Material::Stone);
        for z in 0..nz {
            for x in 0..nx {
                terrain.set(x, 0, z, rock);
                if x < 20 {
                    for y in 3..5 {
                        terrain.set(x, y, z, rock);
                    }
                }
            }
        }
        terrain
    }

    #[test]
    fn under_the_roof_is_underground_and_beyond_it_open() {
        let terrain = half_roofed();
        let o = terrain.origin().as_vec3();
        assert_eq!(under_rock(&terrain, o + Vec3::new(5.0, 2.0, 20.0)), Some(true));
        assert_eq!(under_rock(&terrain, o + Vec3::new(5.0, 6.0, 20.0)), Some(false), "on the roof");
        assert_eq!(under_rock(&terrain, o + Vec3::new(30.0, 2.0, 20.0)), Some(false));
        assert_eq!(under_rock(&terrain, Vec3::ZERO), None, "outside the window");
        // Deep in: enclosed; at the roof's edge, partly.
        let none = |_| None;
        assert_eq!(enclosure(&terrain, o + Vec3::new(5.0, 2.0, 20.0), none), Some(1.0));
        let edge = enclosure(&terrain, o + Vec3::new(20.5, 2.0, 20.0), none).unwrap();
        assert!(edge > 0.2 && edge < 0.8, "{edge}");
    }

    #[test]
    fn fog_runs_from_day_to_cave() {
        let day = (Color::srgb(0.6, 0.7, 0.9), 260.0, 3200.0);
        let a = fog_at(day, 0.0);
        assert!((a.1 - 260.0).abs() < 0.01 && (a.2 - 3200.0).abs() < 0.1);
        let b = fog_at(day, 1.0);
        assert!((b.1 - CAVE_FOG.1).abs() < 0.01 && (b.2 - CAVE_FOG.2).abs() < 0.01);
        let mid = fog_at(day, 0.5);
        assert!(mid.2 < 3200.0 && mid.2 > CAVE_FOG.2);
    }
}
