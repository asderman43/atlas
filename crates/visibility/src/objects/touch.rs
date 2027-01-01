//! Which chunks a shape touches: told triangle by triangle on the grid of the finest chunks, so
//! that an L-shaped building isn't listed in its empty corner; then for the levels over those.

use bevy_math::prelude::*;

use atlas_world::lod::{NodeKey, LEVELS};

/// The finest chunks a box touches.
pub(super) fn cells_of(lo: Vec3, hi: Vec3) -> impl Iterator<Item = IVec3> {
    let at = |p: Vec3| NodeKey::holding(p.floor().as_ivec3(), 0).index;
    let (a, b) = (at(lo), at(hi));
    (a.z..=b.z).flat_map(move |z| (a.y..=b.y).flat_map(move |y| (a.x..=b.x).map(move |x| IVec3::new(x, y, z))))
}

/// The finest chunks that some triangle comes within `sway` of.
pub(super) fn cells(triangles: impl Iterator<Item = [Vec3; 3]>, sway: f32) -> Vec<IVec3> {
    let mut out = Vec::new();
    for t in triangles {
        let (lo, hi) = (t[0].min(t[1]).min(t[2]) - sway, t[0].max(t[1]).max(t[2]) + sway);
        for c in cells_of(lo, hi) {
            let chunk = NodeKey { level: 0, index: c };
            let half = chunk.size() as f32 * 0.5;
            let middle = chunk.min().as_vec3() + half;
            if !out.contains(&c) && meets(t, middle, Vec3::splat(half + sway)) {
                out.push(c);
            }
        }
    }
    out
}

/// Whether a triangle meets a box (its middle, and half its sides): no axis keeps them apart.
fn meets(t: [Vec3; 3], middle: Vec3, half: Vec3) -> bool {
    let v = t.map(|p| p - middle);
    let e = [v[1] - v[0], v[2] - v[1], v[0] - v[2]];
    let apart = |axis: Vec3| {
        let p = v.map(|q| q.dot(axis));
        let r = half.dot(axis.abs());
        p[0].min(p[1]).min(p[2]) > r || p[0].max(p[1]).max(p[2]) < -r
    };
    let axes = [Vec3::X, Vec3::Y, Vec3::Z];
    !(axes.iter().any(|a| apart(*a)) || apart(e[0].cross(e[1])) || e.iter().any(|e| axes.iter().any(|a| apart(a.cross(*e)))))
}

/// The chunks of every level over these finest ones. Of those in `owner` only itself, and none
/// that holds it: they are never there with it.
pub(super) fn at_every_level(cells: Vec<IVec3>, owner: NodeKey) -> Vec<NodeKey> {
    let mut out = Vec::new();
    for c in cells {
        if owner.contains(NodeKey { level: 0, index: c }) {
            out.push(owner);
        } else {
            out.extend((0..LEVELS).map(|l| NodeKey { level: l, index: c >> l as i32 }).take_while(|k| !k.contains(owner)));
        }
    }
    out.sort_unstable_by_key(|k| (k.level, k.index.to_array()));
    out.dedup();
    out
}
