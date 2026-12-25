//! The light of vertices that aren't in the same light as all others.

use bevy_math::Vec3;

use crate::{packed, sky::Sky, Masks};

use super::vertices::Out;

/// Puts their light into the normals' w, whose sign stays.
pub(super) fn dim(out: &mut Out, masks: &Masks, sky: &Sky, dim: &[u32]) {
    for &v in dim {
        let l = packed::light(sky.at(masks, Vec3::from(out.positions[v as usize])));
        let w = &mut out.normals[v as usize][3];
        *w = if *w < 0 { -l } else { l };
    }
}
