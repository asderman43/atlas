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
    let total = s.vertices.total();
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
    // Eight at a time: bits 1 and 2 are OWN and ROUND.
    const { assert!(OWN << 1 == ROUND) };
    for (k, uses) in s.vertices.uses[..total].chunks(8).enumerate() {
        let mut word = [0; 8];
        word[..uses.len()].copy_from_slice(uses);
        let word = u64::from_le_bytes(word);
        let mut flat = word << 1 & !word & u64::from_le_bytes([ROUND; 8]);
        while flat != 0 {
            let n = &mut out.normals[8 * k + flat.trailing_zeros() as usize / 8];
            flat &= flat - 1;
            *n = [0, 0, 0, -n[3].abs()];
        }
    }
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
    s.second.clear();
    s.second.resize(s.vertices.total(), 0);
    let uses = &s.vertices.uses;
    for &t in &s.mixed {
        for i in &mut indexes[t as usize..][..3] {
            let v = i.at();
            if uses[v] & (SHARP | FACE | ROUND) != SHARP | FACE | ROUND {
                continue;
            }
            if s.second[v] == 0 {
                s.second[v] = out.positions.len() as u32;
                out.positions.push(out.positions[v]);
                let [x, y, z, _] = s.vertices.packed[v];
                out.normals.push([x, y, z, out.normals[v][3].abs()]);
                out.weights.iter_mut().for_each(|w| w.push(w[v]));
            }
            *i = I::of(s.second[v] as usize);
        }
    }
}
