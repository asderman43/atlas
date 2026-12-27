//! A chunk's highest ground, in 4×4 columns: over a ridge its crest comes into sight
//! first, and a line aimed there finds it where one sent anywhere would take seconds.

use bevy_math::prelude::*;

use atlas_mesh::Masks;
use atlas_voxel::APRON;

use crate::CELLS;

const N: usize = 4;
const NONE: u8 = u8::MAX;

/// Per column, the highest solid sample with air over it (owned, x, y, z).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Crests([[u8; 3]; N * N]);

impl Crests {
    pub fn of(masks: &Masks) -> Crests {
        let mut out = [[NONE; 3]; N * N];
        let side = CELLS / N;
        for (i, crest) in out.iter_mut().enumerate() {
            let (x0, z0) = (i % N * side, i / N * side);
            let bits = ((1u64 << side) - 1) << (x0 + APRON);
            *crest = (0..CELLS).rev().find_map(|y| (z0..z0 + side).find_map(|z| {
                let top = masks.row(y + APRON, z + APRON) & !masks.row(y + APRON + 1, z + APRON) & bits;
                (top != 0).then(|| [(top.trailing_zeros() as usize - APRON) as u8, y as u8, z as u8])
            })).unwrap_or([NONE; 3]);
        }
        Crests(out)
    }

    /// The one that stands highest seen from `eye` (owned cells): the first to come over
    /// what is before it.
    pub fn highest(&self, eye: Vec3) -> Option<Vec3> {
        let slope = |p: &Vec3| (p.y - eye.y) / (p.xz() - eye.xz()).length().max(1.0);
        self.0.iter().filter(|c| c[1] != NONE).map(|c| Vec3::from(c.map(|v| v as f32))).max_by(|a, b| slope(a).total_cmp(&slope(b)))
    }

    /// One of them, by chance (`0..1`), in owned cells.
    pub fn pick(&self, random: f32) -> Option<Vec3> {
        let c = self.0[(random * (N * N) as f32) as usize % (N * N)];
        (c[1] != NONE).then(|| Vec3::from(c.map(|v| v as f32)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use atlas_voxel::{size::CHUNK, Material, Sample, VoxelBuffer};

    #[test]
    fn a_peak_is_its_columns_crest() {
        // (The peak stands where one does in chunks of 64.)
        if CHUNK != 64 {
            return;
        }
        let solid = |x: usize, y: usize, z: usize| y < 20 || (x == 40 && z == 9 && y < 50);
        let masks = Masks::of_buffer(&VoxelBuffer::from_fn(64, |x, y, z| if solid(x, y, z) { Sample::new(255, Material::Stone) } else { Sample::AIR }));
        let c = Crests::of(&masks);
        // Column (2, 0): samples 38, 7 in from the apron.
        assert_eq!(c.pick(2.5 / 16.0), Some(Vec3::new(38.0, 47.0, 7.0)));
        assert_eq!(c.pick(0.0).unwrap().y, 17.0);
        assert_eq!(c.highest(Vec3::new(-100.0, 20.0, 7.0)), Some(Vec3::new(38.0, 47.0, 7.0)));
    }
}
