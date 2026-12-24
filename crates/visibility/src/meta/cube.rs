//! What is in sight by one walk through the chunks, near to far, with a cube of bits round
//! the eye: a bit is the line through its middle, lit until it meets rock.
//!
//! The same answer as [`fan`](super::fan) gives with a line for each bit, but together: a
//! block of air costs nothing, a block of rock puts out all its bits at once, and only a
//! block with some of each that a lit line passes is looked into.

use bevy_math::prelude::*;

/// Bits a side of a face, at most.
pub const MOST: usize = 64;

/// The lines still running, by face (-x, +x, -y, ...) and row.
pub struct Cube {
    lit: [[u64; MOST]; 6],
    /// Bits a side of a face.
    side: usize,
    /// Boxes held against it, to know what a walk does.
    pub tests: usize,
    /// Where in its bit each line runs, a part of a bit off the middle.
    off: Vec2,
}

impl Cube {
    pub fn new(side: usize, off: Vec2) -> Cube {
        let row = u64::MAX >> (MOST - side);
        Cube { lit: std::array::from_fn(|_| std::array::from_fn(|r| if r < side { row } else { 0 })), side, tests: 0, off }
    }

    /// Leaves only face `face` lit: a part of the sphere a pass.
    pub fn only(&mut self, face: usize) {
        (0..6).filter(|f| *f != face).for_each(|f| self.lit[f] = [0; MOST]);
    }

    pub fn dark(&self) -> bool {
        self.lit.iter().flatten().all(|r| *r == 0)
    }

    /// Whether a lit line passes the box `lo..hi` (from the eye), and with `put_out`, no
    /// lit line goes on from it.
    pub fn meets(&mut self, lo: Vec3, hi: Vec3, put_out: bool) -> bool {
        if lo.cmple(Vec3::ZERO).all() && hi.cmpge(Vec3::ZERO).all() {
            let any = !self.dark();
            if put_out {
                self.lit = [[0; MOST]; 6];
            }
            return any;
        }
        let mut any = false;
        self.rows(lo, hi, |lit, mask, _, _| {
            any |= *lit & mask != 0;
            if put_out {
                *lit &= !mask;
            }
            any && !put_out
        });
        any
    }

    /// Gives each lit line that passes the box its way (1 along its face's axis), and puts out
    /// those for which `stops` says so.
    pub fn each_line(&mut self, lo: Vec3, hi: Vec3, mut stops: impl FnMut(Vec3) -> bool) {
        let (off, scale) = (self.off, 2.0 / self.side as f32);
        let mut row_of = |lit: &mut u64, mask: u64, face: usize, row: usize| {
            let mut left = *lit & mask;
            while left != 0 {
                let bit = left.trailing_zeros();
                left &= left - 1;
                let axis = face / 2;
                let mut d = Vec3::ZERO;
                d[axis] = if face % 2 == 0 { -1.0 } else { 1.0 };
                d[(axis + 1) % 3] = (bit as f32 + 0.5 + off.x) * scale - 1.0;
                d[(axis + 2) % 3] = (row as f32 + 0.5 + off.y) * scale - 1.0;
                if stops(d) {
                    *lit &= !(1 << bit);
                }
            }
            false
        };
        if lo.cmple(Vec3::ZERO).all() && hi.cmpge(Vec3::ZERO).all() {
            for face in 0..6 {
                for row in 0..self.side {
                    row_of(&mut self.lit[face][row], u64::MAX, face, row);
                }
            }
        } else {
            self.rows(lo, hi, row_of);
        }
    }

    /// Goes through the rows with lit bits that the box shows in, with a mask of its lines,
    /// the face and the row, until `each` says it is enough. The eye isn't in the box.
    fn rows(&mut self, lo: Vec3, hi: Vec3, mut each: impl FnMut(&mut u64, u64, usize, usize) -> bool) {
        self.tests += 1;
        for axis in 0..3 {
            let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
            for (f, far, near) in [(axis * 2, -lo[axis], -hi[axis]), (axis * 2 + 1, hi[axis], lo[axis])] {
                if far <= 0.0 {
                    continue;
                }
                let near = near.max(1e-6);
                // The rows it may show in: `v / t` for depths `near..far`.
                let least = |a: f32| if a < 0.0 { a / near } else { a / far };
                let most = |a: f32| if a > 0.0 { a / near } else { a / far };
                let (r0, r1) = (self.first(least(lo[v]), self.off.y), self.last(most(hi[v]), self.off.y));
                if r0 > r1 || most(hi[u]) < -1.0 || least(lo[u]) > 1.0 {
                    continue;
                }
                for r in r0..=r1 {
                    if self.lit[f][r as usize] == 0 {
                        continue;
                    }
                    // The depths this row's lines are in the box's range along `v`.
                    let s = (r as f32 + 0.5 + self.off.y) * (2.0 / self.side as f32) - 1.0;
                    let (mut a, mut b) = (near, far);
                    if s.abs() > 1e-9 {
                        let (p, q) = (lo[v] / s, hi[v] / s);
                        (a, b) = (a.max(p.min(q)), b.min(p.max(q)));
                    } else if lo[v] > 0.0 || hi[v] < 0.0 {
                        continue;
                    }
                    if a > b {
                        continue;
                    }
                    let (c0, c1) = (self.first((lo[u] / a).min(lo[u] / b), self.off.x), self.last((hi[u] / a).max(hi[u] / b), self.off.x));
                    if c0 > c1 {
                        continue;
                    }
                    let mask = (u64::MAX >> (63 - (c1 - c0))) << c0;
                    if each(&mut self.lit[f][r as usize], mask, f, r as usize) {
                        return;
                    }
                }
            }
        }
    }

    /// The first bit whose line is at `s` (-1..1) or past it; the last before.
    fn first(&self, s: f32, off: f32) -> i32 {
        (((s + 1.0) * (self.side as f32 / 2.0) - 0.5 - off).ceil()).max(0.0) as i32
    }

    fn last(&self, s: f32, off: f32) -> i32 {
        (((s + 1.0) * (self.side as f32 / 2.0) - 0.5 - off).floor()).min(self.side as f32 - 1.0) as i32
    }

    /// The way of a bit's line, for tests.
    #[cfg(test)]
    pub(super) fn way(&self, face: usize, row: usize, bit: usize) -> Vec3 {
        let at = |i: usize, off: f32| (i as f32 + 0.5 + off) * (2.0 / self.side as f32) - 1.0;
        let axis = face / 2;
        let mut d = Vec3::ZERO;
        d[axis] = if face % 2 == 0 { -1.0 } else { 1.0 };
        (d[(axis + 1) % 3], d[(axis + 2) % 3]) = (at(bit, self.off.x), at(row, self.off.y));
        d
    }

    #[cfg(test)]
    pub(super) fn is_lit(&self, face: usize, row: usize, bit: usize) -> bool {
        self.lit[face][row] >> bit & 1 != 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A box puts out just the bits whose lines pass it.
    #[test]
    fn a_box_puts_out_its_lines() {
        let mut s = 7u32;
        let mut next = || {
            s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (s >> 8) as f32 / (1 << 24) as f32
        };
        for i in 0..300 {
            let lo = Vec3::new(next(), next(), next()) * 40.0 - 20.0;
            let hi = lo + Vec3::new(next(), next(), next()) * if i % 2 == 0 { 3.0 } else { 25.0 } + 0.1;
            let side = [16, 32, 64][i % 3];
            let mut cube = Cube::new(side, Vec2::new(next() - 0.5, next() - 0.5) * 0.9);
            cube.meets(lo, hi, true);
            for f in 0..6 {
                for r in 0..side {
                    for b in 0..side {
                        let inverse = cube.way(f, r, b).recip();
                        let (p, q) = (lo * inverse, hi * inverse);
                        let (near, far) = (p.min(q).max_element().max(0.0), p.max(q).min_element());
                        // One that only grazes may go either way.
                        if (far - near).abs() > 1e-3 {
                            assert_eq!(cube.is_lit(f, r, b), near > far, "{lo} {hi}: {f} {r} {b}");
                        }
                    }
                }
            }
        }
    }
}
