//! Ambient occlusion (`docs/plans/graphics/lighting.md`): how much of what is next to a vertex, on
//! the side its normal points to, is rock. It takes that much of the vertex's sky light, `a`.
//!
//! The samples next to a vertex are those less than 2 from it along each axis (the next and the
//! one after along the axis of its edge), each counted by how near it is, and by how far it lies
//! above the plane through the vertex across its normal, up to 1. So flat ground, tilted or not,
//! has none, and a crease some. It is a function of the vertex's position, its normal and those
//! samples, all of which lie within the aprons: two chunks of one level agree on their face.
//!
//! A row's samples come from [`Masks`] at once and are weighed four at a time.

use bevy_math::{Vec3, Vec4};

use crate::Masks;

#[cfg(test)]
mod tests;

/// The most it takes of the sky light: a crease is never black.
const MOST: f32 = 0.65;

/// The samples along one axis: the first, how many, their distance from the vertex and weight.
/// Four of each, the last with no weight where there are three.
struct Near {
    lo: usize,
    /// How many rows to read: a fourth may lie outside the buffer.
    count: usize,
    from: Vec4,
    weight: Vec4,
}

fn near(p: f32) -> Near {
    let floor = p as usize;
    let f = p - floor as f32;
    let count = if f > 0.0 { 4 } else { 3 };
    debug_assert!(floor >= 1 && floor + count <= 65, "vertex at {p}: its samples leave the buffer");
    Near { lo: floor - 1, count, from: Vec4::new(-1.0, 0.0, 1.0, 2.0) - f, weight: Vec4::new(1.0 - f, 2.0 - f, 1.0 + f, f) }
}

/// One where a row's four bits are set.
const ROCK: [Vec4; 16] = {
    let mut all = [Vec4::ZERO; 16];
    let mut bits = 0;
    while bits < 16 {
        all[bits] = Vec4::new((bits & 1) as f32, (bits >> 1 & 1) as f32, (bits >> 2 & 1) as f32, (bits >> 3 & 1) as f32);
        bits += 1;
    }
    all
};

/// The share of rock next to the vertex at `p` with smooth normal `n` (as a [`Packed`] has it),
/// 0 to 1. `p` is in a chunk's buffer of 64³, between its aprons.
///
/// [`Packed`]: crate::Packed
pub(crate) fn share(masks: &Masks, p: Vec3, n: [i8; 3]) -> f32 {
    let [nx, ny, nz] = n.map(|n| n as f32 / 127.0);
    let [x, y, z] = [near(p.x), near(p.y), near(p.z)];
    let along = nx * x.from;
    let (rows, side) = (masks.rows(), masks.size());
    // The rock above the plane, and what it would be if all of these samples were rock. No
    // branch on what a row holds or how high it lies: they would be guessed wrong.
    let (mut rock, mut all) = (Vec4::ZERO, Vec4::ZERO);
    for k in 0..z.count {
        for j in 0..y.count {
            let height = ny * y.from[j] + nz * z.from[k];
            let counts = (height + along).clamp(Vec4::ZERO, Vec4::ONE) * x.weight * (y.weight[j] * z.weight[k]);
            all += counts;
            rock += counts * ROCK[(rows[y.lo + j + side * (z.lo + k)] >> x.lo & 15) as usize];
        }
    }
    let rock = rock.element_sum();
    if rock > 0.0 { rock / all.element_sum() } else { 0.0 }
}

/// Takes the share of rock next to the vertex at `p`, `strength` times over, from the sky light in
/// its normal's w, whose sign stays. No light (1) stays none.
pub(crate) fn occlude(masks: &Masks, strength: f32, p: Vec3, normal: &mut [i8; 4]) {
    let light = normal[3].unsigned_abs();
    if strength <= 0.0 || light <= 1 {
        return;
    }
    let [x, y, z, _] = *normal;
    let share = share(masks, p, [x, y, z]);
    if share == 0.0 {
        return;
    }
    let keep = 1.0 - (share * strength).min(MOST);
    let light = 1 + ((light - 1) as f32 * keep).round() as i8;
    normal[3] = if normal[3] < 0 { -light } else { light };
}
