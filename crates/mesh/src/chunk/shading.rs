//! Which vertices are flat, decided as [`Packed::of_surface`](crate::Packed::of_surface) does.
//!
//! A triangle whose three corners are all of a flat-shaded material has its face's normal. In
//! any other the corners keep their own, unless all such triangles a vertex is in have that
//! same normal anyway: then it counts as flat.
//!
//! A vertex of rock at the border of something else is needed both ways: it is there twice
//! ([`twice`]), unless it is flat.

#[cfg(target_arch = "x86_64")]
mod eight;

use bevy_math::Vec3;

use crate::packed::SAME;

use super::{vertices::Out, Index, Scratch, Vertices, FACE, OWN, ROUND, SHARP};

/// Finds the vertices that aren't flat, and makes flat those that are.
pub(super) fn shade<I: Index>(out: &mut Out, indexes: &[I], s: &mut Scratch, eight: bool) {
    let total = s.vertices.total;
    #[cfg(target_arch = "x86_64")]
    let done = eight && {
        // SAFETY: the processor can.
        unsafe { eight::round(out, indexes, &s.own, &mut s.vertices) };
        true
    };
    #[cfg(not(target_arch = "x86_64"))]
    let done = eight && false;
    if !done {
        round(out, indexes, &s.own, &mut s.vertices);
    }
    // OWN, not ROUND.
    const { assert!(OWN << 1 == ROUND) };
    each(&s.vertices.uses[..total], |word| word << 1 & !word & u64::from_le_bytes([ROUND; 8]), |i| {
        let n = &mut out.normals[i];
        *n = [0, 0, 0, -n[3].abs()];
    });
}

/// Marks the vertices of the `own` triangles whose normal isn't the triangle's.
fn round<I: Index>(out: &Out, indexes: &[I], own: &[u32], v: &mut Vertices) {
    for &t in own {
        let t = [0, 1, 2].map(|k| indexes[t as usize + k].at());
        let [a, b, c] = t.map(|v| Vec3::from(out.positions[v]));
        let face = (b - a).cross(c - a).normalize_or_zero();
        for i in t {
            if Vec3::from_slice(&v.normals[i]).dot(face) <= SAME {
                v.uses[i] |= ROUND;
            }
        }
    }
}

/// Gives the triangles that need a vertex of rock with its own normal a second one, where
/// others have it with their face's.
pub(super) fn twice<I: Index>(out: &mut Out, indexes: &mut [I], s: &mut Scratch) {
    if s.mixed.is_empty() {
        return;
    }
    // The vertex itself for all that are there once, so that no corner has to ask.
    let v = &s.vertices;
    s.second.clear();
    s.second.extend(0..v.total as u32);
    const BOTH: u8 = SHARP | FACE | OWN | ROUND;
    each(&v.uses[..v.total], |word| {
        // A byte of it is BOTH, all its bits set, just if one more makes it 16.
        (word + 0x0101_0101_0101_0101) >> 4 & 0x0101_0101_0101_0101
    }, |i| {
        s.second[i] = out.positions.len() as u32;
        out.positions.push(out.positions[i]);
        let [x, y, z, _] = v.packed[i];
        out.normals.push([x, y, z, out.normals[i][3].abs()]);
        out.weights.iter_mut().for_each(|w| w.push(w[i]));
    });
    const { assert!(BOTH == 15) };
    for &t in &s.mixed {
        for i in &mut indexes[t as usize..][..3] {
            *i = I::of(s.second[i.at()] as usize);
        }
    }
}

/// Calls `then` for each byte of which `pick`, given eight at a time, sets a bit.
fn each(bytes: &[u8], pick: impl Fn(u64) -> u64, mut then: impl FnMut(usize)) {
    for (k, some) in bytes.chunks(8).enumerate() {
        let mut word = [0; 8];
        word[..some.len()].copy_from_slice(some);
        let mut picked = pick(u64::from_le_bytes(word));
        while picked != 0 {
            then(8 * k + picked.trailing_zeros() as usize / 8);
            picked &= picked - 1;
        }
    }
}
