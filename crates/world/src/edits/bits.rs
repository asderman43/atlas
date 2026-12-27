//! The edited samples of a snapshot as bits, brick by brick: which were edited, and which of
//! those are rock. What light reads of edits (`land/edited.rs`). This session's bricks go
//! over the saved chunks' marked samples, so an edit reads the same before and after a save.

use bevy_math::prelude::*;
use bevy_platform::collections::HashMap;

use super::{Overlay, BRICK};
use crate::terrain::STRIDE;
use atlas_voxel::{Sample, APRON};

/// Rows of a brick: along x, row `y + 16 z`.
pub const ROWS: usize = (BRICK * BRICK) as usize;

/// One 16³ brick. `solid` is 512 bytes, and part of `edited`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BrickBits {
    pub edited: [u16; ROWS],
    pub solid: [u16; ROWS],
}

impl BrickBits {
    pub(crate) const NONE: BrickBits = BrickBits { edited: [0; ROWS], solid: [0; ROWS] };
}

/// Lays this session's edits of a brick over `out`.
fn lay(brick: &[Option<Sample>], out: &mut BrickBits) {
    for (row, samples) in brick.as_chunks::<{ BRICK as usize }>().0.iter().enumerate() {
        for (x, s) in samples.iter().enumerate() {
            let Some(s) = s else { continue };
            out.edited[row] |= 1 << x;
            out.solid[row] = out.solid[row] & !(1 << x) | (s.is_solid() as u16) << x;
        }
    }
}

/// Every edited sample of an [`Overlay`].
#[derive(Debug, Default, PartialEq, Eq)]
pub struct EditBits {
    /// By brick: world sample `p` is in brick `p.div_euclid(16)`.
    bricks: HashMap<IVec3, BrickBits>,
}

impl EditBits {
    pub fn of(overlay: &Overlay) -> Self {
        let mut bits = EditBits::default();
        if let Some(saved) = &overlay.saved {
            let n = STRIDE as i32;
            for &(c, _) in overlay.chunks.iter().filter(|c| c.1) {
                let Some(chunk) = saved.samples(c) else { continue };
                let Some(mask) = &chunk.edited else { continue };
                let base = c * n + APRON as i32;
                for (i, s) in chunk.samples.iter().enumerate().filter(|(i, _)| mask[*i]) {
                    let i = i as i32;
                    bits.set(base + IVec3::new(i % n, i / n % n, i / (n * n)), s.is_solid());
                }
            }
        }
        for (b, brick) in &overlay.bricks {
            lay(brick, bits.bricks.entry(*b).or_insert(BrickBits::NONE));
        }
        bits
    }

    /// Brick `b` of an [`Overlay`] that has all of it; `None` if nothing there was edited.
    /// `session`: with this session's edits, or as it was saved.
    pub(crate) fn brick(overlay: &Overlay, b: IVec3, session: bool) -> Option<BrickBits> {
        let mut bits = EditBits::default();
        let (lo, n) = (b * BRICK, STRIDE as i32);
        for &(c, _) in overlay.chunks.iter().filter(|c| c.1) {
            let base = c * n + APRON as i32;
            let (from, to) = ((lo - base).max(IVec3::ZERO), (lo + BRICK - base).min(IVec3::splat(n)));
            if from.cmpge(to).any() {
                continue;
            }
            let Some(chunk) = overlay.saved.as_ref().and_then(|s| s.samples(c)) else { continue };
            let Some(mask) = &chunk.edited else { continue };
            for z in from.z..to.z {
                for y in from.y..to.y {
                    for x in from.x..to.x {
                        let i = (x + n * (y + n * z)) as usize;
                        if mask[i] {
                            bits.set(base + IVec3::new(x, y, z), chunk.samples[i].is_solid());
                        }
                    }
                }
            }
        }
        let mut out = bits.bricks.remove(&b);
        if let Some((_, brick)) = overlay.bricks.iter().find(|x| session && x.0 == b) {
            lay(brick, out.get_or_insert(BrickBits::NONE));
        }
        out
    }

    /// The saved chunks holding edits that an [`Overlay`] has.
    pub(crate) fn saved_chunks(overlay: &Overlay) -> impl Iterator<Item = IVec3> + '_ {
        overlay.chunks.iter().filter(|c| c.1).map(|c| c.0)
    }

    pub(crate) fn get(&self, b: IVec3) -> Option<&BrickBits> {
        self.bricks.get(&b)
    }

    pub(crate) fn put(&mut self, b: IVec3, brick: BrickBits) {
        self.bricks.insert(b, brick);
    }

    fn set(&mut self, p: IVec3, solid: bool) {
        let (b, l) = (p.div_euclid(IVec3::splat(BRICK)), p.rem_euclid(IVec3::splat(BRICK)));
        let brick = self.bricks.entry(b).or_insert(BrickBits::NONE);
        let row = (l.y + BRICK * l.z) as usize;
        brick.edited[row] |= 1 << l.x;
        brick.solid[row] |= (solid as u16) << l.x;
    }

    /// Whether world sample `p` is rock, if it was edited.
    pub fn solid(&self, p: IVec3) -> Option<bool> {
        let (b, l) = (p.div_euclid(IVec3::splat(BRICK)), p.rem_euclid(IVec3::splat(BRICK)));
        let brick = self.bricks.get(&b)?;
        let row = (l.y + BRICK * l.z) as usize;
        (brick.edited[row] >> l.x & 1 == 1).then(|| brick.solid[row] >> l.x & 1 == 1)
    }

    pub fn bricks(&self) -> impl Iterator<Item = (IVec3, &BrickBits)> {
        self.bricks.iter().map(|(b, brick)| (*b, brick))
    }
}
