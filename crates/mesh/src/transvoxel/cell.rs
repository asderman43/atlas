//! Lengyel's transition cell in our terms: where its 13 samples sit, which
//! case a face is, and its triangles as the edges their corners lie on.
//!
//! A transition cell spans one coarse cell's face, 2×2 fine steps, and a
//! thin depth into the coarse node. Its full-resolution side, on the face
//! itself, holds 9 fine samples; its half-resolution side, at the depth,
//! holds 4 that copy the corner ones:
//!
//! ```text
//!   v                         v
//!   6 ─ 7 ─ 8                 B ─────── C      9 = 0, A = 2,
//!   │   │   │                 │         │      B = 6, C = 8
//!   3 ─ 4 ─ 5                 │         │
//!   │   │   │                 │         │
//!   0 ─ 1 ─ 2  u              9 ─────── A  u
//!   full resolution (depth 0)  half resolution (depth w)
//! ```
//!
//! `(u, v, depth)` is right-handed: depth runs from the face into the coarse
//! node.

use super::tables::{TRANSITION_CELL_CLASS, TRANSITION_CELL_DATA, TRANSITION_VERTEX_DATA};

/// The samples of a cell, numbered as Lengyel numbers them (0-8, then 9-C
/// as 9-12).
pub const SAMPLES: usize = 13;

/// Where sample `i` sits: `(u, v)` in fine steps (0..=2), and whether it is
/// on the half-resolution side.
pub const fn position(i: usize) -> (u8, u8, bool) {
    if i < 9 {
        ((i % 3) as u8, (i / 3) as u8, false)
    } else {
        let full = HALF_COPIES[i - 9];
        ((full % 3) as u8, (full / 3) as u8, true)
    }
}

/// The full-resolution sample each half-resolution one (9-C) copies.
pub const HALF_COPIES: [usize; 4] = [0, 2, 6, 8];

/// The full-resolution sample a sample's value comes from: itself, or the
/// corner a half-resolution one copies.
pub const fn value_of(i: usize) -> usize {
    if i < 9 { i } else { HALF_COPIES[i - 9] }
}

/// The bit sample `i` (0-8) sets in Lengyel's case code: round the border
/// from 0 (0 1 2 5 8 7 6 3), then the middle.
const CASE_BIT: [u8; 9] = [0, 1, 2, 7, 8, 3, 6, 5, 4];

/// The case of a face, from which of its 9 fine samples are empty.
///
/// Lengyel sets a bit for an inside sample; we set it for an empty one, as
/// [`case_index`](crate::flying_edges::case_index) does. His tables keep
/// set samples apart where a face is ambiguous, so given our bits they keep
/// empty samples apart: our rule. The triangles come out wound the other
/// way round, which [`triangles`] undoes.
pub fn case_code(empty: [bool; 9]) -> usize {
    (0..9).fold(0, |case, i| case | (empty[i] as usize) << CASE_BIT[i])
}

/// The emptiness of the 9 samples a case code stands for.
pub fn empty_samples(case: usize) -> [bool; 9] {
    std::array::from_fn(|i| case >> CASE_BIT[i] & 1 != 0)
}

/// A vertex: on the edge between two of the cell's samples (the lower
/// numbered first).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Edge(pub u8, pub u8);

/// A case's vertices: the edges they lie on, in the table's order.
pub fn vertices(case: usize) -> impl Iterator<Item = Edge> {
    TRANSITION_VERTEX_DATA[case].iter().map(|&code| {
        let (a, b) = ((code >> 4 & 0xF) as u8, (code & 0xF) as u8);
        Edge(a.min(b), a.max(b))
    })
}

/// A case's triangles, as indexes into [`vertices`], wound toward the empty
/// side in `(u, v, depth)`, as the mesher winds its own.
pub fn triangles(case: usize) -> impl Iterator<Item = [usize; 3]> {
    let class = TRANSITION_CELL_CLASS[case];
    let (_, indexes) = TRANSITION_CELL_DATA[(class & 0x7F) as usize];
    // The table winds a class one way and flags its inverses; our bits are
    // its inverse throughout (see [`case_code`]), so the flagged ones are
    // the ones already wound our way.
    let flip = class & 0x80 == 0;
    indexes.as_chunks::<3>().0.iter().map(move |t| {
        let [a, b, c] = t.map(usize::from);
        if flip { [a, c, b] } else { [a, b, c] }
    })
}
