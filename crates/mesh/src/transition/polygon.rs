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

    pub(super) fn push(&mut self, p: Vec2) {
        self.corners[self.len] = p;
        self.len += 1;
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
pub(super) fn subtract(piece: Polygon, cutter: &[Vec2], mut out: impl FnMut(Polygon)) {
    let mut rest = piece;
    for k in 0..cutter.len() {
        let (a, b) = (cutter[k], cutter[(k + 1) % cutter.len()]);
        let (inside, outside) = split(&rest, a, b);
        if area(&outside) > MIN_AREA {
            out(outside);
        }
        rest = inside;
        if area(&rest) <= MIN_AREA {
            return;
        }
    }
    // `rest` is inside the cutter: gone.
}

/// The parts of convex `poly` left of the line `a → b`, and right of it
/// (Sutherland–Hodgman, one edge).
fn split(poly: &Polygon, a: Vec2, b: Vec2) -> (Polygon, Polygon) {
    let mut sides = [0.0; MOST];
    for (s, p) in sides.iter_mut().zip(poly.iter()) {
        *s = (b - a).perp_dot(p - a);
    }
    let sides = &sides[..poly.len];
    // All on one side, corners on the line in both.
    if sides.iter().all(|s| *s > 0.0) {
        return (*poly, Polygon::NONE);
    }
    if sides.iter().all(|s| *s < 0.0) {
        return (Polygon::NONE, *poly);
    }
    let (mut left, mut right) = (Polygon::NONE, Polygon::NONE);
    for k in 0..poly.len {
        let next = if k + 1 == poly.len { 0 } else { k + 1 };
        let (p, q, sp, sq) = (poly.corners[k], poly.corners[next], sides[k], sides[next]);
        // (The same for both parts: the signs of `sp` and `sq` cancel.)
        let crossing = || p + (q - p) * (sp / (sp - sq));
        if sp >= 0.0 {
            left.push(p);
        }
        if (sp >= 0.0) != (sq >= 0.0) {
            left.push(crossing());
        }
        if sp <= 0.0 {
            right.push(p);
        }
        if (sp <= 0.0) != (sq <= 0.0) {
            right.push(crossing());
        }
    }
    (left, right)
}

/// A polygon's area (counter-clockwise: positive).
pub(super) fn area(poly: &[Vec2]) -> f32 {
    if poly.len() < 3 {
        return 0.0;
    }
    (0..poly.len()).map(|k| poly[k].perp_dot(poly[(k + 1) % poly.len()])).sum::<f32>() * 0.5
}
