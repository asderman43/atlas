//! Eight lanes of numbers and of 64-bit words, for `eight.rs`: what AVX2 has no single
//! operation for.

use std::arch::x86_64::*;

#[derive(Clone, Copy)]
#[repr(C, align(32))]
pub(super) struct F(pub [f32; 8]);
#[derive(Clone, Copy)]
#[repr(C, align(32))]
pub(super) struct I(pub [i32; 8]);
/// 64 bits a lane: the first four lanes, then the others.
#[derive(Clone, Copy)]
#[repr(C, align(32))]
pub(super) struct Q(pub [u64; 8]);

pub(super) type Wide = [__m256i; 2];

/// The three axes, written out: a call of `array::from_fn` isn't compiled for AVX2, and passes
/// every lane through memory.
macro_rules! three {
    ($x:ident => $e:expr) => {
        [{ let $x = 0; $e }, { let $x = 1; $e }, { let $x = 2; $e }]
    };
}

pub(super) use three;

macro_rules! avx2 {
    ($($(#[$m:meta])* fn $name:ident($($a:ident: $t:ty),*) $(-> $r:ty)? $b:block)*) => {
        $($(#[$m])* #[inline] #[target_feature(enable = "avx2")] pub(super) fn $name($($a: $t),*) $(-> $r)? $b)*
    };
}

avx2! {
    fn f(v: &F) -> __m256 { unsafe { _mm256_load_ps(v.0.as_ptr()) } }
    fn i(v: &I) -> __m256i { unsafe { _mm256_load_si256(v.0.as_ptr().cast()) } }
    fn q(v: &Q) -> Wide { unsafe { [_mm256_load_si256(v.0.as_ptr().cast()), _mm256_load_si256(v.0.as_ptr().add(4).cast())] } }
    fn put(to: &mut F, v: __m256) { unsafe { _mm256_store_ps(to.0.as_mut_ptr(), v) } }
    fn put_i(to: &mut I, v: __m256i) { unsafe { _mm256_store_si256(to.0.as_mut_ptr().cast(), v) } }
    fn put_q(to: &mut Q, v: Wide) { unsafe { _mm256_store_si256(to.0.as_mut_ptr().cast(), v[0]); _mm256_store_si256(to.0.as_mut_ptr().add(4).cast(), v[1]) } }
    /// `b` where the mask's sign is set, else `a`.
    fn pick(a: __m256, b: __m256, mask: __m256i) -> __m256 { _mm256_blendv_ps(a, b, _mm256_castsi256_ps(mask)) }
    fn pick_i(a: __m256i, b: __m256i, mask: __m256i) -> __m256i { _mm256_castps_si256(pick(_mm256_castsi256_ps(a), _mm256_castsi256_ps(b), mask)) }
    /// Changes the lanes of the mask.
    fn set(to: &mut F, v: __m256, mask: __m256i) { let v = pick(f(to), v, mask); put(to, v) }
    fn set_i(to: &mut I, v: __m256i, mask: __m256i) { let v = pick_i(i(to), v, mask); put_i(to, v) }
    fn set_q(to: &mut Q, v: Wide, mask: __m256i) { let v = pick_q(q(to), v, mask); put_q(to, v) }
    /// A mask of lanes as one of 64-bit lanes.
    fn widen(mask: __m256i) -> Wide { [_mm256_cvtepi32_epi64(_mm256_castsi256_si128(mask)), _mm256_cvtepi32_epi64(_mm256_extracti128_si256::<1>(mask))] }
    fn pick_q(a: Wide, b: Wide, mask: __m256i) -> Wide {
        let m = widen(mask);
        [_mm256_blendv_epi8(a[0], b[0], m[0]), _mm256_blendv_epi8(a[1], b[1], m[1])]
    }
    fn lanes(mask: __m256i) -> u32 { _mm256_movemask_ps(_mm256_castsi256_ps(mask)) as u32 }
    fn mask_of(lanes: u32) -> __m256i {
        let bits = _mm256_setr_epi32(1, 2, 4, 8, 16, 32, 64, 128);
        _mm256_cmpeq_epi32(_mm256_and_si256(_mm256_set1_epi32(lanes as i32), bits), bits)
    }
    fn unsigned(v: __m256i) -> Wide { [_mm256_cvtepu32_epi64(_mm256_castsi256_si128(v)), _mm256_cvtepu32_epi64(_mm256_extracti128_si256::<1>(v))] }
    /// The high halves of 64-bit lanes.
    fn highs(v: Wide) -> __m256i {
        _mm256_permute4x64_epi64::<0b11_01_10_00>(_mm256_castps_si256(_mm256_shuffle_ps::<0b11_01_11_01>(_mm256_castsi256_ps(v[0]), _mm256_castsi256_ps(v[1]))))
    }
    /// All ones in the lanes whose word has bit `at` set.
    fn has(word: Wide, at: __m256i) -> __m256i {
        let up = unsigned(_mm256_sub_epi32(_mm256_set1_epi32(63), at));
        _mm256_srai_epi32::<31>(highs([_mm256_sllv_epi64(word[0], up[0]), _mm256_sllv_epi64(word[1], up[1])]))
    }
    /// How many bits of `word` are set below bit `at`.
    fn below(word: Wide, at: __m256i) -> Wide {
        let at = unsigned(at);
        let one = _mm256_set1_epi64x(1);
        let count = |v: __m256i| {
            let table = _mm256_setr_epi8(0, 1, 1, 2, 1, 2, 2, 3, 1, 2, 2, 3, 2, 3, 3, 4, 0, 1, 1, 2, 1, 2, 2, 3, 1, 2, 2, 3, 2, 3, 3, 4);
            let low = _mm256_set1_epi8(15);
            let sum = _mm256_add_epi8(_mm256_shuffle_epi8(table, _mm256_and_si256(v, low)), _mm256_shuffle_epi8(table, _mm256_and_si256(_mm256_srli_epi16::<4>(v), low)));
            _mm256_sad_epu8(sum, _mm256_setzero_si256())
        };
        let part = |w: __m256i, at: __m256i| count(_mm256_and_si256(w, _mm256_sub_epi64(_mm256_sllv_epi64(one, at), one)));
        [part(word[0], at[0]), part(word[1], at[1])]
    }
    fn both_q(a: Wide, b: Wide) -> Wide { [_mm256_and_si256(a[0], b[0]), _mm256_and_si256(a[1], b[1])] }
    fn either_q(a: Wide, b: Wide) -> Wide { [_mm256_or_si256(a[0], b[0]), _mm256_or_si256(a[1], b[1])] }
    fn plus_q(a: Wide, b: Wide) -> Wide { [_mm256_add_epi64(a[0], b[0]), _mm256_add_epi64(a[1], b[1])] }
    /// All ones in the lanes whose word is nothing.
    fn none_q(v: Wide) -> __m256i {
        let zero = _mm256_setzero_si256();
        highs([_mm256_cmpeq_epi64(v[0], zero), _mm256_cmpeq_epi64(v[1], zero)])
    }
    /// The parts of the box round two places: `words::SPANS`, made here.
    fn span(a: [__m256i; 3], b: [__m256i; 3], shift: __m128i) -> Wide {
        let three = _mm256_set1_epi32(3);
        let of = |axis: usize| _mm256_or_si256(_mm256_and_si256(_mm256_srl_epi32(a[axis], shift), three), _mm256_slli_epi32::<2>(_mm256_and_si256(_mm256_srl_epi32(b[axis], shift), three)));
        // The parts of a row of four from one to the other, by both.
        const ROW: [i8; 16] = [1, 3, 7, 15, 3, 2, 6, 14, 7, 6, 4, 12, 15, 14, 12, 8];
        const NIBBLES: [i8; 16] = [0, 0x0f, 0xf0u8 as i8, -1, 0, 0x0f, 0xf0u8 as i8, -1, 0, 0x0f, 0xf0u8 as i8, -1, 0, 0x0f, 0xf0u8 as i8, -1];
        let table = |t: &[i8; 16]| _mm256_broadcastsi128_si256(unsafe { _mm_loadu_si128(t.as_ptr().cast()) });
        let row = |v: __m256i| _mm256_shuffle_epi8(table(&ROW), v);
        let (x, y, z) = (unsigned(row(of(0))), unsigned(row(of(1))), unsigned(row(of(2))));
        let nibbles = table(&NIBBLES);
        let half = |x: __m256i, y: __m256i, z: __m256i| {
            // x: its four bits in every half byte.
            let every = _mm256_setr_epi8(0, 0, 0, 0, 0, 0, 0, 0, 8, 8, 8, 8, 8, 8, 8, 8, 0, 0, 0, 0, 0, 0, 0, 0, 8, 8, 8, 8, 8, 8, 8, 8);
            let x = _mm256_shuffle_epi8(_mm256_or_si256(x, _mm256_slli_epi64::<4>(x)), every);
            // y: a half byte a bit, the same for every z.
            let two = _mm256_or_si256(_mm256_and_si256(y, _mm256_set1_epi64x(3)), _mm256_slli_epi64::<6>(_mm256_and_si256(y, _mm256_set1_epi64x(12))));
            let pairs = _mm256_setr_epi8(0, 1, 0, 1, 0, 1, 0, 1, 8, 9, 8, 9, 8, 9, 8, 9, 0, 1, 0, 1, 0, 1, 0, 1, 8, 9, 8, 9, 8, 9, 8, 9);
            let y = _mm256_shuffle_epi8(_mm256_shuffle_epi8(nibbles, two), pairs);
            // z: 16 bits a bit.
            let bit = _mm256_set1_epi64x(0x0008_0004_0002_0001);
            let all = _mm256_shuffle_epi8(z, _mm256_setr_epi8(0, -1, 0, -1, 0, -1, 0, -1, 8, -1, 8, -1, 8, -1, 8, -1, 0, -1, 0, -1, 0, -1, 0, -1, 8, -1, 8, -1, 8, -1, 8, -1));
            let z = _mm256_cmpeq_epi16(_mm256_and_si256(all, bit), bit);
            _mm256_and_si256(x, _mm256_and_si256(y, z))
        };
        [half(x[0], y[0], z[0]), half(x[1], y[1], z[1])]
    }
    /// The part of a block a place is in.
    fn part(p: [__m256i; 3], shift: __m128i) -> __m256i {
        let three = _mm256_set1_epi32(3);
        let of = |axis: usize| _mm256_and_si256(_mm256_srl_epi32(p[axis], shift), three);
        _mm256_or_si256(of(0), _mm256_or_si256(_mm256_slli_epi32::<2>(of(1)), _mm256_slli_epi32::<4>(of(2))))
    }
}

/// Eight 64-bit words from `at`, bytes on; `old` where the mask isn't set.
///
/// # Safety
/// Where the mask is set, `at` is the place of a word.
#[inline]
#[target_feature(enable = "avx2")]
pub(super) unsafe fn fetch(at: Wide, old: Wide, mask: Wide) -> Wide {
    [_mm256_mask_i64gather_epi64::<1>(old[0], std::ptr::null(), at[0], mask[0]), _mm256_mask_i64gather_epi64::<1>(old[1], std::ptr::null(), at[1], mask[1])]
}

/// A place of a line in a chunk, as `Words::pass` keeps it.
#[inline]
#[target_feature(enable = "avx2")]
pub(super) fn place(a: __m256, d: __m256, t: __m256) -> __m256i {
    let p = _mm256_add_ps(a, _mm256_mul_ps(d, _mm256_add_ps(t, _mm256_set1_ps(1e-3))));
    _mm256_castps_si256(_mm256_min_ps(_mm256_max_ps(p, _mm256_set1_ps(64.0)), _mm256_set1_ps(crate::words::TOP)))
}
