//! Experiment: ambient occlusion per vertex, from the chunk's own samples: how much of a box a
//! little out along the normal is solid. Written into the second weights' w, which the shader
//! reads nothing else from.

use crate::{Masks, Packed};

/// How far out along the normal the box is centred, and how open a value the darkest gets.
const OUT: f32 = 1.5;
const DARKEST: f32 = 0.3;

/// Openness (`DARKEST` to 1) at chunk-local `p` with normal `n`. The box is 3 samples wide a side
/// with its ends weighted by where the centre lies, so the value has no steps.
pub fn open(masks: &Masks, p: [f32; 3], n: [f32; 3]) -> f32 {
    let last = masks.size() as i32 - 1;
    let c: [f32; 3] = std::array::from_fn(|a| (p[a] + OUT * n[a]).clamp(1.0, last as f32 - 2.0));
    let base = c.map(|v| v.floor() as i32 - 1);
    let f: [f32; 3] = std::array::from_fn(|a| c[a] - c[a].floor());
    let ends = |a: usize, i: i32| match i {
        0 => 1.0 - f[a],
        3 => f[a],
        _ => 1.0,
    };
    let mut solid = 0.0;
    for k in 0..4 {
        for j in 0..4 {
            let bits = masks.row((base[1] + j) as usize, (base[2] + k) as usize) >> base[0] & 0xf;
            let row = (bits >> 1 & 1) as f32 + (bits >> 2 & 1) as f32 + (bits & 1) as f32 * (1.0 - f[0]) + (bits >> 3 & 1) as f32 * f[0];
            solid += row * ends(1, j) * ends(2, k);
        }
    }
    1.0 - ((solid / 27.0 - 0.12) * 1.7).clamp(0.0, 1.0 - DARKEST)
}

/// Writes every vertex's openness into the w of its second weights.
pub fn bake(packed: &mut Packed, masks: &Masks) {
    for i in 0..packed.positions.len() {
        let n = packed.normals[i];
        let n = [n[0], n[1], n[2]].map(|v| v as f32 / 127.0);
        packed.weights[1][i][3] = (open(masks, packed.positions[i], n) * 255.0).round() as u8;
    }
}
