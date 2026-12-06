//! Day and night (`docs/day-night.md`): the sun crosses the sky in
//! [`DAY_SECS`], the moon takes its place below the horizon, and the light,
//! the ambient, the terrain's hemisphere fill, the fog, the sky and the
//! water follow. Screenshot runs hold the time still (`BEVY_VERSE_TIME`
//! picks it), so runs compare; N held runs it sixty times as fast.

use crate::voxel_terrain::{
    render::{
        cave::{DayFog, WaterFogMaterials},
        sea::{SeaMaterial, SeaMaterials},
        sky::{Sky, SkyMaterial},
        terrain_material::TerrainMaterial,
    },
    stream::TerrainLod,
    water::render::WaterMaterial,
};
use bevy::prelude::*;
use std::f32::consts::TAU;

/// One day and night, in seconds (Minecraft's: twenty minutes).
pub const DAY_SECS: f32 = 1200.0;
/// The time the world starts at: mid-morning, the sun about where the
/// fixed one stood.
pub const START: f32 = 0.12;
/// How far the sun's path leans from passing overhead.
const TILT: f32 = 0.45;
/// N held: this many times as fast.
const FAST: f32 = 60.0;

/// The time of day: 0 sunrise, ¼ noon, ½ sunset, ¾ midnight.
#[derive(Resource)]
pub struct DayCycle {
    pub t: f32,
    /// Whether time runs (off in screenshot runs).
    pub running: bool,
    /// The light last handed to the materials, to skip updates that change
    /// nothing visible.
    last: Option<Light>,
    /// A lightning flash is lighting the scene (the materials are put back
    /// when it is over).
    flashing: bool,
}

impl DayCycle {
    pub fn new(t: f32, running: bool) -> Self {
        DayCycle { t: t.rem_euclid(1.0), running, last: None, flashing: false }
    }

    /// The sun's direction (toward it) at this time; below the horizon at
    /// night.
    pub fn sun(&self) -> Vec3 {
        sun_at(self.t)
    }

    /// Everything the scene's light is set from (clear sky).
    pub fn light(&self) -> Light {
        light_at(self.t, 0.0)
    }
}

/// The sun's direction at time `t`.
pub fn sun_at(t: f32) -> Vec3 {
    let a = t * TAU;
    let east = Vec3::new(-1.0, 0.0, 1.0).normalize();
    let south = Vec3::new(1.0, 0.0, 1.0).normalize();
    (east * a.cos() + (Vec3::Y * TILT.cos() + south * TILT.sin()) * a.sin()).normalize()
}

/// The scene's light at one time of day.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Light {
    /// Toward the light that casts shadows: the sun by day, the moon by
    /// night.
    pub dir: Vec3,
    pub illuminance: f32,
    pub colour: Vec3,
    /// 1 by day, 0 by night.
    pub day: f32,
    pub ambient: f32,
    pub ambient_colour: Vec3,
    /// The terrain's hemisphere fill: tint (rgb) and strength (w).
    pub fill: Vec4,
    pub fog: Vec3,
    pub zenith: Vec3,
    /// How much of the night sky shows: stars, and the moon's disc.
    pub night: f32,
    /// Sunrise and sunset: warm haze and clouds.
    pub dusk: f32,
    /// Fog start and end.
    pub fog_range: Vec2,
    /// Rain (`render/weather.rs`): overcast sky, dim light.
    pub rain: f32,
}

fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Daylight fog and sky, as the fixed sky had them.
pub const DAY_FOG: Vec3 = Vec3::new(0.62, 0.77, 0.94);
const DAY_ZENITH: Vec3 = Vec3::new(0.24, 0.47, 0.86);
const NIGHT_FOG: Vec3 = Vec3::new(0.035, 0.045, 0.09);
const NIGHT_ZENITH: Vec3 = Vec3::new(0.008, 0.012, 0.035);
const DUSK_FOG: Vec3 = Vec3::new(0.88, 0.56, 0.42);
const RAIN_FOG: Vec3 = Vec3::new(0.46, 0.5, 0.55);

/// Clear, unless `rain` (0..1) dims and greys it.
pub fn light_at(t: f32, rain: f32) -> Light {
    let sun = sun_at(t);
    let day = smoothstep(-0.12, 0.18, sun.y);
    let up = sun.y >= 0.0;
    let height = smoothstep(0.0, 0.2, sun.y.abs());
    let (dir, illuminance, colour) = if up {
        // Warm and weak low down, white at height.
        let warm = Vec3::new(1.0, 0.62, 0.38).lerp(Vec3::new(1.0, 0.96, 0.88), smoothstep(0.0, 0.45, sun.y));
        (sun, 10_000.0 * height, warm)
    } else {
        (-sun, 350.0 * height, Vec3::new(0.62, 0.72, 1.0))
    };
    // Dusk: the haze turns warm while the sun is near the horizon.
    let dusk = (1.0 - (sun.y / 0.25).abs()).clamp(0.0, 1.0).powi(2) * (1.0 - rain);
    let fog = NIGHT_FOG.lerp(DAY_FOG, day).lerp(DUSK_FOG, dusk * 0.55);
    // Rain: a grey haze, nearer; the sun through cloud.
    let grey = RAIN_FOG * (0.08 + 0.92 * day);
    let fog = fog.lerp(grey, 0.8 * rain);
    let zenith = NIGHT_ZENITH.lerp(DAY_ZENITH, day).lerp(fog, (1.3 * rain).min(1.0));
    let fill = Vec3::new(0.45, 0.55, 1.0).lerp(Vec3::ONE, day).extend((0.06 + 0.94 * day) * (1.0 - 0.45 * rain));
    Light {
        dir,
        illuminance: illuminance * (1.0 - 0.8 * rain),
        colour,
        day,
        ambient: (80.0 + (900.0 - 80.0) * day) * (1.0 - 0.4 * rain),
        ambient_colour: Vec3::new(0.35, 0.45, 0.85).lerp(Vec3::new(0.75, 0.85, 1.0), day),
        fill,
        fog,
        zenith,
        night: (1.0 - smoothstep(-0.2, 0.05, sun.y)) * (1.0 - 0.8 * rain),
        dusk,
        fog_range: Vec2::new(260.0, 3200.0).lerp(Vec2::new(30.0, 900.0), rain),
        rain,
    }
}

/// Marks the light the day cycle moves.
#[derive(Component)]
pub struct Sun;

/// The water and sea materials the light is handed to.
type WaterLights<'w> = (Res<'w, WaterFogMaterials>, ResMut<'w, Assets<WaterMaterial>>, Option<Res<'w, SeaMaterials>>, ResMut<'w, Assets<SeaMaterial>>);

/// How strong the rainbow is with the rain at `rain` heading to `target`
/// (where `falls` of it is rain, not snow or nothing): only while it clears,
/// strongest as the last of it falls.
pub fn rainbow(rain: f32, target: f32, falls: f32) -> f32 {
    if target >= rain {
        return 0.0;
    }
    let up = ((rain - 0.03) / 0.12).clamp(0.0, 1.0);
    let down = 1.0 - ((rain - 0.3) / 0.3).clamp(0.0, 1.0);
    up * down * falls.clamp(0.0, 1.0)
}

/// Runs the clock and sets the scene's light from it.
#[allow(clippy::too_many_arguments)]
pub fn run_day(
    time: Res<Time>,
    keys: Res<ButtonInput<KeyCode>>,
    mut cycle: ResMut<DayCycle>,
    weather: Option<Res<super::weather::Weather>>,
    mut suns: Query<(&mut DirectionalLight, &mut Transform), With<Sun>>,
    mut ambient: ResMut<AmbientLight>,
    mut day_fog: ResMut<DayFog>,
    sky: Query<&MeshMaterial3d<SkyMaterial>, With<Sky>>,
    mut skies: ResMut<Assets<SkyMaterial>>,
    lod: Option<Res<TerrainLod>>,
    mut terrain: ResMut<Assets<TerrainMaterial>>,
    (waters, mut water, sea, mut seas): WaterLights,
) {
    let speed = if keys.pressed(KeyCode::KeyN) { FAST } else { 1.0 };
    if cycle.running || keys.pressed(KeyCode::KeyN) {
        cycle.t = (cycle.t + time.delta_secs() * speed / DAY_SECS).rem_euclid(1.0);
    }
    let light = light_at(cycle.t, weather.as_ref().map_or(0.0, |w| w.shown()));
    // A rainbow while a shower clears in daylight, opposite the sun.
    let bow = weather.as_ref().map_or(0.0, |w| rainbow(w.rain, w.target, w.falls * (1.0 - w.snow))) * light.day * (1.0 - light.night);
    if let Ok(h) = sky.single() {
        if skies.get(&h.0).is_some_and(|m| (m.uniform.extra.x - bow).abs() > 0.01) {
            if let Some(m) = skies.get_mut(&h.0) {
                m.uniform.extra.x = bow;
            }
        }
    }
    // Lightning (`Weather::flash`): the ambient and the sky flare for a
    // moment, every frame of it; then the light is handed over afresh.
    let flash = weather.as_ref().map_or(0.0, |w| w.flash);
    if flash > 0.002 || cycle.flashing {
        cycle.flashing = flash > 0.002;
        ambient.brightness = light.ambient + flash * 4000.0;
        let a = light.ambient_colour.lerp(Vec3::ONE, flash.min(1.0));
        ambient.color = Color::linear_rgb(a.x, a.y, a.z);
        if let Some(m) = sky.single().ok().and_then(|h| skies.get_mut(&h.0)) {
            m.uniform.horizon = (light.fog + Vec3::splat(0.8 * flash)).extend(light.rain);
            m.uniform.zenith = (light.zenith + Vec3::splat(0.6 * flash)).extend(light.dusk);
        }
        if !cycle.flashing {
            cycle.last = None;
        }
    }
    // The light itself moves every frame (cheap); the materials change
    // only when the light has visibly changed.
    if let Ok((mut l, mut at)) = suns.single_mut() {
        l.illuminance = light.illuminance;
        l.color = Color::linear_rgb(light.colour.x, light.colour.y, light.colour.z);
        *at = Transform::from_translation(light.dir).looking_at(Vec3::ZERO, Vec3::Y);
    }
    let close = |a: &Light, b: &Light| {
        a.dir.distance(b.dir) < 0.004 && (a.day - b.day).abs() < 0.004 && (a.night - b.night).abs() < 0.004 && (a.dusk - b.dusk).abs() < 0.004 && (a.rain - b.rain).abs() < 0.004 && a.fog.distance(b.fog) < 0.003
    };
    if cycle.last.as_ref().is_some_and(|l| close(l, &light)) {
        return;
    }
    cycle.last = Some(light);
    let c = |v: Vec3| Color::linear_rgb(v.x, v.y, v.z);
    ambient.brightness = light.ambient;
    ambient.color = c(light.ambient_colour);
    day_fog.0 = (c(light.fog), light.fog_range.x, light.fog_range.y);
    day_fog.1 = light.day;
    if let Some(m) = sky.single().ok().and_then(|h| skies.get_mut(&h.0)) {
        // By night the disc is the moon's.
        let disc = if light.night > 0.5 { -cycle.sun() } else { cycle.sun() };
        m.uniform.sun = disc.extend(light.night);
        // w: overcast.
        m.uniform.horizon = light.fog.extend(light.rain);
        // w: dusk, warming the clouds.
        m.uniform.zenith = light.zenith.extend(light.dusk);
    }
    if let Some(m) = lod.and_then(|l| terrain.get_mut(&l.material)) {
        m.extension.fill = light.fill;
    }
    // The water's brightness rides in its sun's w.
    let water_sun = light.dir.extend(0.12 + 0.88 * light.day);
    for h in &waters.0 {
        if let Some(m) = water.get_mut(h) {
            m.uniform.sun = water_sun;
        }
    }
    if let Some(sea) = sea {
        for h in [&sea.sea, &sea.lakes] {
            if let Some(m) = seas.get_mut(h) {
                m.uniform.sun = water_sun;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sun_rises_crosses_and_sets() {
        assert!(sun_at(0.0).y.abs() < 1e-5, "rises at 0");
        assert!(sun_at(0.25).y > 0.85, "high at noon");
        assert!(sun_at(0.5).y.abs() < 1e-5, "sets at ½");
        assert!(sun_at(0.75).y < -0.85, "under at midnight");
        // The start is morning, near the old fixed sun.
        let old = Vec3::new(-0.55, 0.62, 0.55).normalize();
        assert!(sun_at(START).dot(old) > 0.93, "{}", sun_at(START));
    }

    #[test]
    fn night_is_dark_and_day_is_as_before() {
        let noon = light_at(0.25, 0.0);
        let night = light_at(0.75, 0.0);
        assert!(noon.illuminance > 9_000.0 && noon.day > 0.99 && noon.night < 0.01);
        assert!(night.illuminance < 500.0 && night.day < 0.01 && night.night > 0.99);
        assert!(night.dir.y > 0.0, "the moon lights from above");
        assert!(night.fog.length() < 0.15 && night.fill.w < 0.15);
        // The start keeps the fixed light's ambient and fog.
        let start = light_at(START, 0.0);
        assert!((start.ambient - 900.0).abs() < 5.0, "{}", start.ambient);
        assert!(start.fog.distance(DAY_FOG) < 0.02, "{}", start.fog);
    }

    #[test]
    fn rainbows_come_as_rain_clears() {
        assert_eq!(rainbow(0.2, 1.0, 1.0), 0.0, "not while it sets in");
        assert_eq!(rainbow(0.0, 0.0, 1.0), 0.0, "not when dry");
        assert_eq!(rainbow(0.9, 0.0, 1.0), 0.0, "not in a downpour");
        assert!(rainbow(0.2, 0.0, 1.0) > 0.9);
        assert_eq!(rainbow(0.2, 0.0, 0.0), 0.0, "not after snow");
    }

    #[test]
    fn rain_dims_and_closes_in() {
        let (clear, wet) = (light_at(0.25, 0.0), light_at(0.25, 1.0));
        assert!(wet.illuminance < clear.illuminance * 0.3 && wet.fog_range.y < 1000.0);
        assert_eq!(clear.fog_range, Vec2::new(260.0, 3200.0), "clear keeps the old fog");
    }

    #[test]
    fn the_light_never_jumps() {
        // Across sunset and sunrise, where the sun hands over to the moon.
        let mut last = light_at(0.0, 0.0);
        for i in 1..=4000 {
            let l = light_at(i as f32 / 4000.0, 0.0);
            // The steepest smooth ramp moves ~110 a step; a hand-over
            // between sun and moon would move thousands.
            assert!((l.illuminance - last.illuminance).abs() < 150.0, "{i}: {} → {}", last.illuminance, l.illuminance);
            if l.dir.dot(last.dir) < 0.0 {
                assert!(l.illuminance < 50.0 && last.illuminance < 50.0, "{i}: handed over at {}", l.illuminance);
            }
            assert!(l.fog.distance(last.fog) < 0.01, "{i}");
            last = l;
        }
    }
}
