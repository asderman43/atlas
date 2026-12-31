//! Which chunks with surface the lines from the eye went through and out of again: when, and how
//! low the lowest of them was there. What stands in such a chunk may be in sight though its ground
//! isn't (`crate::objects`).
//!
//! By place in the fan's list, so that noting one is a single write. It changes nothing about
//! which lines are sent or what counts as met.

use bevy_platform::collections::HashMap;

use atlas_world::lod::NodeKey;

use super::{AGAIN, HOLD};

/// When none has.
const NEVER: f32 = f32::NEG_INFINITY;

#[derive(Clone, Copy)]
struct Place {
    at: f32,
    /// The lowest line since the heights were last put by, and before that, from the chunk's lower
    /// side. So a height lasts for `HOLD` to twice that while the eye moves, and as long as it rests.
    low: f32,
    before: f32,
}

const NONE: Place = Place { at: NEVER, low: f32::INFINITY, before: f32::INFINITY };

#[derive(Default)]
pub(super) struct Through {
    /// By place in the list.
    places: Vec<Place>,
    /// When the heights were last put by.
    put_by: f32,
}

impl Through {
    /// A line went through a chunk, at its lowest so far over the chunk's lower side.
    #[inline]
    pub fn stamp(&mut self, id: usize, now: f32, low: f32) {
        let p = &mut self.places[id];
        (p.at, p.low) = (now, p.low.min(low));
    }

    /// The lowest line through a chunk, if one went within `secs` or since the eye rests.
    pub fn low(&self, id: usize, still: f32, now: f32, secs: f32) -> Option<f32> {
        let p = &self.places[id];
        (now - p.at <= secs || p.at >= still).then(|| p.low.min(p.before))
    }

    /// As `Fan::end_rest` does with what was met: those that counted because the eye rested have
    /// some time left to be gone through again.
    pub fn end_rest(&mut self, still: f32, now: f32) {
        for p in self.places.iter_mut().filter(|p| p.at >= still) {
            p.at = p.at.max(now - AGAIN);
        }
        if now - self.put_by >= HOLD {
            self.put_by = now;
            for p in &mut self.places {
                (p.before, p.low) = (p.low, f32::INFINITY);
            }
        }
    }

    /// Forgets all but these.
    pub fn keep(&mut self, surface: impl Fn(usize) -> bool) {
        for (i, p) in self.places.iter_mut().enumerate() {
            if !surface(i) {
                *p = NONE;
            }
        }
    }

    /// The list changed: a chunk that stays keeps what was noted.
    pub fn carry(&mut self, old: &[NodeKey], new: &[NodeKey]) {
        let kept: HashMap<NodeKey, Place> = old.iter().copied().zip(self.places.iter().copied()).filter(|p| p.1.at > NEVER).collect();
        self.places.clear();
        self.places.extend(new.iter().map(|k| kept.get(k).copied().unwrap_or(NONE)));
    }
}
