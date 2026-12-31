//! A layer's curve: from its noise to a share of its height, through a few points.
//!
//! Between the points runs a monotone cubic (Fritsch–Carlson), before the first and after the last
//! it is flat: it never passes its points, so a layer never adds more than its height. [`Curve`]
//! is the points, always ones that will do; [`Cubic`] is what is worked out from them once and
//! read by columns, one or eight at a time.

use bevy_math::Vec2;

use crate::lanes::Lanes;

/// The most points: one more than the pieces between them, which a table of 8 holds.
const MOST: usize = 9;
/// The least a point's noise value is over the one before.
const APART: f32 = 0.01;

/// Points `[noise, share of the height]`, both -1 to 1, the noise rising: none (the noise as it
/// is), or 2 to 9.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Curve {
    points: Vec<Vec2>,
}

impl Curve {
    /// What a curve may be, for the file's comments and for messages.
    pub const TAKES: &str = "[] or 2 to 9 points [noise, share], both -1 to 1, the noise rising by 0.01 at least";

    /// The curve through `points`; else what was expected.
    pub fn new(points: &[Vec2]) -> Result<Curve, String> {
        let within = |p: &Vec2| (-1.0..=1.0).contains(&p.x) && (-1.0..=1.0).contains(&p.y);
        // (A hair under: 0.21 − 0.2 is under 0.01 as `f32`.)
        let rises = points.windows(2).all(|p| p[1].x - p[0].x >= APART - 1e-6);
        let many = points.is_empty() || (2..=MOST).contains(&points.len());
        if many && rises && points.iter().all(within) { Ok(Curve { points: points.to_vec() }) } else { Err(format!("expected {}", Self::TAKES)) }
    }

    pub fn points(&self) -> &[Vec2] {
        &self.points
    }

    pub fn is_empty(&self) -> bool {
        self.points.is_empty()
    }

    /// The share at the noise value `x`; `x` itself without points.
    pub fn value(&self, x: f32) -> f32 {
        self.cubic().map_or(x, |c| c.at(x))
    }

    /// Reads `x, y; x, y`, the file's list of pairs; nothing is no curve.
    pub(crate) fn read(text: &str) -> Result<Curve, String> {
        let point = |t: &str| {
            let (x, y) = t.split_once(',')?;
            Some(Vec2::new(x.trim().parse().ok()?, y.trim().parse().ok()?))
        };
        let text = text.trim();
        let points = if text.is_empty() { Some(Vec::new()) } else { text.split(';').map(point).collect::<Option<Vec<_>>>() };
        Curve::new(&points.ok_or_else(|| format!("expected {}", Self::TAKES))?)
    }

    /// As [`Self::read`] takes it.
    pub(crate) fn write(&self) -> String {
        self.points.iter().map(|p| format!("{}, {}", p.x, p.y)).collect::<Vec<_>>().join("; ")
    }

    /// The pieces' coefficients; `None` without points.
    pub(super) fn cubic(&self) -> Option<Cubic> {
        let p = &self.points;
        if p.is_empty() {
            return None;
        }
        let pieces = p.len() - 1;
        let secant: Vec<f32> = p.windows(2).map(|p| (p[1].y - p[0].y) / (p[1].x - p[0].x)).collect();
        // Fritsch–Carlson: the mean of the secants beside a point, level where they turn, and
        // pulled in where a piece would overshoot.
        let mut slope: Vec<f32> = (0..p.len())
            .map(|k| {
                let (a, b) = (secant[k.saturating_sub(1)], secant[k.min(pieces - 1)]);
                if a * b > 0.0 { (a + b) / 2.0 } else if k == 0 || k == pieces { secant[k.min(pieces - 1)] } else { 0.0 }
            })
            .collect();
        for (k, &d) in secant.iter().enumerate() {
            if d == 0.0 {
                (slope[k], slope[k + 1]) = (0.0, 0.0);
                continue;
            }
            let (a, b) = (slope[k] / d, slope[k + 1] / d);
            if a * a + b * b > 9.0 {
                let t = 3.0 / (a * a + b * b).sqrt();
                (slope[k], slope[k + 1]) = (t * a * d, t * b * d);
            }
        }
        let zero = [0.0; 8];
        let mut c = Cubic { ends: [p[0].x, p[pieces].x], knots: [f32::INFINITY; 8], from: zero, a: zero, b: zero, c: zero, d: zero, lo: zero, hi: zero };
        for k in 0..pieces {
            let (h, d) = (p[k + 1].x - p[k].x, secant[k]);
            if k > 0 {
                c.knots[k - 1] = p[k].x;
            }
            (c.from[k], c.a[k], c.b[k]) = (p[k].x, p[k].y, slope[k]);
            c.c[k] = (3.0 * d - 2.0 * slope[k] - slope[k + 1]) / h;
            c.d[k] = (slope[k] + slope[k + 1] - 2.0 * d) / (h * h);
            (c.lo[k], c.hi[k]) = (p[k].y.min(p[k + 1].y), p[k].y.max(p[k + 1].y));
        }
        Some(c)
    }
}

/// A [`Curve`] with points, piece by piece.
#[derive(Clone, Copy, Debug)]
pub(super) struct Cubic {
    /// The first and last noise value.
    ends: [f32; 2],
    /// Where the second piece begins, the third, and so on; the rest infinite.
    knots: [f32; 8],
    /// Where each piece begins, and its `a + b t + c t² + d t³` from there.
    from: [f32; 8],
    a: [f32; 8],
    b: [f32; 8],
    c: [f32; 8],
    d: [f32; 8],
    /// The lower and higher of its two points: rounding doesn't pass them either.
    lo: [f32; 8],
    hi: [f32; 8],
}

impl Cubic {
    /// The share at the noise values `x`. (Plain products and sums, not `near_mul_add`: one
    /// column and eight give the same bits.)
    #[inline(always)]
    pub(super) fn at<V: Lanes>(&self, x: V) -> V {
        let x = x.max(V::all(self.ends[0])).min(V::all(self.ends[1]));
        // The piece: how many knots are passed.
        let mut passed = V::all(0.0);
        for knot in self.knots {
            passed = passed + V::pick(V::all(knot).le(x), V::all(1.0), V::all(0.0));
        }
        let i = passed.whole();
        let t = x - V::look(&self.from, i);
        let y = V::look(&self.a, i) + t * (V::look(&self.b, i) + t * (V::look(&self.c, i) + t * V::look(&self.d, i)));
        y.max(V::look(&self.lo, i)).min(V::look(&self.hi, i))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lanes::Eight;

    fn curve(points: &[(f32, f32)]) -> Curve {
        Curve::new(&points.iter().map(|p| Vec2::from(*p)).collect::<Vec<_>>()).unwrap()
    }

    /// Curves with turns, level stretches, steps as steep as they come, and every count of points.
    fn curves() -> Vec<Curve> {
        let mut all = vec![
            curve(&[(-1.0, -1.0), (1.0, 1.0)]),
            curve(&[(-1.0, 0.0), (-0.1, 0.1), (0.0, 0.35), (0.3, 0.4), (0.35, 0.8), (1.0, 1.0)]),
            curve(&[(-0.5, 1.0), (0.0, -1.0), (0.01, 1.0), (0.02, -1.0), (0.6, -0.2)]),
            curve(&[(0.2, 0.0), (0.4, 0.0), (0.41, 0.9), (0.9, 0.9)]),
        ];
        let mut rng = 0x9e37_79b9u32;
        let mut next = |n: u32| {
            rng ^= rng << 13;
            rng ^= rng >> 17;
            rng ^= rng << 5;
            rng % n
        };
        for i in 0..200 {
            let mut x = -1.0;
            let points: Vec<(f32, f32)> = (0..2 + i % 8)
                .map(|_| {
                    let point = (x, next(2001) as f32 / 1000.0 - 1.0);
                    x += 0.01 + next(200) as f32 / 1000.0;
                    point
                })
                .collect();
            all.push(curve(&points));
        }
        all
    }

    #[test]
    fn a_curve_passes_its_points_and_never_beyond_them() {
        for c in curves() {
            let p = c.points();
            for point in p {
                assert!((c.value(point.x) - point.y).abs() < 1e-4, "{} at {}, {p:?}", c.value(point.x), point.x);
            }
            assert_eq!((c.value(-5.0), c.value(5.0)), (c.value(p[0].x), c.value(p[p.len() - 1].x)), "{p:?}");
            for w in p.windows(2) {
                let (lo, hi) = (w[0].y.min(w[1].y), w[0].y.max(w[1].y));
                let mut last = w[0].y;
                for i in 0..=500 {
                    let x = w[0].x + (w[1].x - w[0].x) * i as f32 / 500.0;
                    let y = c.value(x);
                    assert!((lo - 1e-4..=hi + 1e-4).contains(&y), "{y} at {x} leaves {lo}..{hi}, {p:?}");
                    assert!((y - last) * (w[1].y - w[0].y).signum() > -1e-4, "turns at {x}: {last} then {y}, {p:?}");
                    last = y;
                }
            }
        }
    }

    #[test]
    fn a_curve_is_the_same_eight_at_a_time() {
        for c in curves() {
            let cubic = c.cubic().unwrap();
            let knots = c.points().iter().map(|p| p.x);
            let xs: Vec<f32> = knots.chain((0..64).map(|i| i as f32 / 25.0 - 1.3)).collect();
            for chunk in xs.chunks(8) {
                let x = Eight::from_fn(|i| chunk[i % chunk.len()]);
                let eight = cubic.at(x);
                for i in 0..8 {
                    assert_eq!(eight.0[i].to_bits(), cubic.at(x.0[i]).to_bits(), "at {}, {:?}", x.0[i], c.points());
                }
            }
        }
    }

    #[test]
    fn a_curve_is_read_as_it_is_written_and_bad_ones_are_refused() {
        for c in curves().into_iter().chain([Curve::default()]) {
            assert_eq!(Curve::read(&c.write()), Ok(c));
        }
        assert_eq!(Curve::read("0.2, 0; 0.21, 1"), Ok(curve(&[(0.2, 0.0), (0.21, 1.0)])));
        let ten: Vec<String> = (0..10).map(|i| format!("{}, 0", i as f32 / 10.0)).collect();
        for bad in ["1, 2", "0, 0", "0, 0; 0, 1", "0.5, 0; 0, 1", "0, 0; 0.005, 1", "0, 0; 2, 1", "0, 0; 1, -1.5", "0, 0; 1", "0, 0; 1, 1;", "a, b; 1, 1", "0, 0; NaN, 1", &ten.join("; ")] {
            let said = Curve::read(bad).unwrap_err();
            assert!(said.contains("2 to 9 points"), "{bad:?} gave {said}");
        }
    }
}
