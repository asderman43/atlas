//! Convex polygons of few corners, and what one leaves of another. They live on the stack: a
//! chunk's patches make some ten thousand.

use std::ops::Deref;

use bevy_math::Vec2;

/// Polygons smaller than this (in fine cells²) are dropped: slivers where
/// the two contours nearly meet.
const MIN_AREA: f32 = 1e-6;

/// More corners than any here has: a cell's solid part has at most 6, a cut makes at most one
/// more, and a coarse cell's is cut by four others' 6 sides.
const MOST: usize = 32;

/// A convex polygon, counter-clockwise in `(u, v)`.
#[derive(Clone, Copy, Debug)]
pub struct Polygon {
    corners: [Vec2; MOST],
    len: usize,
}

impl Polygon {
    pub(super) const NONE: Polygon = Polygon { corners: [Vec2::ZERO; MOST], len: 0 };

    pub(super) fn clear(&mut self) {
        self.len = 0;
    }

    pub(super) fn push(&mut self, p: Vec2) {
        self.corners[self.len] = p;
        self.len += 1;
    }

    /// Makes it another one. (Only the corners there are: copied whole, it would wait for each
    /// of those just written.)
    pub(super) fn set(&mut self, other: &Polygon) {
        self.len = other.len;
        for (to, from) in self.corners.iter_mut().zip(other.iter()) {
            *to = *from;
        }
    }
}

impl Deref for Polygon {
    type Target = [Vec2];

    fn deref(&self) -> &[Vec2] {
        &self.corners[..self.len]
    }
}

/// Convex polygon `piece` minus convex polygon `cutter` (both
/// counter-clockwise), as convex polygons given to `out`: what lies outside each of the
/// cutter's edges in turn, the rest going on to the next edge.
pub(super) fn subtract(piece: &Polygon, cutter: &[Vec2], mut out: impl FnMut(&Polygon)) {
    // What is left yet, room for what a cut leaves of it, and what the cut takes off.
    let (mut rest, mut left, mut right) = (Polygon::NONE, Polygon::NONE, Polygon::NONE);
    rest.set(piece);
    for k in 0..cutter.len() {
        let (a, b) = (cutter[k], cutter[if k + 1 == cutter.len() { 0 } else { k + 1 }]);
        let cut = split(&mut rest, a, b, &mut left, &mut right);
        if area(&right) > MIN_AREA {
            out(&right);
        }
        if cut {
            std::mem::swap(&mut rest, &mut left);
        }
        // (The first time it may have been too small already.)
        if (cut || k == 0) && area(&rest) <= MIN_AREA {
            return;
        }
    }
    // `rest` is inside the cutter: gone.
}

/// The parts of `poly` left of the line `a → b`, and right of it (Sutherland–Hodgman, one
/// edge). If nothing lies right of it that is false, and `left` isn't made: it is all of it.
#[inline]
fn split(poly: &mut Polygon, a: Vec2, b: Vec2, left: &mut Polygon, right: &mut Polygon) -> bool {
    let n = poly.len;
    let edge = b - a;
    let mut sides = [0.0f32; MOST];
    let (mut least, mut most) = (f32::INFINITY, f32::NEG_INFINITY);
    for (s, p) in sides[..n].iter_mut().zip(&poly.corners[..n]) {
        *s = edge.perp_dot(p - a);
        (least, most) = (least.min(*s), most.max(*s));
    }
    left.len = 0;
    right.len = 0;
    // Most often it lies all on one side.
    if least > 0.0 {
        return false;
    }
    if most < 0.0 {
        right.set(poly);
        return true;
    }
    // Round it: each corner and each crossing is put where the next one goes, and counted only
    // if it is on that side, so that there is nothing to guess.
    sides[n] = sides[0];
    poly.corners[n] = poly.corners[0];
    // (How many there are is kept here meanwhile: in the polygons, each would wait for the last.)
    let (mut l, mut r) = (0, 0);
    for k in 0..n {
        let (p, q, sp, sq) = (poly.corners[k], poly.corners[k + 1], sides[k], sides[k + 1]);
        // (The same for both sides: the signs of `sp` and `sq` cancel.)
        let crossing = p + (q - p) * (sp / (sp - sq));
        left.corners[l % MOST] = p;
        l += (sp >= 0.0) as usize;
        left.corners[l % MOST] = crossing;
        l += ((sp >= 0.0) != (sq >= 0.0)) as usize;
        right.corners[r % MOST] = p;
        r += (sp <= 0.0) as usize;
        right.corners[r % MOST] = crossing;
        r += ((sp <= 0.0) != (sq <= 0.0)) as usize;
    }
    (left.len, right.len) = (l, r);
    least < 0.0
}

/// A polygon's area (counter-clockwise: positive).
pub(super) fn area(poly: &[Vec2]) -> f32 {
    let (Some(&last), 3..) = (poly.last(), poly.len()) else { return 0.0 };
    // (In the order of the corners: another would round another way.)
    let sum: f32 = poly.windows(2).map(|p| p[0].perp_dot(p[1])).sum();
    (sum + last.perp_dot(poly[0])) * 0.5
}
