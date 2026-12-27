//! What edits do to a node's light (`docs/plans/graphics/lighting.md`, "Edits have one
//! reach"). Those within [`EDIT_REACH`] toward the sun of a point count, in two ways:
//!
//! - **Dug columns** cast from their new tops in the land test ([`dug_top`]). Untouched
//!   samples are the generator's, taken as rock below its height. Building raises no column.
//! - **Edited rock** shades as a chunk's own rock does ([`shaded`]): the chunk's sweep sees
//!   what is inside its buffer, this what is outside it, on the same lattice.
//!
//! Both are of world position, edited samples and level alone, so nodes of one level agree.

#[cfg(test)]
mod tests;

use bevy_math::prelude::*;

use super::EDIT_REACH;
use crate::{edits::bits::EditBits, edits::BRICK, lod::{NodeKey, WORLD_TOP}, terrain::CHUNK};

/// The world box (`lo..hi`) whose edits can change the light of node `key`'s buffer: itself
/// and [`EDIT_REACH`] toward the sun, with a few steps round for the land's far diagonals. Up
/// without end (a dug column counts wherever its top was), down a brick.
pub fn light_box(key: NodeKey) -> (IVec3, IVec3) {
    let (reach, pad) = (EDIT_REACH as i32, 4 * key.step());
    let lo = key.sample_origin();
    let hi = lo + CHUNK as i32 * key.step();
    let from = IVec3::new(lo.x - reach - pad, lo.y - BRICK, lo.z - pad);
    (from, IVec3::new(hi.x + pad, 2 * WORLD_TOP, hi.z + reach + pad))
}

/// The new top of the dug column at world `(x, z)`, whose ground the generator puts at
/// `height`: `None` if the sample just under it is still rock.
pub fn dug_top(edits: &EditBits, column: IVec2, height: f32) -> Option<f32> {
    dug_top_from(edits, column, height, i32::MAX)
}

/// [`dug_top`] where all the column's samples over `from` are known to be open.
pub(super) fn dug_top_from(edits: &EditBits, column: IVec2, height: f32, from: i32) -> Option<f32> {
    let highest = highest_rock(height);
    let mut y = highest.min(from);
    while edits.solid(IVec3::new(column.x, y, column.y)) == Some(false) {
        y -= 1;
    }
    (y < highest).then_some(y as f32 + 0.5)
}

/// The highest sample of an untouched column that counts as rock.
pub(super) fn highest_rock(height: f32) -> i32 {
    height.ceil() as i32 - 1
}

/// A row of the region toward the sun: up to 192 samples along x.
type Row = [u64; 3];

fn up(row: Row, k: usize) -> Row {
    let (words, bits) = (k / 64, k % 64);
    std::array::from_fn(|i| {
        let low = if i >= words { row[i - words] << bits } else { 0 };
        let carried = if bits > 0 && i > words { row[i - words - 1] >> (64 - bits) } else { 0 };
        low | carried
    })
}

/// Per row `y + n z` of a buffer of `n` (64 at most) samples a side, sample `i` at world
/// `origin + i·step`: the samples whose ray toward the sun meets edited rock within
/// [`EDIT_REACH`], inside the buffer or out. `None` if none does. For [`Sun::shaded`].
///
/// [`Sun::shaded`]: atlas_mesh::sun::Sun::shaded
pub fn shaded(edits: &EditBits, origin: IVec3, step: i32, n: usize) -> Option<Vec<u64>> {
    let reach = (EDIT_REACH as i32 / step) as usize;
    if reach == 0 {
        return None;
    }
    // The buffer and `reach` samples toward the sun of it: from `x = -reach`, `y, z` from 0.
    let wide = n + reach;
    debug_assert!(wide <= 192, "{n} samples and {reach} steps");
    let base = origin - IVec3::X * reach as i32 * step;
    let mut rows: Vec<Row> = Vec::new();
    // The highest `y` and `z` with rock: a ray goes up in both, so rows past them stay empty.
    let mut highest = [0, 0];
    for (b, brick) in edits.bricks() {
        let first = b * BRICK - base;
        if first.cmpge(IVec3::splat(wide as i32 * step)).any() || first.cmple(IVec3::splat(-BRICK)).any() {
            continue;
        }
        for (row, &solid) in brick.solid.iter().enumerate() {
            let (y, z) = (first.y + row as i32 % BRICK, first.z + row as i32 / BRICK);
            let at = |v: i32| (v >= 0 && v % step == 0 && ((v / step) as usize) < wide).then(|| (v / step) as usize);
            let (Some(y), Some(z)) = (at(y), at(z)) else { continue };
            let mut left = solid;
            while left != 0 {
                if let Some(x) = at(first.x + left.trailing_zeros() as i32) {
                    if rows.is_empty() {
                        rows.resize(wide * wide, [0; 3]);
                    }
                    rows[y + wide * z][x / 64] |= 1 << (x % 64);
                    highest = [highest[0].max(y), highest[1].max(z)];
                }
                left &= left - 1;
            }
        }
    }
    if rows.is_empty() {
        return None;
    }
    // Ors in what lies `k` steps toward the sun; rows are taken from the lowest, so a row
    // reads one not yet changed.
    let mut add = |k: usize, keep: bool| {
        for z in 0..=highest[1] {
            for y in 0..=highest[0] {
                let from = if y + k < wide && z + k < wide { up(rows[y + k + wide * (z + k)], k) } else { [0; 3] };
                let out = &mut rows[y + wide * z];
                *out = if keep { std::array::from_fn(|i| out[i] | from[i]) } else { from };
            }
        }
    };
    // One step, then twice as far each time: after `seen`, steps 1 to `seen` are in.
    add(1, false);
    let mut seen = 1;
    while seen * 2 <= reach {
        add(seen, true);
        seen *= 2;
    }
    if reach > seen {
        add(reach - seen, true);
    }
    let (words, bits) = (reach / 64, reach % 64);
    let out: Vec<u64> = (0..n * n)
        .map(|i| {
            let row = rows[i % n + wide * (i / n)];
            let over = if bits > 0 && words + 1 < 3 { row[words + 1] << (64 - bits) } else { 0 };
            (row[words] >> bits | over) & (u64::MAX >> (64 - n))
        })
        .collect();
    out.iter().any(|&r| r != 0).then_some(out)
}
