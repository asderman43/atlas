//! Where the sun is: fixed, one for the whole world (`docs/plans/graphics/lighting.md`).

use bevy_math::Vec3;

/// The direction towards the sun, not normalised: the diagonal, 35 degrees up, so that a ray
/// toward it goes from sample to sample exactly (`-x`, `+y`, `+z` by one each).
pub const SUN: Vec3 = Vec3::new(-1.0, 1.0, 1.0);

/// [`SUN`] of length 1.
pub const SUN_DIR: Vec3 = Vec3::new(-0.577_350_26, 0.577_350_26, 0.577_350_26);
