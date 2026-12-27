//! Bevy's lighting is off: terrain, trees and cards have the light in their vertices
//! (`assets/shaders/daylight.wesl`). What was there before (Bevy's sun, shadows and sky fill, the lantern
//! and cave fog, torches' light) runs with `ATLAS_EXP=lit`.

use bevy::{light::cluster::GlobalClusterSettings, prelude::ResMut};

pub mod cave;
pub mod torches;

/// Whether the old lighting runs.
pub fn lit() -> bool {
    crate::dev::exp("lit")
}

/// Startup: no light is drawn by, so Bevy needn't sort them on the graphics card, a pass of
/// its own each frame. (`ClusterConfig::None` on the camera would say the same, but in 0.20.1
/// it makes a texture of no size, and Bevy quits.)
pub(crate) fn no_light_pass(mut clusters: ResMut<GlobalClusterSettings>) {
    if !lit() {
        clusters.gpu_clustering = None;
    }
}
