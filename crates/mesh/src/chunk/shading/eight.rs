//! Eight triangles at a time, on processors with AVX2: the same operations in the same order as
//! `super::round`.

use std::arch::x86_64::*;

use crate::packed::SAME;

use super::super::{vertices::Out, Index, Vertices, ROUND};

/// Three numbers of each of eight vertices.
type Three = [__m256; 3];

/// # Safety
/// The processor has AVX2.
#[target_feature(enable = "avx2,bmi1")]
pub(super) unsafe fn round<I: Index>(out: &Out, indexes: &[I], own: &[u32], v: &mut Vertices) {
    let total = out.positions.len();
    // Four numbers are read of three: one more vertex of room.
    assert!(out.positions.capacity() > total && v.normals.len() >= total && v.uses.len() >= total);
    let positions: *const f32 = out.positions.as_ptr().cast();
    let normals: *const f32 = v.normals.as_ptr().cast();
    for some in own.chunks(8) {
        // The last ones again where fewer than eight are left.
        let mut at = [[0usize; 8]; 3];
        for k in 0..8 {
            let t = some[k.min(some.len() - 1)] as usize;
            let t = &indexes[t..t + 3];
            (at[0][k], at[1][k], at[2][k]) = (t[0].at(), t[1].at(), t[2].at());
        }
        debug_assert!(at.iter().flatten().all(|&v| v < total));
        // SAFETY: the indexes are of vertices, all of which are there.
        let [a, b, c] = unsafe { [threes(positions, 3, &at[0]), threes(positions, 3, &at[1]), threes(positions, 3, &at[2])] };
        let (e, f) = (sub(b, a), sub(c, a));
        let cross = |i: usize, j: usize| _mm256_sub_ps(_mm256_mul_ps(e[i], f[j]), _mm256_mul_ps(f[i], e[j]));
        let n = [cross(1, 2), cross(2, 0), cross(0, 1)];
        let short = _mm256_div_ps(_mm256_set1_ps(1.0), _mm256_sqrt_ps(dot(n, n)));
        // (No triangle here is without an area: its corners lie inside three edges of a cube.)
        let n = [_mm256_mul_ps(n[0], short), _mm256_mul_ps(n[1], short), _mm256_mul_ps(n[2], short)];
        for at in &at {
            // SAFETY: as above.
            let own = unsafe { threes(normals, 4, at) };
            let same = _mm256_cmp_ps::<_CMP_GT_OQ>(dot(own, n), _mm256_set1_ps(SAME));
            let round = !_mm256_movemask_ps(same) as u32;
            for (k, &i) in at.iter().enumerate() {
                v.uses[i] |= (round >> k & 1) as u8 * ROUND;
            }
        }
    }
}

#[inline]
#[target_feature(enable = "avx2")]
fn sub(a: Three, b: Three) -> Three {
    [_mm256_sub_ps(a[0], b[0]), _mm256_sub_ps(a[1], b[1]), _mm256_sub_ps(a[2], b[2])]
}

#[inline]
#[target_feature(enable = "avx2")]
fn dot(a: Three, b: Three) -> __m256 {
    _mm256_add_ps(_mm256_add_ps(_mm256_mul_ps(a[0], b[0]), _mm256_mul_ps(a[1], b[1])), _mm256_mul_ps(a[2], b[2]))
}

/// The first three numbers of eight vertices, `each` numbers a vertex. (Loads and shuffles:
/// `gather` is slower for more than one number of a place.)
///
/// # Safety
/// There are four numbers at each place.
#[inline]
#[target_feature(enable = "avx2")]
unsafe fn threes(from: *const f32, each: usize, at: &[usize; 8]) -> Three {
    // SAFETY: as asked of the caller.
    let two = |i: usize, j: usize| unsafe { _mm256_insertf128_ps::<1>(_mm256_castps128_ps256(_mm_loadu_ps(from.add(each * at[i]))), _mm_loadu_ps(from.add(each * at[j]))) };
    let (a, b, c, d) = (two(0, 4), two(1, 5), two(2, 6), two(3, 7));
    let (xy, xy_) = (_mm256_unpacklo_ps(a, b), _mm256_unpacklo_ps(c, d));
    let (z, z_) = (_mm256_unpackhi_ps(a, b), _mm256_unpackhi_ps(c, d));
    [_mm256_shuffle_ps::<0b01_00_01_00>(xy, xy_), _mm256_shuffle_ps::<0b11_10_11_10>(xy, xy_), _mm256_shuffle_ps::<0b01_00_01_00>(z, z_)]
}
