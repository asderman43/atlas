//! Lines followed eight at a time, on processors with AVX2. The same as [`Fan::line`], and
//! held to it by a test: what is rare (trees, faces, where a line ends) goes through the
//! same code, one line at a time.
//!
//! A lane holds a line and is either between chunks or in one with surface. Each round does
//! the step most lanes wait for; a lane whose line ended takes the next.

use std::arch::x86_64::*;

use atlas_voxel::APRON;
use atlas_world::{lod::LEVELS, terrain::STRIDE};
use bevy_math::prelude::*;

use crate::{canopy::OVER, grid::{NONE, SIDE}, words::Root, Pass, CELLS};

use super::{line::{Event, Ray, Walk, What}, Fan, For, Here};

/// What the lanes look up of a chunk; by its place in the list.
#[derive(Clone, Copy)]
#[repr(C)]
pub(super) struct Flat {
    lo: [f32; 3],
    size: f32,
    level: i32,
    kind: i32,
    /// Trees or grass stand on it.
    tall: i32,
    _room: i32,
}

const AIR: i32 = 1;
const SURFACE: i32 = 3;

/// Whether this processor can.
pub(super) fn able() -> bool {
    is_x86_feature_detected!("avx2")
}

#[derive(Clone, Copy)]
#[repr(C, align(32))]
struct F([f32; 8]);
#[derive(Clone, Copy)]
#[repr(C, align(32))]
struct I([i32; 8]);
/// 64 bits a lane: the first four lanes, then the others.
#[derive(Clone, Copy)]
#[repr(C, align(32))]
struct Q([u64; 8]);

type Wide = [__m256i; 2];

/// The three axes, written out: a call of `array::from_fn` isn't compiled for AVX2, and passes
/// every lane through memory.
macro_rules! three {
    ($x:ident => $e:expr) => {
        [{ let $x = 0; $e }, { let $x = 1; $e }, { let $x = 2; $e }]
    };
}

macro_rules! avx2 {
    ($($(#[$m:meta])* fn $name:ident($($a:ident: $t:ty),*) $(-> $r:ty)? $b:block)*) => {
        $($(#[$m])* #[inline] #[target_feature(enable = "avx2")] fn $name($($a: $t),*) $(-> $r)? $b)*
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
unsafe fn fetch(at: Wide, old: Wide, mask: Wide) -> Wide {
    [_mm256_mask_i64gather_epi64::<1>(old[0], std::ptr::null(), at[0], mask[0]), _mm256_mask_i64gather_epi64::<1>(old[1], std::ptr::null(), at[1], mask[1])]
}

struct Lanes {
    // The line.
    ray: [u32; 8],
    o: [F; 3],
    d: [F; 3],
    inverse: [F; 3],
    limit: F,
    /// Its walk, as in [`Walk`]; `before[0]` is -1 for none.
    t: F,
    level: I,
    entered: [bool; 8],
    before: (I, I, F),
    rounds: [u16; 8],
    // The chunk it is in, and where it leaves it.
    id: I,
    lo: [F; 3],
    size: F,
    out: F,
    // In a chunk with surface: as in `Words::pass`.
    a: [F; 3],
    length: F,
    at: F,
    skims: I,
    root: (Q, Q, Q),
    blocks: Q,
    leaves: Q,
    in_block: I,
    block: (Q, Q, Q),
    in_leaf: I,
    leaf: Q,
}

impl Fan {
    /// What the lanes look up, brought up to date with `here` and the grid.
    pub(super) fn flatten(&mut self) {
        self.flat.clear();
        self.roots.clear();
        for (i, here) in self.here.iter().enumerate() {
            let c = self.grid.chunk(i);
            let (kind, root) = match here {
                Here::Unknown => (0, Root::default()),
                Here::Air => (AIR, Root::default()),
                Here::Rock => (2, Root::default()),
                Here::Surface(m, _) => (SURFACE, m.root()),
            };
            self.flat.push(Flat { lo: c.lo.to_array(), size: c.size, level: c.level as i32, kind, tall: -(self.tall[i].is_some() as i32), _room: 0 });
            self.roots.push(root);
        }
    }

    /// Follows lines, and says what they found; not in their order.
    ///
    /// # Safety
    /// The processor has AVX2 ([`able`]), and [`Fan::flatten`] ran since `here` or the grid
    /// changed.
    #[target_feature(enable = "avx2")]
    pub(super) unsafe fn eight(&self, rays: &[Ray], events: &mut Vec<Event>) {
        let (none, zero) = (F([0.0; 8]), I([0; 8]));
        let word = Q([0; 8]);
        let mut l = Lanes { ray: [0; 8], o: [none; 3], d: [F([1.0; 8]); 3], inverse: [F([1.0; 8]); 3], limit: none, t: none, level: zero, entered: [false; 8], before: (zero, zero, none), rounds: [0; 8], id: zero, lo: [none; 3], size: F([1.0; 8]), out: none, a: [none; 3], length: none, at: none, skims: zero, root: (word, word, word), blocks: word, leaves: word, in_block: zero, block: (word, word, word), in_leaf: zero, leaf: word };
        let origin = self.grid.origin.as_vec3();
        let mut next = 0;
        // Lanes between chunks, and those in one.
        let (mut between, mut inside) = (0u32, 0u32);
        let tall = self.tall.iter().any(Option::is_some);
        loop {
            let mut idle = !(between | inside) & 255;
            while idle != 0 && next < rays.len() {
                let k = idle.trailing_zeros() as usize;
                idle &= idle - 1;
                between |= 1 << k;
                let r = &rays[next];
                let (o, inverse) = (r.from - origin, r.d.recip());
                for x in 0..3 {
                    (l.o[x].0[k], l.d[x].0[k], l.inverse[x].0[k]) = (o[x], r.d[x], inverse[x]);
                }
                (l.ray[k], l.limit.0[k], l.t.0[k], l.level.0[k], l.entered[k], l.before.0 .0[k], l.rounds[k]) = (next as u32, r.limit, 0.0, 0, false, -1, 0);
                next += 1;
            }
            if between | inside == 0 {
                return;
            }
            if between.count_ones() >= inside.count_ones() {
                // SAFETY: as asked of the caller.
                unsafe { self.cross(&mut l, rays, &mut between, &mut inside, tall, events) };
            } else {
                // SAFETY: the same.
                unsafe { self.step(&mut l, rays, &mut between, &mut inside, events) };
            }
        }
    }

    fn walk(l: &Lanes, k: usize) -> Walk {
        let (id, level, t) = (l.before.0 .0[k], l.before.1 .0[k], l.before.2 .0[k]);
        Walk { t: l.t.0[k], level: l.level.0[k] as u8, entered: l.entered[k], before: (id >= 0).then_some((id as usize, level as u8, t)) }
    }

    /// The lanes between chunks go into the next one, and through it if it is air.
    #[inline]
    #[target_feature(enable = "avx2")]
    unsafe fn cross(&self, l: &mut Lanes, rays: &[Ray], between: &mut u32, inside: &mut u32, tall: bool, events: &mut Vec<Event>) {
        let t = f(&l.t);
        let (o, d, inverse) = (three!(x => f(&l.o[x])), three!(x => f(&l.d[x])), three!(x => f(&l.inverse[x])));
        let going = mask_of(*between);
        // As `Grid::find`: at its level, then one coarser.
        let ahead = _mm256_add_ps(t, _mm256_set1_ps(2e-3));
        let (whole, rest) = self.grid.split();
        let fine: [__m256i; 3] = three!(x => {
            let p = _mm256_floor_ps(_mm256_add_ps(o[x], _mm256_mul_ps(d[x], ahead)));
            // Half a sample on, so that a whole number of chunks isn't rounded under itself.
            let p = _mm256_mul_ps(_mm256_add_ps(p, _mm256_set1_ps(rest[x] as f32 + 0.5)), _mm256_set1_ps(1.0 / STRIDE as f32));
            _mm256_add_epi32(_mm256_cvtps_epi32(_mm256_floor_ps(p)), _mm256_set1_epi32(whole[x]))
        });
        let first = self.grid.firsts();
        let first: [__m256i; 3] = three!(x => unsafe { _mm256_loadu_si256(first[x].as_ptr().cast()) });
        let ids = self.grid.ids();
        let at = |level: __m256i| {
            let j: [__m256i; 3] = three!(x => _mm256_sub_epi32(_mm256_srav_epi32(fine[x], level), _mm256_permutevar8x32_epi32(first[x], level)));
            let past = _mm256_and_si256(_mm256_or_si256(j[0], _mm256_or_si256(j[1], j[2])), _mm256_set1_epi32(!(SIDE - 1)));
            let fits = _mm256_and_si256(_mm256_cmpeq_epi32(past, _mm256_setzero_si256()), _mm256_cmpgt_epi32(_mm256_set1_epi32(LEVELS as i32), level));
            let slot = _mm256_add_epi32(j[0], _mm256_slli_epi32::<4>(_mm256_add_epi32(j[1], _mm256_slli_epi32::<4>(_mm256_add_epi32(j[2], _mm256_slli_epi32::<4>(level))))));
            // SAFETY: a slot that fits is in the list, which has one more behind the last.
            let id = unsafe { _mm256_mask_i32gather_epi32::<2>(_mm256_set1_epi32(NONE as i32), ids.as_ptr().cast(), slot, _mm256_and_si256(fits, going)) };
            _mm256_and_si256(id, _mm256_set1_epi32(0xffff))
        };
        let none = _mm256_set1_epi32(NONE as i32);
        let level = i(&l.level);
        let mut id = at(level);
        let mut lost = _mm256_cmpeq_epi32(id, none);
        if lanes(lost) & *between != 0 {
            id = pick_i(id, at(_mm256_add_epi32(level, _mm256_set1_epi32(1))), lost);
            lost = _mm256_cmpeq_epi32(id, none);
        }
        set_i(&mut l.id, id, going);
        let mut rest = lanes(lost) & *between;
        let mut waits = 0;
        // Finer, or outside the grids: one at a time.
        while rest != 0 {
            let k = rest.trailing_zeros() as usize;
            rest &= rest - 1;
            let (t, d) = (l.t.0[k], rays[l.ray[k] as usize].d);
            let o = Vec3::new(l.o[0].0[k], l.o[1].0[k], l.o[2].0[k]);
            if let Some(c) = self.grid.find(o + d * (t + 2e-3), l.level.0[k] as u8) {
                l.id.0[k] = c.id as i32;
                continue;
            }
            l.id.0[k] = 0;
            waits |= 1 << k;
            l.rounds[k] += 1;
            if l.entered[k] || d.y >= 0.0 || t >= l.limit.0[k] {
                events.push(Event { ray: l.ray[k], id: 0, what: What::Free });
                *between &= !(1 << k);
            } else if l.rounds[k] >= 256 {
                *between &= !(1 << k);
            } else {
                l.t.0[k] += CELLS as f32 * 0.5;
            }
        }
        let now = *between & !waits;
        if now == 0 {
            return;
        }
        let going = mask_of(now);
        let id = _mm256_and_si256(i(&l.id), going);
        let row = _mm256_slli_epi32::<3>(id);
        let flat = self.flat.as_ptr().cast::<i32>();
        // SAFETY: an id is a place in the list; lanes that wait look at the first.
        let get = |n: usize| unsafe { _mm256_i32gather_epi32::<4>(flat.add(n), row) };
        let lo: [__m256; 3] = three!(x => _mm256_castsi256_ps(get(x)));
        let size = _mm256_castsi256_ps(get(3));
        let (level, kind) = (get(4), get(5));
        let zero = _mm256_setzero_ps();
        let mut out = _mm256_set1_ps(f32::INFINITY);
        for x in 0..3 {
            let far = _mm256_add_ps(lo[x], _mm256_and_ps(size, _mm256_cmp_ps::<_CMP_GT_OQ>(d[x], zero)));
            let to = _mm256_mul_ps(_mm256_sub_ps(far, o[x]), inverse[x]);
            out = _mm256_min_ps(out, _mm256_blendv_ps(to, _mm256_set1_ps(f32::INFINITY), _mm256_cmp_ps::<_CMP_EQ_OQ>(d[x], zero)));
        }
        let limit = f(&l.limit);
        let out = _mm256_min_ps(_mm256_max_ps(out, _mm256_add_ps(t, _mm256_set1_ps(1e-3))), limit);
        set_i(&mut l.level, level, going);
        set(&mut l.out, out, going);
        set(&mut l.size, size, going);
        for x in 0..3 {
            set(&mut l.lo[x], lo[x], going);
        }
        let mut rest = now;
        let mut near = 0;
        if tall {
            let low = _mm256_min_ps(_mm256_add_ps(o[1], _mm256_mul_ps(d[1], t)), _mm256_add_ps(o[1], _mm256_mul_ps(d[1], out)));
            near = _mm256_movemask_ps(_mm256_cmp_ps::<_CMP_LT_OQ>(low, _mm256_add_ps(lo[1], _mm256_set1_ps(OVER)))) as u32;
        }
        let air = lanes(_mm256_cmpeq_epi32(kind, _mm256_set1_epi32(AIR)));
        let surface = lanes(_mm256_cmpeq_epi32(kind, _mm256_set1_epi32(SURFACE))) & now;
        let mut ended = 0;
        while rest != 0 {
            let k = rest.trailing_zeros() as usize;
            rest &= rest - 1;
            l.entered[k] = true;
            l.rounds[k] += 1;
            let bit = 1 << k;
            if (air | surface) & bit != 0 && near & bit == 0 {
                continue;
            }
            let (ray, id) = (l.ray[k], l.id.0[k] as usize);
            let r = &rays[ray as usize];
            let mut tell = |id: usize, what: What| {
                if what == What::Unknown || r.what != For::Way {
                    events.push(Event { ray, id: id as u32, what });
                }
            };
            if near & bit != 0 {
                let o = Vec3::new(l.o[0].0[k], l.o[1].0[k], l.o[2].0[k]);
                self.under(&self.grid.chunk(id), r, o, l.t.0[k], l.out.0[k], &mut tell);
            }
            match &self.here[id] {
                Here::Unknown => tell(id, What::Unknown),
                Here::Rock => self.at_rock(r, &Self::walk(l, k), &mut tell),
                _ => continue,
            }
            ended |= bit;
        }
        *between &= !ended;
        // Through air.
        let through = air & now;
        set(&mut l.t, out, mask_of(through));
        let mut done = through & _mm256_movemask_ps(_mm256_cmp_ps::<_CMP_GE_OQ>(out, limit)) as u32;
        while done != 0 {
            let k = done.trailing_zeros() as usize;
            done &= done - 1;
            events.push(Event { ray: l.ray[k], id: 0, what: What::Free });
            *between &= !(1 << k);
        }
        let mut tired = through & *between;
        while tired != 0 {
            let k = tired.trailing_zeros() as usize;
            tired &= tired - 1;
            if l.rounds[k] >= 256 {
                *between &= !(1 << k);
            }
        }
        if surface == 0 {
            return;
        }
        // Into one with surface.
        let new = mask_of(surface);
        let scale = _mm256_div_ps(_mm256_set1_ps(CELLS as f32), size);
        let a: [__m256; 3] = three!(x => {
            let a = _mm256_mul_ps(_mm256_sub_ps(_mm256_add_ps(o[x], _mm256_mul_ps(d[x], t)), lo[x]), scale);
            _mm256_add_ps(a, _mm256_set1_ps(APRON as f32 + 0.5 + 64.0))
        });
        let length = _mm256_mul_ps(_mm256_sub_ps(out, t), scale);
        let base = _mm256_set1_epi64x(self.roots.as_ptr() as i64);
        let step = _mm256_set1_epi64x(size_of::<Root>() as i64);
        let wide = unsigned(id);
        let at: Wide = [_mm256_add_epi64(base, _mm256_mul_epu32(wide[0], step)), _mm256_add_epi64(base, _mm256_mul_epu32(wide[1], step))];
        // SAFETY: a root for each chunk, of five words.
        let get = |n: i64| unsafe { fetch(plus_q(at, [_mm256_set1_epi64x(n * 8); 2]), [_mm256_setzero_si256(); 2], [_mm256_set1_epi64x(-1); 2]) };
        let root = (get(0), get(1), get(2));
        let place = |t: __m256| three!(x => place(a[x], d[x], t));
        // Nothing but air in the box round the whole way: through at once.
        let empty = none_q(both_q(either_q(root.0, root.1), span(place(_mm256_setzero_ps()), place(length), _mm_cvtsi32_si128(21))));
        let at = _mm256_and_ps(length, _mm256_castsi256_ps(empty));
        set_q(&mut l.root.0, root.0, new);
        set_q(&mut l.root.1, root.1, new);
        set_q(&mut l.root.2, root.2, new);
        set_q(&mut l.blocks, get(3), new);
        set_q(&mut l.leaves, get(4), new);
        for x in 0..3 {
            set(&mut l.a[x], a[x], new);
        }
        set(&mut l.length, length, new);
        set(&mut l.at, at, new);
        set_i(&mut l.skims, _mm256_setzero_si256(), new);
        set_i(&mut l.in_block, _mm256_set1_epi32(64), new);
        set_i(&mut l.in_leaf, _mm256_set1_epi32(64), new);
        *between &= !surface;
        *inside |= surface;
        let through = lanes(empty) & surface;
        if through != 0 {
            self.passes(l, rays, through, 0, between, inside, events);
        }
    }

    /// The lanes in a chunk with surface take a step, as in `Words::pass`.
    #[inline]
    #[target_feature(enable = "avx2")]
    unsafe fn step(&self, l: &mut Lanes, rays: &[Ray], between: &mut u32, inside: &mut u32, events: &mut Vec<Event>) {
        let going = mask_of(*inside);
        let (a, d, inverse) = (three!(x => f(&l.a[x])), three!(x => f(&l.d[x])), three!(x => f(&l.inverse[x])));
        let (at, length) = (f(&l.at), f(&l.length));
        let zero = _mm256_setzero_ps();
        let p: [__m256i; 3] = three!(x => place(a[x], d[x], at));
        let one = _mm256_set1_ps(1.0);
        let up: [__m256; 3] = three!(x => _mm256_and_ps(one, _mm256_cmp_ps::<_CMP_GT_OQ>(d[x], zero)));
        // Where the block round `p` is left, its size by the bits of `mask`.
        let leaves_at = |mask: __m256i, side: __m256| {
            let mut out = _mm256_set1_ps(f32::INFINITY);
            for x in 0..3 {
                let edge = _mm256_add_ps(_mm256_castsi256_ps(_mm256_and_si256(p[x], mask)), _mm256_mul_ps(up[x], side));
                let to = _mm256_mul_ps(_mm256_sub_ps(edge, a[x]), inverse[x]);
                out = _mm256_min_ps(out, _mm256_blendv_ps(to, _mm256_set1_ps(f32::INFINITY), _mm256_cmp_ps::<_CMP_EQ_OQ>(d[x], zero)));
            }
            out
        };
        // Its last place there, or the line's.
        let last = |mask: __m256i, out: __m256| -> [__m256i; 3] {
            let t = _mm256_min_ps(out, length);
            three!(x => {
                let lo = _mm256_castsi256_ps(_mm256_and_si256(p[x], mask));
                let hi = _mm256_castsi256_ps(_mm256_or_si256(p[x], _mm256_andnot_si256(mask, _mm256_set1_epi32(-1))));
                _mm256_castps_si256(_mm256_min_ps(_mm256_max_ps(_mm256_castsi256_ps(place(a[x], d[x], t)), lo), hi))
            })
        };
        let by = |bits: i32| _mm256_set1_epi32(-1 << bits);
        let on = _mm256_add_ps(at, _mm256_set1_ps(1e-3));

        let root = (q(&l.root.0), q(&l.root.1));
        let n = part(p, _mm_cvtsi32_si128(21));
        let mut rock = has(root.0, n);
        let in_block = _mm256_and_si256(has(root.1, n), going);
        let mut mask = by(21);
        let mut side = _mm256_set1_ps(16.0);
        // Lanes that leave the block they are in with this step, and to where.
        let mut skip = _mm256_setzero_si256();
        let mut to = at;
        let mut in_leaf = _mm256_setzero_si256();
        let mut leaf = q(&l.leaf);
        if lanes(in_block) != 0 {
            let mut block = (q(&l.block.0), q(&l.block.1), q(&l.block.2));
            let new = _mm256_andnot_si256(_mm256_cmpeq_epi32(n, i(&l.in_block)), in_block);
            if lanes(new) != 0 {
                let nth = plus_q(q(&l.root.2), below(root.1, n));
                let place = { let h = 0; let first = _mm256_add_epi64(q(&l.blocks)[h], _mm256_mul_epu32(nth[h], _mm256_set1_epi64x(size_of::<crate::words::Block>() as i64))); let h = 1; [first, _mm256_add_epi64(q(&l.blocks)[h], _mm256_mul_epu32(nth[h], _mm256_set1_epi64x(size_of::<crate::words::Block>() as i64)))] };
                let w = widen(new);
                // SAFETY: the parts that are mixed have a block each, from the first on.
                block = unsafe { (fetch(place, block.0, w), fetch(plus_q(place, [_mm256_set1_epi64x(8); 2]), block.1, w), fetch(plus_q(place, [_mm256_set1_epi64x(16); 2]), block.2, w)) };
                put_q(&mut l.block.0, block.0);
                put_q(&mut l.block.1, block.1);
                put_q(&mut l.block.2, block.2);
                set_i(&mut l.in_block, n, new);
                set_i(&mut l.in_leaf, _mm256_set1_epi32(64), new);
                let out = leaves_at(by(21), _mm256_set1_ps(16.0));
                let empty = none_q(both_q(either_q(block.0, block.1), span(p, last(by(21), out), _mm_cvtsi32_si128(19))));
                skip = _mm256_and_si256(new, empty);
                to = out;
            }
            let m = part(p, _mm_cvtsi32_si128(19));
            rock = pick_i(rock, has(block.0, m), in_block);
            mask = pick_i(mask, by(19), in_block);
            side = pick(side, _mm256_set1_ps(4.0), in_block);
            in_leaf = _mm256_andnot_si256(skip, _mm256_and_si256(in_block, has(block.1, m)));
            if lanes(in_leaf) != 0 {
                let new = _mm256_andnot_si256(_mm256_cmpeq_epi32(m, i(&l.in_leaf)), in_leaf);
                if lanes(new) != 0 {
                    let nth = plus_q(block.2, below(block.1, m));
                    let place = { let h = 0; let first = _mm256_add_epi64(q(&l.leaves)[h], _mm256_slli_epi64::<3>(nth[h])); let h = 1; [first, _mm256_add_epi64(q(&l.leaves)[h], _mm256_slli_epi64::<3>(nth[h]))] };
                    // SAFETY: as the blocks.
                    leaf = unsafe { fetch(place, leaf, widen(new)) };
                    put_q(&mut l.leaf, leaf);
                    set_i(&mut l.in_leaf, m, new);
                    let out = leaves_at(by(19), _mm256_set1_ps(4.0));
                    let end = last(by(19), out);
                    let round = span(p, end, _mm_cvtsi32_si128(17));
                    let round = either_q(round, [_mm256_srli_epi64::<4>(round[0]), _mm256_srli_epi64::<4>(round[1])]);
                    let empty = none_q(both_q(leaf, round));
                    // With the samples under it, which it might skim; those of the leaf
                    // below aren't at hand.
                    let low = _mm256_and_si256(_mm256_srli_epi32::<17>(_mm256_min_epi32(p[1], end[1])), _mm256_set1_epi32(3));
                    let sure = _mm256_or_si256(i(&l.skims), _mm256_cmpgt_epi32(low, _mm256_setzero_si256()));
                    let over = _mm256_and_si256(new, _mm256_and_si256(empty, sure));
                    to = pick(to, out, over);
                    skip = _mm256_or_si256(skip, over);
                }
                rock = pick_i(rock, has(leaf, part(p, _mm_cvtsi32_si128(17))), in_leaf);
                mask = pick_i(mask, by(17), in_leaf);
                side = pick(side, one, in_leaf);
            }
        }
        let stops = lanes(_mm256_andnot_si256(skip, rock)) & *inside;
        let out = leaves_at(mask, side);
        // Over the lower half of a cell: does the line skim what is under it?
        let low = _mm256_castsi256_ps(_mm256_and_si256(p[1], mask));
        let height = _mm256_sub_ps(_mm256_min_ps(_mm256_castsi256_ps(p[1]), _mm256_add_ps(a[1], _mm256_mul_ps(d[1], out))), low);
        let close = _mm256_castps_si256(_mm256_cmp_ps::<_CMP_LT_OQ>(height, _mm256_set1_ps(0.5)));
        let close = _mm256_andnot_si256(_mm256_or_si256(skip, i(&l.skims)), _mm256_and_si256(in_leaf, close));
        let close = _mm256_and_si256(close, mask_of(*inside & !stops));
        if lanes(close) != 0 {
            let m = part(p, _mm_cvtsi32_si128(17));
            let above = _mm256_cmpgt_epi32(_mm256_and_si256(m, _mm256_set1_epi32(12)), _mm256_setzero_si256());
            let met = _mm256_and_si256(_mm256_and_si256(close, above), has(leaf, _mm256_sub_epi32(m, _mm256_set1_epi32(4))));
            set_i(&mut l.skims, met, met);
            // What is under it is in another leaf.
            let mut rest = lanes(_mm256_andnot_si256(above, close));
            if rest != 0 {
                let p = p.map(|v| { let mut to = I([0; 8]); put_i(&mut to, _mm256_and_si256(_mm256_srli_epi32::<17>(v), _mm256_set1_epi32(63))); to });
                while rest != 0 {
                    let k = rest.trailing_zeros() as usize;
                    rest &= rest - 1;
                    let s = UVec3::new(p[0].0[k] as u32, p[1].0[k] as u32, p[2].0[k] as u32);
                    if let (Here::Surface(words, _), true) = (&self.here[l.id.0[k] as usize], s.y > 0) {
                        l.skims.0[k] |= -(words.solid(s - UVec3::Y) as i32);
                    }
                }
            }
        }
        let to = _mm256_max_ps(pick(out, to, skip), on);
        let steps = *inside & !stops;
        set(&mut l.at, to, mask_of(steps));
        let ends = steps & _mm256_movemask_ps(_mm256_cmp_ps::<_CMP_GE_OQ>(to, length)) as u32;
        if ends | stops != 0 {
            self.passes(l, rays, ends, stops, between, inside, events);
        }
    }

    /// Lanes that got through their chunk (`ends`), and those that stopped in it.
    #[inline]
    #[target_feature(enable = "avx2")]
    #[allow(clippy::too_many_arguments)]
    fn passes(&self, l: &mut Lanes, rays: &[Ray], ends: u32, stops: u32, between: &mut u32, inside: &mut u32, events: &mut Vec<Event>) {
        *inside &= !(ends | stops);
        let mut rest = ends | stops;
        while rest != 0 {
            let k = rest.trailing_zeros() as usize;
            rest &= rest - 1;
            let (id, ray, stopped) = (l.id.0[k] as usize, l.ray[k], stops >> k & 1 != 0);
            let (t, out, skims) = (l.t.0[k], l.out.0[k], l.skims.0[k] != 0);
            if stopped || skims || self.flat[id].tall != 0 {
                let r = &rays[ray as usize];
                let at = l.at.0[k];
                let pass = if stopped { Pass { meets: skims || !(at == 0.0 && t == 0.0), stops: true, at_once: at == 0.0, at } } else { Pass { meets: skims, ..Pass::default() } };
                let mut tell = |id: usize, what: What| {
                    if what == What::Unknown || r.what != For::Way {
                        events.push(Event { ray, id: id as u32, what });
                    }
                };
                if self.passed(&self.grid.chunk(id), r, &Self::walk(l, k), out, pass, &mut tell) {
                    continue;
                }
            }
            (l.before.0 .0[k], l.before.1 .0[k], l.before.2 .0[k]) = (id as i32, l.level.0[k], (t + out) * 0.5);
            l.t.0[k] = out;
            if out >= l.limit.0[k] {
                events.push(Event { ray, id: 0, what: What::Free });
            } else if l.rounds[k] < 256 {
                *between |= 1 << k;
            }
        }
    }
}

/// A place of a line in a chunk, as `Words::pass` keeps it.
#[inline]
#[target_feature(enable = "avx2")]
fn place(a: __m256, d: __m256, t: __m256) -> __m256i {
    let p = _mm256_add_ps(a, _mm256_mul_ps(d, _mm256_add_ps(t, _mm256_set1_ps(1e-3))));
    _mm256_castps_si256(_mm256_min_ps(_mm256_max_ps(p, _mm256_set1_ps(64.0)), _mm256_set1_ps(127.999)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{canopy::Canopy, fan::{Eyes, Known}};
    use atlas_mesh::Masks;
    use atlas_voxel::{Material, Sample, VoxelBuffer};
    use atlas_world::lod::NodeKey;

    /// Hills with caves under them, coarser further off; some chunks not known, trees on some.
    fn fan(seed: f32) -> Fan {
        let solid = |p: Vec3| {
            let hill = 40.0 + 25.0 * ((p.x * 0.031 + seed).sin() + (p.z * 0.043).cos());
            let cave = ((p.x * 0.11).sin() + (p.y * 0.17 + seed).sin() + (p.z * 0.13).sin()) > 0.9;
            p.y < hill && !cave
        };
        let near = (0..64).map(|i| NodeKey { level: 0, index: IVec3::new(i & 3, i >> 2 & 3, i >> 4) - 2 });
        let far = (0..64).map(|i| NodeKey { level: 1, index: IVec3::new(i & 3, i >> 2 & 3, i >> 4) - 2 }).filter(|k| k.index.cmplt(IVec3::NEG_ONE).any() || k.index.cmpgt(IVec3::ZERO).any());
        let keys: Vec<NodeKey> = near.chain(far).collect();
        let mut fan = Fan::default();
        fan.set_chunks(keys.iter().copied(), Vec3::ZERO);
        for (i, k) in keys.iter().enumerate().filter(|k| k.0 % 11 != 7) {
            let b = VoxelBuffer::from_fn(64, |x, y, z| if solid(k.to_world(Vec3::new(x as f32, y as f32, z as f32))) { Sample::new(255, Material::Stone) } else { Sample::AIR });
            let m = Masks::of_buffer(&b);
            let mixed = (0..63).any(|z| (0..63).any(|y| m.cut(y, z) != 0));
            fan.learned(*k, Known::of(if mixed { Ok(&m) } else { Err(m.row(5, 5) != 0) }));
            if i % 3 == 0 {
                fan.grown(*k, Canopy::of([(Vec3::new(10.0, 40.0, 10.0), Vec3::new(30.0, 75.0, 40.0))].into_iter(), 1.0));
            }
        }
        fan.look(Eyes { now: Vec3::new(3.0, 95.0, 5.0), velocity: Vec3::ZERO, facing: None }, 0.0, 0);
        fan
    }

    /// Eight at a time finds what one at a time does, line by line and in the same order.
    #[test]
    fn eight_lines_find_what_each_finds_alone() {
        if !able() {
            return;
        }
        let kinds = [For::Sight, For::Close, For::Near, For::Know, For::Way];
        let (mut met, mut unknown, mut free) = (0, 0, 0);
        for seed in 0..4 {
            let mut fan = fan(seed as f32);
            let rays: Vec<Ray> = (0..6000).map(|i| {
                let from = Vec3::new(3.0, 95.0, 5.0) + fan.scatter() * Vec3::new(180.0, 120.0, 180.0);
                let to = fan.scatter() * 300.0;
                // Some straight along an axis.
                let d = if i % 50 == 0 { [Vec3::X, Vec3::NEG_Y, Vec3::NEG_Z][i / 50 % 3] } else { (to - from).normalize() };
                Ray { from, d, limit: if i % 3 == 0 { from.distance(to) } else { f32::INFINITY }, what: kinds[i % 5], free: None }
            }).collect();
            let mut together = Vec::new();
            // SAFETY: `able`, and `look` brought all up to date.
            unsafe { fan.eight(&rays, &mut together) };
            together.sort_by_key(|e| e.ray);
            let mut together = together.into_iter().peekable();
            for (i, r) in rays.iter().enumerate() {
                let mut alone = Vec::new();
                fan.line(i as u32, r, &mut alone);
                let ours: Vec<Event> = std::iter::from_fn(|| together.next_if(|e| e.ray == i as u32)).collect();
                assert_eq!(ours, alone, "seed {seed}, line {i} from {} along {}, {}: eight at a time, then alone", r.from, r.d, r.limit);
                met += alone.iter().filter(|e| matches!(e.what, What::Met(_))).count();
                unknown += alone.iter().filter(|e| e.what == What::Unknown).count();
                free += alone.iter().filter(|e| e.what == What::Free).count();
            }
        }
        assert!(met > 5000 && unknown > 500 && free > 1000, "too little to tell: {met} met, {unknown} not known, {free} free");
    }
}
