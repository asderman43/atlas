//! The light of vertices: sky light for those that aren't in full light, and the sun for all.
//!
//! A vertex takes the light of its edge's cell, from the edge's first sample on: of the open
//! ones of its eight corners, the nearer the more ([`Sky::at`]). Where all of these have full
//! light, or none, there is nothing to weigh, and whole rows of cells are asked that at once.
//! Ambient occlusion then takes from that of the vertices with rock next to them.

use bevy_math::Vec3;

use crate::{occlusion, packed, sky::Sky, sun::{self, Sun}, Masks};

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

/// Takes ambient occlusion from each vertex's sky light ([`occlusion`]). Before any vertex is
/// there twice.
pub(super) fn occlude(out: &mut Out, masks: &Masks, sky: &Sky) {
    if sky.occlusion() <= 0.0 {
        return;
    }
    for (n, p) in out.normals.iter_mut().zip(&out.positions) {
        occlusion::occlude(masks, sky.occlusion(), Vec3::from(*p), n);
    }
}

/// Puts `s` into each vertex's byte of it ([`packed::sun_torch`]). Before any vertex is there
/// twice: each is still the one of its edge.
pub(super) fn shine(out: &mut Out, masks: &Masks, sun: &Sun, s: &Scratch) {
    let mut kinds = [[0u64; 2]; N * N];
    for z in FIRST..=LAST {
        for (i, kind) in kinds.iter_mut().enumerate().take(N * z + LAST + 1).skip(N * z + FIRST) {
            *kind = sun.cells(masks, i);
        }
    }
    let [_, second] = &mut out.weights;
    for ((w, p), &e) in second.iter_mut().zip(&out.positions).zip(&s.vertices.edges[..s.vertices.total]) {
        let e = e as usize;
        w[3] = packed::sun_torch(sun::steps(sun.in_cell(masks, kinds[e / N], e % N, Vec3::from(*p))), 0);
    }
}
