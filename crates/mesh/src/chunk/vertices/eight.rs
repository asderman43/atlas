//! Eight vertices at a time, on processors with AVX2. The same operations in the same order as
//! [`edge_vertex`](crate::flying_edges::edge_vertex), so the same numbers to the last bit; a
//! test holds it to them.

use std::{arch::x86_64::*, ops::Range};

use atlas_voxel::{Material, VoxelBuffer, CROSSING, ISO};

use super::{super::{Vertices, FACE, FIRST, LAST, N, OWN}, Out};

const ROW: i32 = N as i32;
const PLANE: i32 = (N * N) as i32;

/// `super::plain`.
///
/// # Safety
/// The processor has AVX2.
#[target_feature(enable = "avx2")]
pub(super) unsafe fn fill(buffer: &VoxelBuffer, light: i8, v: &mut Vertices, out: &mut Out) {
    let (total, room) = (v.total, v.total + 8);
    debug_assert!(v.edges[..total].iter().all(|&e| [e % N as u32, e / N as u32 % N as u32, e / (N * N) as u32].iter().all(|&c| (FIRST..=LAST).contains(&(c as usize)))));
    assert!(v.edges.len() >= room && v.uses.len() >= room);
    assert!(buffer.samples().len() == N * N * N && v.normals.len() >= room);
    assert!(out.positions.capacity() >= room && out.normals.capacity() >= room && out.weights.iter().all(|w| w.capacity() >= room));
    let mut to = To {
        samples: buffer.samples().as_ptr().cast(),
        edges: v.edges.as_ptr(),
        uses: v.uses.as_ptr(),
        positions: out.positions.as_mut_ptr().cast(),
        shown: out.normals.as_mut_ptr().cast(),
        weights: [out.weights[0].as_mut_ptr().cast(), out.weights[1].as_mut_ptr().cast()],
        normals: v.normals.as_mut_ptr().cast(),
        light,
        lo: [_mm256_set1_ps(f32::INFINITY); 3],
        hi: [_mm256_set1_ps(f32::NEG_INFINITY); 3],
    };
    // SAFETY: there is room for eight more than all, and every sample read is in the buffer: an
    // edge's ends are `FIRST` to `LAST` along each axis. What the last eight of a run make too many of is
    // written over by the next.
    unsafe {
        for z in FIRST..=LAST {
            let [x, y, z] = v.runs(z);
            to.along::<0>(x);
            to.along::<1>(y);
            to.along::<2>(z);
        }
        out.positions.set_len(total);
        out.normals.set_len(total);
        out.weights[0].set_len(total);
        out.weights[1].set_len(total);
    }
    out.bounds = ([least(to.lo[0]), least(to.lo[1]), least(to.lo[2])], [most(to.hi[0]), most(to.hi[1]), most(to.hi[2])]);
}

#[target_feature(enable = "avx2")]
fn least(v: __m256) -> f32 {
    lanes(v).into_iter().fold(f32::INFINITY, f32::min)
}

#[target_feature(enable = "avx2")]
fn most(v: __m256) -> f32 {
    lanes(v).into_iter().fold(f32::NEG_INFINITY, f32::max)
}

#[target_feature(enable = "avx2")]
fn lanes(v: __m256) -> [f32; 8] {
    let mut out = [0.0; 8];
    // SAFETY: eight numbers of room.
    unsafe { _mm256_storeu_ps(out.as_mut_ptr(), v) };
    out
}

/// Where everything is read and written, and what is gathered on the way.
struct To {
    samples: *const i32,
    edges: *const u32,
    uses: *const u8,
    positions: *mut f32,
    /// The normals of the mesh.
    shown: *mut __m256i,
    weights: [*mut __m256i; 2],
    normals: *mut f32,
    light: i8,
    lo: [__m256; 3],
    hi: [__m256; 3],
}

/// Where samples `x + N y + N² z` are. All in floats, which have them exactly; half a sample on,
/// so that a whole number of rows isn't rounded under itself.
#[inline]
#[target_feature(enable = "avx2")]
fn place(at: __m256i) -> [__m256; 3] {
    let (n, per, half) = (_mm256_set1_ps(N as f32), _mm256_set1_ps(1.0 / N as f32), _mm256_set1_ps(0.5));
    let rows_of = |v: __m256| _mm256_floor_ps(_mm256_mul_ps(_mm256_add_ps(v, half), per));
    let at = _mm256_cvtepi32_ps(at);
    let row = rows_of(at);
    let z = rows_of(row);
    [_mm256_sub_ps(at, _mm256_mul_ps(row, n)), _mm256_sub_ps(row, _mm256_mul_ps(z, n)), z]
}

/// The density in the lower half of each lane, as a number.
#[inline]
#[target_feature(enable = "avx2")]
fn density(v: __m256i) -> __m256 {
    _mm256_cvtepi32_ps(_mm256_and_si256(v, _mm256_set1_epi32(255)))
}

/// The same of the upper half.
#[inline]
#[target_feature(enable = "avx2")]
fn upper(v: __m256i) -> __m256 {
    density(_mm256_srli_epi32::<16>(v))
}

impl To {
    /// The sample `by` on from each edge's first, and the one after it along x.
    #[inline]
    #[target_feature(enable = "avx2")]
    unsafe fn at(&self, edge: __m256i, by: i32) -> __m256i {
        // SAFETY: as `along` asks.
        unsafe { _mm256_i32gather_epi32::<2>(self.samples, _mm256_add_epi32(edge, _mm256_set1_epi32(by))) }
    }

    /// The density gradient (twice over) at both ends of edges along `AXIS`, whose densities
    /// are `a` and `b`: central differences.
    #[inline]
    #[target_feature(enable = "avx2")]
    unsafe fn gradients<const AXIS: usize>(&self, edge: __m256i, a: __m256, b: __m256) -> [[__m256; 3]; 2] {
        let sub = |a, b| _mm256_sub_ps(a, b);
        // SAFETY: as `along` asks.
        unsafe {
            if AXIS == 0 {
                let (before, after) = (self.at(edge, -1), self.at(edge, 1));
                let (north, south) = (self.at(edge, ROW), self.at(edge, -ROW));
                let (up, down) = (self.at(edge, PLANE), self.at(edge, -PLANE));
                return [
                    [sub(b, density(before)), sub(density(north), density(south)), sub(density(up), density(down))],
                    [sub(upper(after), a), sub(upper(north), upper(south)), sub(upper(up), upper(down))],
                ];
            }
            let (on, side) = if AXIS == 1 { (ROW, PLANE) } else { (PLANE, ROW) };
            let end = |at: i32, along: __m256| {
                let x = sub(density(self.at(edge, at + 1)), density(self.at(edge, at - 1)));
                let side = sub(density(self.at(edge, at + side)), density(self.at(edge, at - side)));
                if AXIS == 1 { [x, along, side] } else { [x, side, along] }
            };
            [end(0, sub(b, density(self.at(edge, -on)))), end(on, sub(density(self.at(edge, 2 * on)), a))]
        }
    }

    /// The vertices of a run, on edges along `AXIS`.
    ///
    /// # Safety
    /// The pointers have eight more places than there are vertices, and the samples round every
    /// edge are in the buffer.
    #[target_feature(enable = "avx2")]
    unsafe fn along<const AXIS: usize>(&mut self, run: Range<usize>) {
        let ones = _mm256_set1_epi32(255);
        let mut v = run.start;
        while v < run.end {
            // SAFETY: as asked of the caller, here and below.
            let edge = unsafe { _mm256_loadu_si256(self.edges.add(v).cast()) };
            let left = _mm256_cmpgt_epi32(_mm256_set1_epi32((run.end - v).min(8) as i32), _mm256_setr_epi32(0, 1, 2, 3, 4, 5, 6, 7));
            // The first one again past the last: those are along another axis.
            let edge = _mm256_blendv_epi8(_mm256_broadcastd_epi32(_mm256_castsi256_si128(edge)), edge, left);
            let real = _mm256_castsi256_ps(left);
            let (first, second) = unsafe {
                let first = self.at(edge, 0);
                (first, match AXIS {
                    0 => _mm256_srli_epi32::<16>(first),
                    1 => self.at(edge, ROW),
                    _ => self.at(edge, PLANE),
                })
            };
            let (a, b) = (density(first), density(second));
            let t = _mm256_div_ps(_mm256_sub_ps(_mm256_set1_ps(CROSSING), a), _mm256_sub_ps(b, a));

            let mut p = place(edge);
            p[AXIS] = _mm256_add_ps(p[AXIS], t);
            for (k, p) in p.iter().enumerate() {
                self.lo[k] = _mm256_min_ps(self.lo[k], _mm256_blendv_ps(self.lo[k], *p, real));
                self.hi[k] = _mm256_max_ps(self.hi[k], _mm256_blendv_ps(self.hi[k], *p, real));
            }

            // The solid end's material.
            let first_solid = _mm256_cmpgt_epi32(_mm256_and_si256(first, ones), _mm256_set1_epi32(ISO as i32));
            let id = _mm256_and_si256(_mm256_srli_epi32::<8>(_mm256_blendv_epi8(second, first, first_solid)), ones);
            let stone = _mm256_set1_epi32(Material::Stone as i32);
            let id = _mm256_blendv_epi8(id, stone, _mm256_cmpgt_epi32(id, _mm256_set1_epi32(Material::Moss as i32)));
            // A byte of ones at its channel, id - 1; shifts of 32 and more, or below 0, leave none.
            let bits = _mm256_slli_epi32::<3>(id);
            let weight = |off: i32| _mm256_sllv_epi32(ones, _mm256_sub_epi32(bits, _mm256_set1_epi32(off)));
            let weights = [weight(8), weight(40)];

            let uses = unsafe { self.uses.add(v).cast::<u64>().read_unaligned() };
            let [ga, gb] = unsafe { self.gradients::<AXIS>(edge, a, b) };
            let (half, rest) = (_mm256_set1_ps(0.5), _mm256_sub_ps(_mm256_set1_ps(1.0), t));
            let sign = _mm256_set1_ps(-0.0);
            let mut n = [ga[0]; 3];
            for k in 0..3 {
                let (a, b) = (_mm256_mul_ps(ga[k], half), _mm256_mul_ps(gb[k], half));
                n[k] = _mm256_xor_ps(sign, _mm256_add_ps(_mm256_mul_ps(a, rest), _mm256_mul_ps(b, t)));
            }
            let square = _mm256_add_ps(_mm256_add_ps(_mm256_mul_ps(n[0], n[0]), _mm256_mul_ps(n[1], n[1])), _mm256_mul_ps(n[2], n[2]));
            let short = _mm256_div_ps(_mm256_set1_ps(1.0), _mm256_sqrt_ps(square));
            let none = _mm256_cmp_ps::<_CMP_EQ_OQ>(square, _mm256_setzero_ps());
            for (k, n) in n.iter_mut().enumerate() {
                // No gradient: along the edge, toward the empty end.
                let toward = if k == AXIS { _mm256_blendv_ps(_mm256_set1_ps(-1.0), _mm256_set1_ps(1.0), _mm256_castsi256_ps(first_solid)) } else { _mm256_setzero_ps() };
                *n = _mm256_blendv_ps(_mm256_mul_ps(*n, short), toward, none);
            }
            if uses & u64::from_ne_bytes([OWN; 8]) != 0 {
                unsafe { fours(self.normals.add(4 * v), n) };
            }
            let face = _mm256_set1_epi32(FACE as i32);
            let face = _mm256_cmpeq_epi32(_mm256_and_si256(_mm256_cvtepu8_epi32(_mm_set_epi64x(0, uses as i64)), face), face);
            let light = _mm256_blendv_epi8(_mm256_set1_epi32(self.light as i32), _mm256_set1_epi32(-self.light as i32), face);
            let shown = pack(n, light);

            unsafe {
                threes(self.positions.add(3 * v), p);
                _mm256_storeu_si256(self.shown.byte_add(4 * v), shown);
                _mm256_storeu_si256(self.weights[0].byte_add(4 * v), weights[0]);
                _mm256_storeu_si256(self.weights[1].byte_add(4 * v), weights[1]);
            }
            v += 8;
        }
    }
}

/// Normals as signed bytes, with the light: [`packed::smooth`](crate::packed::smooth).
#[inline]
#[target_feature(enable = "avx2")]
fn pack(n: [__m256; 3], light: __m256i) -> __m256i {
    // (Not `n.map`: the closure's call isn't compiled for AVX2, and goes through memory.)
    let byte = |v: __m256| {
        let one = _mm256_set1_ps(1.0);
        let v = _mm256_min_ps(_mm256_max_ps(v, _mm256_sub_ps(_mm256_setzero_ps(), one)), one);
        let v = _mm256_mul_ps(v, _mm256_set1_ps(127.0));
        // Rounds as `f32::round`, halves away from zero: the largest number under a half is
        // added, for a half would take what is just under one over.
        let half = _mm256_or_ps(_mm256_and_ps(v, _mm256_set1_ps(-0.0)), _mm256_set1_ps(0.49999997));
        _mm256_and_si256(_mm256_cvttps_epi32(_mm256_add_ps(v, half)), _mm256_set1_epi32(255))
    };
    let (x, y, z) = (byte(n[0]), byte(n[1]), byte(n[2]));
    let xy = _mm256_or_si256(x, _mm256_slli_epi32::<8>(y));
    _mm256_or_si256(xy, _mm256_or_si256(_mm256_slli_epi32::<16>(z), _mm256_slli_epi32::<24>(light)))
}

/// Eight points, x y z each, one after another.
#[inline]
#[target_feature(enable = "avx2")]
unsafe fn threes(to: *mut f32, [x, y, z]: [__m256; 3]) {
    let xy = _mm256_shuffle_ps::<0b10_00_10_00>(x, y);
    let yz = _mm256_shuffle_ps::<0b11_01_11_01>(y, z);
    let zx = _mm256_shuffle_ps::<0b11_01_10_00>(z, x);
    let a = _mm256_shuffle_ps::<0b10_00_10_00>(xy, zx);
    let b = _mm256_shuffle_ps::<0b11_01_10_00>(yz, xy);
    let c = _mm256_shuffle_ps::<0b11_01_11_01>(zx, yz);
    // SAFETY: the caller has 24 numbers of room.
    unsafe {
        _mm256_storeu_ps(to, _mm256_permute2f128_ps::<0x20>(a, b));
        _mm256_storeu_ps(to.add(8), _mm256_permute2f128_ps::<0x30>(c, a));
        _mm256_storeu_ps(to.add(16), _mm256_permute2f128_ps::<0x31>(b, c));
    }
}

/// Eight vectors, x y z 0 each, one after another.
#[inline]
#[target_feature(enable = "avx2")]
unsafe fn fours(to: *mut f32, [x, y, z]: [__m256; 3]) {
    let zero = _mm256_setzero_ps();
    let (xy, xy_) = (_mm256_unpacklo_ps(x, y), _mm256_unpackhi_ps(x, y));
    let (z0, z0_) = (_mm256_unpacklo_ps(z, zero), _mm256_unpackhi_ps(z, zero));
    let [a, b, c, d] = [_mm256_shuffle_ps::<0b01_00_01_00>(xy, z0), _mm256_shuffle_ps::<0b11_10_11_10>(xy, z0), _mm256_shuffle_ps::<0b01_00_01_00>(xy_, z0_), _mm256_shuffle_ps::<0b11_10_11_10>(xy_, z0_)];
    // SAFETY: the caller has 32 numbers of room.
    unsafe {
        _mm256_storeu_ps(to, _mm256_permute2f128_ps::<0x20>(a, b));
        _mm256_storeu_ps(to.add(8), _mm256_permute2f128_ps::<0x20>(c, d));
        _mm256_storeu_ps(to.add(16), _mm256_permute2f128_ps::<0x31>(a, b));
        _mm256_storeu_ps(to.add(24), _mm256_permute2f128_ps::<0x31>(c, d));
    }
}
