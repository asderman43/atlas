//! The curves to begin from: what each is called and makes, and its points for each kind of noise.
//! Judged by pictures of a layer alone, size 200 and height 50; a curve only, no other value.

use atlas_world::generator::{params::Noise, Curve};
use bevy_math::Vec2;

use crate::curve::range;

type Points = &'static [(f32, f32)];

/// A preset's name, what it makes, and its points as for hills: noise from -1 to 1, of which most
/// lies between -0.4 and 0.4. Ridges take them squeezed into 0 to 1.
pub const PRESETS: [(&str, &str, Points); 5] = [
    ("straight", "The noise as it is", &[(-1.0, -1.0), (1.0, 1.0)]),
    ("plateau", "Low ground, one steep wall, a flat top", &[(-1.0, 0.0), (0.0, 0.0), (0.14, 1.0), (1.0, 1.0)]),
    ("terraces", "Flat steps with short walls between", &[(-1.0, 0.0), (-0.24, 0.0), (-0.16, 0.33), (-0.06, 0.33), (0.02, 0.67), (0.12, 0.67), (0.2, 1.0), (1.0, 1.0)]),
    ("cliff + foot", "A slope that gets steeper, then a wall", &[(-1.0, 0.0), (-0.3, 0.02), (-0.08, 0.14), (0.02, 0.32), (0.11, 0.94), (0.2, 1.0), (1.0, 1.0)]),
    ("valley", "A flat floor between two walls, winding", &[(-1.0, 1.0), (-0.2, 0.95), (-0.11, 0.04), (0.11, 0.04), (0.2, 0.95), (1.0, 1.0)]),
];

/// Where the squeezed points don't make what the name says, the kind's own, noise 0 to 1.
/// Plateaus are flat but for a narrow band, so a curve takes all of it; waves are low most of
/// the way and rise slowly to their crests.
const OWN: [(Noise, &str, Points); 6] = [
    (Noise::Plateaus, "terraces", &[(0.0, 0.0), (0.02, 0.0), (0.2, 0.33), (0.4, 0.33), (0.6, 0.67), (0.8, 0.67), (0.98, 1.0), (1.0, 1.0)]),
    (Noise::Plateaus, "cliff + foot", &[(0.0, 0.0), (0.15, 0.02), (0.45, 0.14), (0.65, 0.32), (0.85, 0.94), (0.98, 1.0), (1.0, 1.0)]),
    (Noise::Plateaus, "valley", &[(0.0, 1.0), (0.02, 0.95), (0.16, 0.04), (0.84, 0.04), (0.98, 0.95), (1.0, 1.0)]),
    (Noise::Waves, "terraces", &[(0.0, 0.0), (0.08, 0.0), (0.2, 0.33), (0.36, 0.33), (0.48, 0.67), (0.66, 0.67), (0.78, 1.0), (1.0, 1.0)]),
    (Noise::Waves, "cliff + foot", &[(0.0, 0.0), (0.12, 0.02), (0.35, 0.14), (0.52, 0.32), (0.66, 0.94), (0.76, 1.0), (1.0, 1.0)]),
    (Noise::Waves, "valley", &[(0.0, 1.0), (0.04, 0.95), (0.14, 0.04), (0.7, 0.04), (0.86, 0.95), (1.0, 1.0)]),
];

/// The preset called `name` for a kind of noise, over the kind's range.
pub fn curve(name: &str, kind: Noise) -> Curve {
    if let Some((.., points)) = OWN.iter().find(|(k, n, _)| *k == kind && *n == name) {
        return new(points.iter().map(|&p| p.into()).collect());
    }
    let (_, _, points) = PRESETS.iter().find(|p| p.0 == name).expect("a preset");
    let (lo, hi) = range(kind);
    let along = |x: f32| ((lo + (x + 1.0) / 2.0 * (hi - lo)) * 100.0).round() / 100.0;
    // (Straight goes from the lowest value to itself, not from -1.)
    let straight = points.len() == 2;
    new(points.iter().map(|&(x, y)| Vec2::new(along(x), if straight { along(x) } else { y })).collect())
}

fn new(points: Vec<Vec2>) -> Curve {
    Curve::new(&points).expect("the presets will do")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_preset_is_a_curve_over_each_kinds_range() {
        for kind in [Noise::Hills, Noise::Ridges, Noise::Plateaus, Noise::Waves] {
            for (name, ..) in PRESETS {
                let c = curve(name, kind);
                let p = c.points();
                assert_eq!((p[0].x, p[p.len() - 1].x), range(kind), "{name} {kind:?}");
            }
        }
        assert_eq!(curve("straight", Noise::Ridges).value(0.37), 0.37);
        assert!(OWN.iter().all(|(_, n, _)| PRESETS.iter().any(|p| p.0 == *n)));
    }
}
