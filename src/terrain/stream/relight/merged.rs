//! Edits' boxes brought together, before a plan is made of them.

use bevy::math::IVec3;

/// The boxes a held tool makes, each over the last one's: one for all that meet.
pub(super) fn merged(boxes: Vec<(IVec3, IVec3)>) -> Vec<(IVec3, IVec3)> {
    let mut out: Vec<(IVec3, IVec3)> = Vec::new();
    for mut b in boxes {
        while let Some(i) = out.iter().position(|o| o.0.cmple(b.1).all() && b.0.cmple(o.1).all()) {
            let o = out.swap_remove(i);
            b = (b.0.min(o.0), b.1.max(o.1));
        }
        out.push(b);
    }
    out
}
