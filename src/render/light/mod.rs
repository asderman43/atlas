//! Lighting is off: what is drawn has its textures' own colours, until the game has a
//! lighting model of its own. What was there (Bevy's sun, shadows and sky fill, the lantern
//! and cave fog, torches' light) runs with `ATLAS_EXP=lit`.

pub mod cave;
pub mod torches;

/// Whether the old lighting runs.
pub fn lit() -> bool {
    crate::dev::exp("lit")
}
