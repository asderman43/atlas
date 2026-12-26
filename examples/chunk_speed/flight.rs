//! A flight over hills that is the same each time, as a recording for `ATLAS_REPLAY`.

use atlas_world::generator::WorldGen;
use bevy::math::{Vec2, Vec3};

const SECONDS: f32 = 24.0;

/// Writes the path: from hills towards mountains, `over` the ground at `speed` units a second
/// (the camera's is 20 at the start, 100 with Shift), in a wide bend, with a quick look aside.
pub fn write(gen: &WorldGen, path: &str, speed: f32, over: f32) {
    let mut csv = String::from("t_s,playing,cam_x,cam_y,cam_z,cam_yaw,cam_pitch,keys,held\n");
    let mut p = Vec2::new(1437.0, 1203.0);
    let ground = |p: Vec2| (0..25).map(|i| gen.shape(p.x + (i % 5 - 2) as f32 * 12.0, p.y + (i / 5 - 2) as f32 * 12.0).height).fold(f32::MIN, f32::max);
    let mut height = ground(p) + over;
    let steps = (SECONDS * 20.0) as i32;
    for i in 0..=steps {
        let t = i as f32 / 20.0;
        let heading = 0.4 + 1.2 * (t / SECONDS * std::f32::consts::PI).sin();
        let way = Vec2::new(heading.cos(), heading.sin());
        // Over what lies ahead too, up and down no faster than it flies.
        let clear = (0..4).map(|a| ground(p + way * a as f32 * 15.0)).fold(f32::MIN, f32::max) + over;
        height += (clear - height).clamp(-0.6 * speed / 20.0, 0.9 * speed / 20.0);
        let look = heading + if (9.0..11.0).contains(&t) { 1.3 * ((t - 9.0) * std::f32::consts::PI).sin() } else { 0.0 };
        let ahead = Vec3::new(look.cos(), -0.12, look.sin());
        csv += &format!("{t},1,{},{height},{},{},{},,\n", p.x, p.y, (-ahead.x).atan2(-ahead.z), ahead.normalize().y.asin());
        p += way * speed / 20.0;
    }
    std::fs::write(path, csv).expect("writing the flight");
}
