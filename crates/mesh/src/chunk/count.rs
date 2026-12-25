//! How many edges and cells the surface cuts, from the solid bits, 64 of them at a time.

use crate::Masks;

use super::{FIRST, LAST, N};

/// The first samples of a chunk's own edges along x (as its cells', along every axis).
pub(super) const CELLS: u64 = (u64::MAX >> (64 - (LAST - FIRST))) << FIRST;
/// The samples its own cells touch.
pub(super) const CORNERS: u64 = CELLS << 1 | CELLS;

pub(super) struct Counts {
    /// Cut edges along x, y and z.
    pub edges: [usize; 3],
    /// Cut cells.
    pub cells: usize,
    /// Per plane z, the rows y with a cut edge that starts there.
    pub rows: [u64; N],
}

/// `eight` asks for AVX2 and popcnt.
pub(super) fn count(masks: &Masks, eight: bool) -> Counts {
    #[cfg(target_arch = "x86_64")]
    if eight {
        // SAFETY: the processor has both.
        return unsafe { count_avx2(masks.rows()) };
    }
    let _ = eight;
    plain(masks.rows())
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,popcnt")]
fn count_avx2(rows: &[u64]) -> Counts {
    plain(rows)
}

#[inline(always)]
fn plain(rows: &[u64]) -> Counts {
    let mut out = Counts { edges: [0; 3], cells: 0, rows: [0; N] };
    let mut sums = [0u64; 4];
    for z in FIRST..=LAST {
        let here: &[u64; N] = rows[N * z..][..N].try_into().unwrap();
        let above: &[u64; N] = rows[N * (z + 1)..][..N].try_into().unwrap();
        let (last_z, mut any) = (if z < LAST { u64::MAX } else { 0 }, 0u64);
        for y in FIRST..=LAST {
            let last_y = if y < LAST { u64::MAX } else { 0 };
            let (r, s, t, u) = (here[y], here[y + 1], above[y], above[y + 1]);
            let (x, y_, z_) = ((r ^ r >> 1) & CELLS, (r ^ s) & CORNERS & last_y, (r ^ t) & CORNERS & last_z);
            let (all, some) = (r & s & t & u, r | s | t | u);
            let cells = !(all & all >> 1) & (some | some >> 1) & CELLS & last_y & last_z;
            sums[0] += x.count_ones() as u64;
            sums[1] += y_.count_ones() as u64;
            sums[2] += z_.count_ones() as u64;
            sums[3] += cells.count_ones() as u64;
            any |= u64::from(x | y_ | z_ != 0) << y;
        }
        out.rows[z] = any;
    }
    out.edges = [sums[0] as usize, sums[1] as usize, sums[2] as usize];
    out.cells = sums[3] as usize;
    out
}
