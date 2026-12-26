//! Numbers worked on one or eight at a time, so a rule of the generator is written once.
//!
//! [`Lanes`] is what a rule needs of a number. `f32` is one lane; [`Eight`] is eight, a plain
//! array that any processor can do; [`avx2::Wide`] is eight in one AVX2 register. Every
//! operation gives the same bits in each of them, but [`Lanes::near_mul_add`], which may round
//! once or twice and is only for values with an error allowed.
//!
//! [`Lanes`]' functions are `inline(always)`: with [`avx2::Wide`] they must end up in a
//! function compiled for AVX2 (`generator::on_lanes!`), or each operation is a call.

use std::ops::{Add, Div, Mul, Neg, Sub};

use atlas_voxel::Sample;

use crate::noise::{perlin2_of, perlin3_of};

/// Makes the function `$name` of the generic `$on`, which is `inline(always)`: compiled for
/// AVX2 and run so where the processor has it, else eight plain lanes.
macro_rules! on_lanes {
    ($(#[$m:meta])* $vis:vis fn $name:ident($($a:ident: $t:ty),* $(,)?) -> $r:ty = $on:ident) => {
        $(#[$m])*
        $vis fn $name($($a: $t),*) -> $r {
            #[cfg(target_arch = "x86_64")]
            {
                #[target_feature(enable = "avx2,fma")]
                fn wide($($a: $t),*) -> $r {
                    $on::<crate::lanes::avx2::Wide>($($a),*)
                }
                if crate::lanes::avx2::here() {
                    // SAFETY: the processor has them.
                    return unsafe { wide($($a),*) };
                }
            }
            $on::<crate::lanes::Eight>($($a),*)
        }
    };
}
pub(crate) use on_lanes;

/// Whole numbers beside [`Lanes`], 32 bits a lane, wrapping.
pub trait Whole: Copy {
    fn all(v: u32) -> Self;
    fn xor(self, o: Self) -> Self;
    fn plus(self, o: Self) -> Self;
    fn times(self, o: Self) -> Self;
    fn shr<const BY: i32>(self) -> Self;
    /// The first lanes of `from`.
    fn load(from: &[u32]) -> Self;
}

pub trait Lanes: Copy + Add<Output = Self> + Sub<Output = Self> + Mul<Output = Self> + Div<Output = Self> + Neg<Output = Self> {
    /// Yes or no a lane.
    type Mask: Copy;
    type Whole: Whole;
    const N: usize;

    fn all(v: f32) -> Self;
    /// Lane `i` is `f(i)`.
    fn from_fn(f: impl FnMut(usize) -> f32) -> Self;
    /// The first [`Self::N`] of `from`.
    fn load(from: &[f32]) -> Self;
    fn store(self, to: &mut [f32]);
    /// The first lane.
    fn first(self) -> f32;
    fn floor(self) -> Self;
    fn sqrt(self) -> Self;
    fn abs(self) -> Self;
    /// The lesser; neither is NaN.
    fn min(self, o: Self) -> Self;
    fn max(self, o: Self) -> Self;
    fn lt(self, o: Self) -> Self::Mask;
    fn le(self, o: Self) -> Self::Mask;
    fn and(a: Self::Mask, b: Self::Mask) -> Self::Mask;
    fn or(a: Self::Mask, b: Self::Mask) -> Self::Mask;
    /// `yes` in the lanes of the mask, else `no`.
    fn pick(mask: Self::Mask, yes: Self, no: Self) -> Self;
    /// The mask, a bit a lane.
    fn bits(mask: Self::Mask) -> u32;
    /// Truncated to whole numbers (all are in range).
    fn whole(self) -> Self::Whole;
    /// `i as f32`, of numbers under 2³¹.
    fn of(i: Self::Whole) -> Self;
    /// `table[i % 8]`.
    fn look(table: &[f32; 8], i: Self::Whole) -> Self;
    /// `self · b + c`, rounded once or twice.
    fn near_mul_add(self, b: Self, c: Self) -> Self;

    /// [`perlin2`](crate::noise::perlin2) at `(self, z)`, and `perlin3` at `(self, y, z)`: each
    /// one function that is called, as the generator asks for them in some eighty places.
    fn perlin2(self, z: Self, seed: u32) -> Self;
    fn perlin3(self, y: Self, z: Self, seed: u32) -> Self;

    /// The lanes, whole numbers under 65536, as the samples of those codes.
    #[inline(always)]
    fn store_samples(self, to: &mut [Sample]) {
        let mut v = [0.0; 8];
        self.store(&mut v);
        for (to, v) in to.iter_mut().zip(v).take(Self::N) {
            *to = Sample(v as u16);
        }
    }

    #[inline(always)]
    fn gt(self, o: Self) -> Self::Mask {
        o.lt(self)
    }

    #[inline(always)]
    fn any(mask: Self::Mask) -> bool {
        Self::bits(mask) != 0
    }

    /// `f` of each lane, one after another: for what has no operation of its own.
    #[inline(always)]
    fn each(self, f: impl Fn(f32) -> f32) -> Self {
        let mut v = [0.0; 8];
        self.store(&mut v);
        Self::from_fn(|i| f(v[i]))
    }
}

impl Whole for u32 {
    #[inline(always)]
    fn all(v: u32) -> Self {
        v
    }
    #[inline(always)]
    fn xor(self, o: Self) -> Self {
        self ^ o
    }
    #[inline(always)]
    fn plus(self, o: Self) -> Self {
        self.wrapping_add(o)
    }
    #[inline(always)]
    fn times(self, o: Self) -> Self {
        self.wrapping_mul(o)
    }
    #[inline(always)]
    fn shr<const BY: i32>(self) -> Self {
        self >> BY
    }
    #[inline(always)]
    fn load(from: &[u32]) -> Self {
        from[0]
    }
}

impl Lanes for f32 {
    type Mask = bool;
    type Whole = u32;
    const N: usize = 1;

    #[inline(always)]
    fn all(v: f32) -> Self {
        v
    }
    #[inline(always)]
    fn from_fn(mut f: impl FnMut(usize) -> f32) -> Self {
        f(0)
    }
    #[inline(always)]
    fn load(from: &[f32]) -> Self {
        from[0]
    }
    #[inline(always)]
    fn store(self, to: &mut [f32]) {
        to[0] = self;
    }
    #[inline(always)]
    fn first(self) -> f32 {
        self
    }
    #[inline(always)]
    fn floor(self) -> Self {
        f32::floor(self)
    }
    #[inline(always)]
    fn sqrt(self) -> Self {
        f32::sqrt(self)
    }
    #[inline(always)]
    fn abs(self) -> Self {
        f32::abs(self)
    }
    #[inline(always)]
    fn min(self, o: Self) -> Self {
        f32::min(self, o)
    }
    #[inline(always)]
    fn max(self, o: Self) -> Self {
        f32::max(self, o)
    }
    #[inline(always)]
    fn lt(self, o: Self) -> bool {
        self < o
    }
    #[inline(always)]
    fn le(self, o: Self) -> bool {
        self <= o
    }
    #[inline(always)]
    fn and(a: bool, b: bool) -> bool {
        a && b
    }
    #[inline(always)]
    fn or(a: bool, b: bool) -> bool {
        a || b
    }
    #[inline(always)]
    fn pick(mask: bool, yes: Self, no: Self) -> Self {
        if mask { yes } else { no }
    }
    #[inline(always)]
    fn bits(mask: bool) -> u32 {
        mask as u32
    }
    #[inline(always)]
    fn whole(self) -> u32 {
        self as i32 as u32
    }
    #[inline(always)]
    fn of(i: u32) -> Self {
        i as i32 as f32
    }
    #[inline(always)]
    fn look(table: &[f32; 8], i: u32) -> Self {
        table[(i & 7) as usize]
    }
    #[inline(always)]
    fn near_mul_add(self, b: Self, c: Self) -> Self {
        self * b + c
    }
    #[inline(never)]
    fn perlin2(self, z: Self, seed: u32) -> Self {
        perlin2_of(self, z, seed)
    }
    #[inline(never)]
    fn perlin3(self, y: Self, z: Self, seed: u32) -> Self {
        perlin3_of(self, y, z, seed)
    }
}

/// Eight lanes in an array.
#[derive(Clone, Copy, Debug)]
#[repr(align(32))]
pub struct Eight(pub [f32; 8]);

/// Eights as their numbers, one after another.
pub fn flat(of: &[Eight]) -> &[f32] {
    // SAFETY: an `Eight` is eight `f32`s and nothing else.
    unsafe { std::slice::from_raw_parts(of.as_ptr().cast(), 8 * of.len()) }
}

pub fn flat_mut(of: &mut [Eight]) -> &mut [f32] {
    // SAFETY: as in `flat`.
    unsafe { std::slice::from_raw_parts_mut(of.as_mut_ptr().cast(), 8 * of.len()) }
}

#[derive(Clone, Copy, Debug)]
#[repr(align(32))]
pub struct EightWhole(pub [u32; 8]);

/// `[f(0), .. f(7)]`, written out: a call of `array::from_fn` isn't inlined for sure.
macro_rules! eight {
    ($i:ident => $e:expr) => {
        [{ let $i = 0; $e }, { let $i = 1; $e }, { let $i = 2; $e }, { let $i = 3; $e }, { let $i = 4; $e }, { let $i = 5; $e }, { let $i = 6; $e }, { let $i = 7; $e }]
    };
}

macro_rules! operators {
    ($($trait:ident $name:ident $op:tt),*) => {
        $(impl $trait for Eight {
            type Output = Self;
            #[inline(always)]
            fn $name(self, o: Self) -> Self {
                Eight(eight!(i => self.0[i] $op o.0[i]))
            }
        })*
    };
}
operators!(Add add +, Sub sub -, Mul mul *, Div div /);

impl Neg for Eight {
    type Output = Self;
    #[inline(always)]
    fn neg(self) -> Self {
        Eight(eight!(i => -self.0[i]))
    }
}

impl Whole for EightWhole {
    #[inline(always)]
    fn all(v: u32) -> Self {
        EightWhole([v; 8])
    }
    #[inline(always)]
    fn xor(self, o: Self) -> Self {
        EightWhole(eight!(i => self.0[i] ^ o.0[i]))
    }
    #[inline(always)]
    fn plus(self, o: Self) -> Self {
        EightWhole(eight!(i => self.0[i].wrapping_add(o.0[i])))
    }
    #[inline(always)]
    fn times(self, o: Self) -> Self {
        EightWhole(eight!(i => self.0[i].wrapping_mul(o.0[i])))
    }
    #[inline(always)]
    fn shr<const BY: i32>(self) -> Self {
        EightWhole(eight!(i => self.0[i] >> BY))
    }
    #[inline(always)]
    fn load(from: &[u32]) -> Self {
        EightWhole(from[..8].try_into().unwrap())
    }
}

impl Lanes for Eight {
    type Mask = [bool; 8];
    type Whole = EightWhole;
    const N: usize = 8;

    #[inline(always)]
    fn all(v: f32) -> Self {
        Eight([v; 8])
    }
    #[inline(always)]
    fn from_fn(mut f: impl FnMut(usize) -> f32) -> Self {
        Eight(eight!(i => f(i)))
    }
    #[inline(always)]
    fn load(from: &[f32]) -> Self {
        Eight(from[..8].try_into().unwrap())
    }
    #[inline(always)]
    fn store(self, to: &mut [f32]) {
        to[..8].copy_from_slice(&self.0);
    }
    #[inline(always)]
    fn first(self) -> f32 {
        self.0[0]
    }
    #[inline(always)]
    fn floor(self) -> Self {
        Eight(eight!(i => self.0[i].floor()))
    }
    #[inline(always)]
    fn sqrt(self) -> Self {
        Eight(eight!(i => self.0[i].sqrt()))
    }
    #[inline(always)]
    fn abs(self) -> Self {
        Eight(eight!(i => self.0[i].abs()))
    }
    #[inline(always)]
    fn min(self, o: Self) -> Self {
        Eight(eight!(i => self.0[i].min(o.0[i])))
    }
    #[inline(always)]
    fn max(self, o: Self) -> Self {
        Eight(eight!(i => self.0[i].max(o.0[i])))
    }
    #[inline(always)]
    fn lt(self, o: Self) -> [bool; 8] {
        eight!(i => self.0[i] < o.0[i])
    }
    #[inline(always)]
    fn le(self, o: Self) -> [bool; 8] {
        eight!(i => self.0[i] <= o.0[i])
    }
    #[inline(always)]
    fn and(a: [bool; 8], b: [bool; 8]) -> [bool; 8] {
        eight!(i => a[i] & b[i])
    }
    #[inline(always)]
    fn or(a: [bool; 8], b: [bool; 8]) -> [bool; 8] {
        eight!(i => a[i] | b[i])
    }
    #[inline(always)]
    fn pick(mask: [bool; 8], yes: Self, no: Self) -> Self {
        Eight(eight!(i => if mask[i] { yes.0[i] } else { no.0[i] }))
    }
    #[inline(always)]
    fn bits(mask: [bool; 8]) -> u32 {
        (0..8).fold(0, |b, i| b | (mask[i] as u32) << i)
    }
    #[inline(always)]
    fn whole(self) -> EightWhole {
        EightWhole(eight!(i => self.0[i] as i32 as u32))
    }
    #[inline(always)]
    fn of(v: EightWhole) -> Self {
        Eight(eight!(i => v.0[i] as i32 as f32))
    }
    #[inline(always)]
    fn look(table: &[f32; 8], v: EightWhole) -> Self {
        Eight(eight!(i => table[(v.0[i] & 7) as usize]))
    }
    #[inline(always)]
    fn near_mul_add(self, b: Self, c: Self) -> Self {
        self * b + c
    }
    #[inline(never)]
    fn perlin2(self, z: Self, seed: u32) -> Self {
        perlin2_of(self, z, seed)
    }
    #[inline(never)]
    fn perlin3(self, y: Self, z: Self, seed: u32) -> Self {
        perlin3_of(self, y, z, seed)
    }
}

#[cfg(target_arch = "x86_64")]
pub mod avx2 {
    //! Eight lanes in a register. Making one needs a processor with AVX2 and FMA:
    //! [`here`] says whether this is one, and `generator::on_lanes!` asks it.

    use super::*;
    use std::arch::x86_64::*;

    /// Whether this processor can.
    pub fn here() -> bool {
        is_x86_feature_detected!("avx2") && is_x86_feature_detected!("fma")
    }

    #[derive(Clone, Copy, Debug)]
    pub struct Wide(pub __m256);
    #[derive(Clone, Copy, Debug)]
    pub struct WideWhole(pub __m256i);

    // SAFETY, of every block here: only code that has asked `here` uses these types.
    macro_rules! operators {
        ($($trait:ident $name:ident $op:ident),*) => {
            $(impl $trait for Wide {
                type Output = Self;
                #[inline(always)]
                fn $name(self, o: Self) -> Self {
                    Wide(unsafe { $op(self.0, o.0) })
                }
            })*
        };
    }
    operators!(Add add _mm256_add_ps, Sub sub _mm256_sub_ps, Mul mul _mm256_mul_ps, Div div _mm256_div_ps);

    impl Neg for Wide {
        type Output = Self;
        #[inline(always)]
        fn neg(self) -> Self {
            Wide(unsafe { _mm256_xor_ps(self.0, _mm256_set1_ps(-0.0)) })
        }
    }

    impl Whole for WideWhole {
        #[inline(always)]
        fn all(v: u32) -> Self {
            WideWhole(unsafe { _mm256_set1_epi32(v as i32) })
        }
        #[inline(always)]
        fn xor(self, o: Self) -> Self {
            WideWhole(unsafe { _mm256_xor_si256(self.0, o.0) })
        }
        #[inline(always)]
        fn plus(self, o: Self) -> Self {
            WideWhole(unsafe { _mm256_add_epi32(self.0, o.0) })
        }
        #[inline(always)]
        fn times(self, o: Self) -> Self {
            WideWhole(unsafe { _mm256_mullo_epi32(self.0, o.0) })
        }
        #[inline(always)]
        fn shr<const BY: i32>(self) -> Self {
            WideWhole(unsafe { _mm256_srli_epi32::<BY>(self.0) })
        }
        #[inline(always)]
        fn load(from: &[u32]) -> Self {
            assert!(from.len() >= 8);
            WideWhole(unsafe { _mm256_loadu_si256(from.as_ptr().cast()) })
        }
    }

    impl Lanes for Wide {
        type Mask = __m256;
        type Whole = WideWhole;
        const N: usize = 8;

        #[inline(always)]
        fn all(v: f32) -> Self {
            Wide(unsafe { _mm256_set1_ps(v) })
        }
        #[inline(always)]
        fn from_fn(mut f: impl FnMut(usize) -> f32) -> Self {
            Self::load(&eight!(i => f(i)))
        }
        #[inline(always)]
        fn load(from: &[f32]) -> Self {
            assert!(from.len() >= 8);
            Wide(unsafe { _mm256_loadu_ps(from.as_ptr()) })
        }
        #[inline(always)]
        fn store(self, to: &mut [f32]) {
            assert!(to.len() >= 8);
            unsafe { _mm256_storeu_ps(to.as_mut_ptr(), self.0) }
        }
        #[inline(always)]
        fn first(self) -> f32 {
            unsafe { _mm256_cvtss_f32(self.0) }
        }
        #[inline(always)]
        fn floor(self) -> Self {
            Wide(unsafe { _mm256_floor_ps(self.0) })
        }
        #[inline(always)]
        fn sqrt(self) -> Self {
            Wide(unsafe { _mm256_sqrt_ps(self.0) })
        }
        #[inline(always)]
        fn abs(self) -> Self {
            Wide(unsafe { _mm256_andnot_ps(_mm256_set1_ps(-0.0), self.0) })
        }
        #[inline(always)]
        fn min(self, o: Self) -> Self {
            Wide(unsafe { _mm256_min_ps(self.0, o.0) })
        }
        #[inline(always)]
        fn max(self, o: Self) -> Self {
            Wide(unsafe { _mm256_max_ps(self.0, o.0) })
        }
        #[inline(always)]
        fn lt(self, o: Self) -> __m256 {
            unsafe { _mm256_cmp_ps::<_CMP_LT_OQ>(self.0, o.0) }
        }
        #[inline(always)]
        fn le(self, o: Self) -> __m256 {
            unsafe { _mm256_cmp_ps::<_CMP_LE_OQ>(self.0, o.0) }
        }
        #[inline(always)]
        fn and(a: __m256, b: __m256) -> __m256 {
            unsafe { _mm256_and_ps(a, b) }
        }
        #[inline(always)]
        fn or(a: __m256, b: __m256) -> __m256 {
            unsafe { _mm256_or_ps(a, b) }
        }
        #[inline(always)]
        fn pick(mask: __m256, yes: Self, no: Self) -> Self {
            Wide(unsafe { _mm256_blendv_ps(no.0, yes.0, mask) })
        }
        #[inline(always)]
        fn bits(mask: __m256) -> u32 {
            unsafe { _mm256_movemask_ps(mask) as u32 }
        }
        #[inline(always)]
        fn whole(self) -> WideWhole {
            WideWhole(unsafe { _mm256_cvttps_epi32(self.0) })
        }
        #[inline(always)]
        fn of(v: WideWhole) -> Self {
            Wide(unsafe { _mm256_cvtepi32_ps(v.0) })
        }
        #[inline(always)]
        fn look(table: &[f32; 8], v: WideWhole) -> Self {
            Wide(unsafe { _mm256_permutevar8x32_ps(_mm256_loadu_ps(table.as_ptr()), v.0) })
        }
        #[inline(always)]
        fn store_samples(self, to: &mut [Sample]) {
            assert!(to.len() >= 8);
            // `Sample` is a `u16` (transparent).
            unsafe {
                let v = _mm256_cvttps_epi32(self.0);
                _mm_storeu_si128(to.as_mut_ptr().cast(), _mm_packus_epi32(_mm256_castsi256_si128(v), _mm256_extracti128_si256::<1>(v)));
            }
        }
        #[inline(always)]
        fn near_mul_add(self, b: Self, c: Self) -> Self {
            Wide(unsafe { _mm256_fmadd_ps(self.0, b.0, c.0) })
        }
        #[inline(always)]
        fn perlin2(self, z: Self, seed: u32) -> Self {
            #[target_feature(enable = "avx2,fma")]
            #[inline(never)]
            fn wide(x: Wide, z: Wide, seed: u32) -> Wide {
                perlin2_of(x, z, seed)
            }
            unsafe { wide(self, z, seed) }
        }
        #[inline(always)]
        fn perlin3(self, y: Self, z: Self, seed: u32) -> Self {
            #[target_feature(enable = "avx2,fma")]
            #[inline(never)]
            fn wide(x: Wide, y: Wide, z: Wide, seed: u32) -> Wide {
                perlin3_of(x, y, z, seed)
            }
            unsafe { wide(self, y, z, seed) }
        }
    }
}
