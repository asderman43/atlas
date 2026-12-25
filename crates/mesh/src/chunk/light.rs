//! The light of vertices that aren't in full light.
//!
//! A vertex takes the light of its edge's cell, from the edge's first sample on: of the open
//! ones of its eight corners, the nearer the more ([`Sky::at`]). Where all of these have full
//! light, or none, there is nothing to weigh, and whole rows of cells are asked that at once.

use bevy_math::Vec3;

use crate::{packed, sky::Sky, Masks};

use super::{vertices::Out, Scratch, FIRST, LAST, N};

/// Puts their light into the normals' w, whose sign stays.
pub(super) fn dim(out: &mut Out, masks: &Masks, sky: &Sky, s: &mut Scratch, eight: bool) {
    let Some([dim, lit]) = sky.rows(masks) else { return };
    let _ = eight;
    let put = |n: &mut [i8; 4], l: i8| n[3] = if n[3] < 0 { -l } else { l };
    // Per row, cells with an open corner that doesn't have full light, and with one that has some.
    let cells = |rows: &[u64], i: usize| {
        let four = rows[i] | rows[i + 1] | rows[i + N] | rows[i + N + 1];
        four | four >> 1
    };
    let mut kinds = [[0u64; 2]; N * N];
    for z in FIRST..=LAST {
        for (i, kind) in kinds.iter_mut().enumerate().take(N * z + LAST + 1).skip(N * z + FIRST) {
            *kind = [cells(&dim, i), cells(&lit, i)];
        }
    }
    s.dim.clear();
    for (v, &e) in s.vertices.edges[..s.vertices.total].iter().enumerate() {
        let [dim, lit] = kinds[e as usize / N];
        if dim >> (e % N as u32) & 1 == 0 {
            continue;
        }
        if lit >> (e % N as u32) & 1 == 0 {
            put(&mut out.normals[v], packed::light(0.0));
        } else {
            s.dim.push(v as u32);
        }
    }
    for &v in &s.dim {
        put(&mut out.normals[v as usize], packed::light(sky.at(masks, Vec3::from(out.positions[v as usize]))));
    }
}
