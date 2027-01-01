//! A chunk's highest ground, in 4×4 columns: over a ridge its crest comes into sight
//! first, and a line aimed there finds it where one sent anywhere would take seconds.

use bevy_math::prelude::*;

use atlas_mesh::Masks;
use atlas_voxel::APRON;

const N: usize = 4;
const NONE: u8 = u8::MAX;

/// Per column, the highest solid sample with air over it (owned, x, y, z).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Crests([[u8; 3]; N * N]);

impl Crests {
    pub fn of(masks: &Masks) -> Crests {
        let mut out = [[NONE; 3]; N * N];
        let cells = masks.size() - 2 * APRON;
        // The columns along an axis differ by a cell where the cells don't divide by them.
        let from = |column: usize| column * cells / N;
        for (i, crest) in out.iter_mut().enumerate() {
            let (x0, x1, z0, z1) = (from(i % N), from(i % N + 1), from(i / N), from(i / N + 1));
            let bits = ((1u64 << (x1 - x0)) - 1) << (x0 + APRON);
            *crest = (0..cells).rev().find_map(|y| (z0..z1).find_map(|z| {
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
    use atlas_voxel::{Material, Sample, VoxelBuffer, CHUNK};

    #[test]
    fn a_peak_is_its_columns_crest() {
        for size in [CHUNK, 64] {
            let cells = size - 2 * APRON;
            let (floor, tall, at) = (size / 4, size - 14, cells * 5 / 8);
            // One in the third column, and one in the far corner.
            let peak = |x: usize, z: usize| (x == at + APRON && z == 8) || (x == cells + 1 && z == cells + 1);
            let solid = |x: usize, y: usize, z: usize| y < floor || (peak(x, z) && y < tall);
            let masks = Masks::of_buffer(&VoxelBuffer::from_fn(size, |x, y, z| if solid(x, y, z) { Sample::new(255, Material::Stone) } else { Sample::AIR }));
            let c = Crests::of(&masks);
            let top = (tall - 1 - APRON) as f32;
            assert_eq!(c.pick(2.5 / 16.0), Some(Vec3::new(at as f32, top, 6.0)), "{size} a side");
            assert_eq!(c.pick(15.5 / 16.0), Some(Vec3::new(cells as f32 - 1.0, top, cells as f32 - 1.0)), "{size} a side");
            assert_eq!(c.pick(0.0).unwrap().y, (floor - 1 - APRON) as f32);
            assert_eq!(c.highest(Vec3::new(-100.0, floor as f32, 6.0)), Some(Vec3::new(at as f32, top, 6.0)), "{size} a side");
        }
    }
}
