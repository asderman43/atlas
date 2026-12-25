//! What stands on a chunk's ground (trees, grass), as heights: a line that passes through
//! it sees the chunk, and goes on. Over a ridge a tree shows whose ground doesn't.

use bevy_math::prelude::*;

use crate::CELLS;

/// Tiles a side.
const N: usize = 8;
const TILE: f32 = CELLS as f32 / N as f32;

/// How far under a tile's highest point its foliage is taken to reach, in units: past a
/// tree's height. What is lower (mushrooms in a cave below) is seen when its ground is.
const DEEP: f32 = 24.0;

/// Per tile, the owned cells its foliage lies between; `[0, 0]`: none. It may stand out
/// of the chunk's top.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Canopy([[u8; 2]; N * N]);

/// How far foliage may stand out of the top of its chunk, in units.
pub const OVER: f32 = 20.0;

impl Canopy {
    /// From boxes in owned cells (a triangle's, a card's), a cell being `step` units.
    pub fn of(boxes: impl Iterator<Item = (Vec3, Vec3)> + Clone, step: f32) -> Option<Canopy> {
        let mut out = [[0.0f32, 0.0]; N * N];
        let tiles = |lo: Vec3, hi: Vec3| {
            let at = |v: f32| (v / TILE).clamp(0.0, N as f32 - 1.0) as usize;
            let (x0, x1, z0, z1) = (at(lo.x), at(hi.x), at(lo.z), at(hi.z));
            (z0..=z1).flat_map(move |z| (x0..=x1).map(move |x| x + N * z))
        };
        for (lo, hi) in boxes.clone() {
            for t in tiles(lo, hi) {
                out[t][1] = out[t][1].max(hi.y + 0.5);
                out[t][0] = f32::INFINITY;
            }
        }
        for (lo, hi) in boxes {
            for t in tiles(lo, hi) {
                if hi.y >= out[t][1] - DEEP / step {
                    out[t][0] = out[t][0].min(lo.y.max(out[t][1] - DEEP / step));
                }
            }
        }
        let out = out.map(|[lo, hi]| if hi <= 0.0 { [0, 0] } else { [lo.clamp(0.0, 254.0) as u8, hi.ceil().clamp(1.0, 255.0) as u8] });
        out.iter().any(|t| t[1] > 0).then_some(Canopy(out))
    }

    /// The lowest and the highest of it, in owned cells: a line all over or all under that
    /// doesn't meet it.
    pub fn heights(&self) -> [f32; 2] {
        self.0.iter().filter(|t| t[1] > 0).fold([f32::INFINITY, f32::NEG_INFINITY], |h, t| [h[0].min(t[0] as f32), h[1].max(t[1] as f32)])
    }

    /// Whether a line from `a` along `d`, `length` on, passes through it (owned cells; `y`
    /// may be over the chunk).
    pub fn meets(&self, a: Vec3, d: Vec3, length: f32) -> bool {
        let steps = (length / (TILE * 0.4)).ceil().max(1.0);
        let step = d * (length / steps);
        let mut p = a + step * 0.5;
        // As high and low as the line goes about each step.
        let half = step.y.abs() * 0.5;
        for _ in 0..steps as usize {
            let at = |v: f32| (v / TILE).clamp(0.0, N as f32 - 1.0) as usize;
            let [lo, hi] = self.0[at(p.x) + N * at(p.z)];
            if hi > 0 && p.y - half <= hi as f32 && p.y + half >= lo as f32 {
                return true;
            }
            p += step;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A tree on the ground at 50, standing out of the chunk's top; mushrooms at 10.
    #[test]
    fn a_tree_is_met_where_it_stands() {
        let tree = (Vec3::new(30.0, 50.0, 30.0), Vec3::new(34.0, 66.0, 34.0));
        let low = (Vec3::new(31.0, 10.0, 31.0), Vec3::new(32.0, 11.0, 32.0));
        let c = Canopy::of([tree, low].into_iter(), 1.0).unwrap();
        let across = |y: f32, z: f32| c.meets(Vec3::new(0.0, y, z), Vec3::X, 60.0);
        assert!(across(55.0, 32.0) && across(64.0, 32.0));
        assert!(!across(70.0, 32.0) && !across(55.0, 5.0) && !across(20.0, 32.0));
        assert!(Canopy::of(std::iter::empty(), 1.0).is_none());
    }
}
