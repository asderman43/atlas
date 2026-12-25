//! The lanes between chunks: which chunk is next, and what it is.

use std::arch::x86_64::*;

use atlas_voxel::APRON;
use atlas_world::{lod::LEVELS, terrain::STRIDE};
use bevy_math::prelude::*;

use crate::{grid::{NONE, SIDE}, words::Root, CELLS};

use super::{super::{line::{Event, Ray, What}, Fan, For, Here}, wide::*, Lanes, AIR, SURFACE};

impl Fan {
    /// The lanes between chunks go into the next one, and through it if it is air.
    #[inline]
    #[target_feature(enable = "avx2")]
    pub(super) unsafe fn cross(&self, l: &mut Lanes, rays: &[Ray], between: &mut u32, inside: &mut u32, events: &mut Vec<Event>) {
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
        // Low enough for the trees of the chunk below.
        let near = {
            let low = _mm256_min_ps(_mm256_add_ps(o[1], _mm256_mul_ps(d[1], t)), _mm256_add_ps(o[1], _mm256_mul_ps(d[1], out)));
            // SAFETY: a height for each chunk.
            let trees = unsafe { _mm256_i32gather_ps::<4>(self.below.as_ptr(), id) };
            _mm256_movemask_ps(_mm256_cmp_ps::<_CMP_LT_OQ>(low, trees)) as u32
        };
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
}
