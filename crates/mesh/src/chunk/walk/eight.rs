//! All triangles of a cell at once, on processors with AVX2: the numbers of its twelve edges are
//! read two at a time and shuffled into the order its case has its corners in.

use std::arch::x86_64::*;

use crate::{flying_edges::EDGES, tables::TRIANGLE_TABLE};

use super::{super::{Index, N}, block, place, LENGTH, ROOM};

/// Per case, for each of 16 corners, where the bytes of its number are: among those of the
/// edges along y and z, or, the second, among those along x; 128 where it isn't.
static SHUFFLES: [[[u8; 32]; 2]; 256] = {
    let mut out = [[[128; 32]; 2]; 256];
    let mut case = 0;
    while case < 256 {
        let mut k = 0;
        while k < LENGTH[case] as usize {
            let (axis, at) = EDGES[TRIANGLE_TABLE[case][k] as usize];
            let (part, word) = match axis {
                0 => (1, 2 * at[2] + at[1]),
                1 => (0, 2 * at[2] + at[0]),
                _ => (0, 4 + 2 * at[1] + at[0]),
            };
            out[case][part][2 * k] = 2 * word as u8;
            out[case][part][2 * k + 1] = 2 * word as u8 + 1;
            k += 1;
        }
        case += 1;
    }
    out
};

/// Writes 16 indexes, of which the case's are the first. `odd`, whether the cell's lower plane
/// is; `first`, a number no larger than the cell's, which are the kept ones' lower halves.
///
/// # Safety
/// The processor has AVX2, `to` has room for 16, and (x, y) is a cell's.
#[inline]
#[target_feature(enable = "avx2")]
pub(super) unsafe fn cell<I: Index>(ids: &[u16; ROOM], odd: usize, x: usize, y: usize, case: usize, first: usize, to: *mut I) {
    debug_assert!(x + 1 < N && y + 1 < N && case < 256);
    // SAFETY: a cell's edges have places in the blocks.
    unsafe {
        let two = |axis: usize, up: usize, y: usize| _mm256_set1_epi32(ids.as_ptr().add(N * N * block(odd, axis, up) + place(axis, x, y)).cast::<i32>().read_unaligned());
        let along_y = _mm256_blend_epi32::<0b0010_0010>(two(1, 0, y), two(1, 1, y));
        let along_z = _mm256_blend_epi32::<0b1000_1000>(two(2, 0, y), two(2, 0, y + 1));
        let others = _mm256_blend_epi32::<0b1100_1100>(along_y, along_z);
        let along_x = _mm256_blend_epi32::<0b0010_0010>(two(0, 0, y), two(0, 1, y));
        let [a, b] = &SHUFFLES[case];
        let corners = _mm256_or_si256(_mm256_shuffle_epi8(others, _mm256_loadu_si256(a.as_ptr().cast())), _mm256_shuffle_epi8(along_x, _mm256_loadu_si256(b.as_ptr().cast())));
        if size_of::<I>() == 2 {
            _mm256_storeu_si256(to.cast(), corners);
            return;
        }
        let corners = _mm256_sub_epi16(corners, _mm256_set1_epi16(first as i16));
        let first = _mm256_set1_epi32(first as i32);
        _mm256_storeu_si256(to.cast(), _mm256_add_epi32(_mm256_cvtepu16_epi32(_mm256_castsi256_si128(corners)), first));
        _mm256_storeu_si256(to.cast::<__m256i>().add(1), _mm256_add_epi32(_mm256_cvtepu16_epi32(_mm256_extracti128_si256::<1>(corners)), first));
    }
}
