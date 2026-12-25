//! The lanes in a chunk with surface: a step through its words, and what they met there.

use std::arch::x86_64::*;

use bevy_math::prelude::*;

use crate::Pass;

use super::{super::{line::{Event, Ray, What}, Fan, For, Here}, wide::*, Lanes};

impl Fan {
    /// The lanes in a chunk with surface take a step, as in `Words::pass`.
    #[inline]
    #[target_feature(enable = "avx2")]
    pub(super) unsafe fn step(&self, l: &mut Lanes, rays: &[Ray], between: &mut u32, inside: &mut u32, events: &mut Vec<Event>) {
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
    pub(super) fn passes(&self, l: &mut Lanes, rays: &[Ray], ends: u32, stops: u32, between: &mut u32, inside: &mut u32, events: &mut Vec<Event>) {
        *inside &= !(ends | stops);
        let mut rest = ends | stops;
        while rest != 0 {
            let k = rest.trailing_zeros() as usize;
            rest &= rest - 1;
            let (id, ray, stopped) = (l.id.0[k] as usize, l.ray[k], stops >> k & 1 != 0);
            let (t, out, skims) = (l.t.0[k], l.out.0[k], l.skims.0[k] != 0);
            let (y, to, trees) = (l.o[1].0[k] + l.d[1].0[k] * t, l.o[1].0[k] + l.d[1].0[k] * out, self.flat[id].trees);
            if stopped || skims || (y.min(to) <= trees[1] && y.max(to) >= trees[0]) {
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
