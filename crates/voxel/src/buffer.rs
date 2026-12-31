//! Storage for the field that gets turned into a surface.

use super::{Material, ISO};

/// One voxel sample: density in the low byte, [`Material`] in the high byte.
///
/// Density runs `0..=`[`S_MAX`](super::S_MAX). A density `<= ISO` is empty
/// space and `> ISO` is solid. The material of an empty sample is ignored; the
/// mesher reads the material of the solid end of each cut edge.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[repr(transparent)]
pub struct Sample(pub u16);

impl Sample {
    pub const AIR: Sample = Sample(0);

    pub const fn new(density: u8, material: Material) -> Self {
        Sample(density as u16 | (material as u16) << 8)
    }

    pub const fn density(self) -> u8 {
        self.0 as u8
    }

    pub fn material(self) -> Material {
        Material::from_id((self.0 >> 8) as u8)
    }

    pub const fn is_solid(self) -> bool {
        self.density() > ISO
    }

    pub const fn with_density(self, density: u8) -> Self {
        Sample(self.0 & 0xFF00 | density as u16)
    }
}

/// A cubic block of samples, X-major: a row along X is contiguous.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VoxelBuffer {
    samples: Vec<Sample>,
    size: usize,
}

impl VoxelBuffer {
    /// An all-air buffer `size` samples along each axis.
    pub fn new(size: usize) -> Self {
        VoxelBuffer {
            samples: vec![Sample::AIR; size.pow(3)],
            size,
        }
    }

    /// Wraps existing samples.
    ///
    /// # Panics
    /// If `samples.len()` is not `size.pow(3)`.
    pub fn from_samples(samples: Vec<Sample>, size: usize) -> Self {
        assert_eq!(
            samples.len(),
            size.pow(3),
            "a {size}^3 buffer needs {} samples, got {}",
            size.pow(3),
            samples.len(),
        );
        VoxelBuffer { samples, size }
    }

    /// Builds a buffer by evaluating `f` at every sample.
    pub fn from_fn(size: usize, mut f: impl FnMut(usize, usize, usize) -> Sample) -> Self {
        let mut samples = Vec::with_capacity(size.pow(3));
        for z in 0..size {
            for y in 0..size {
                for x in 0..size {
                    samples.push(f(x, y, z));
                }
            }
        }
        VoxelBuffer { samples, size }
    }

    /// Samples per axis. Meshing needs at least 2 to form a single cell.
    pub fn size(&self) -> usize {
        self.size
    }

    /// Cells per axis, i.e. `size - 1`.
    pub fn cells_per_axis(&self) -> usize {
        self.size.saturating_sub(1)
    }

    pub fn samples(&self) -> &[Sample] {
        &self.samples
    }

    pub fn samples_mut(&mut self) -> &mut [Sample] {
        &mut self.samples
    }

    /// Flat index of a sample. X-major.
    pub fn index(&self, x: usize, y: usize, z: usize) -> usize {
        x + y * self.size + z * self.size * self.size
    }

    pub fn get(&self, x: usize, y: usize, z: usize) -> Sample {
        self.samples[self.index(x, y, z)]
    }

    pub fn set(&mut self, x: usize, y: usize, z: usize, value: Sample) {
        let index = self.index(x, y, z);
        self.samples[index] = value;
    }

    /// The eight corners of the cell whose lowest corner is `(x, y, z)`, in
    /// table order: corner `i` at `x + (i & 1)`, `y + (i >> 1 & 1)`,
    /// `z + (i >> 2 & 1)`.
    pub fn cell_corners(&self, x: usize, y: usize, z: usize) -> [Sample; 8] {
        let i = self.index(x, y, z);
        let (sy, sz) = (self.size, self.size * self.size);
        let s = &self.samples;
        [
            s[i],
            s[i + 1],
            s[i + sy],
            s[i + sy + 1],
            s[i + sz],
            s[i + sz + 1],
            s[i + sz + sy],
            s[i + sz + sy + 1],
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sample_packs_density_and_material() {
        let s = Sample::new(200, Material::Stone);
        assert_eq!(s.density(), 200);
        assert_eq!(s.material(), Material::Stone);
        assert!(s.is_solid());
        assert_eq!(s.with_density(3).material(), Material::Stone);
        assert!(!s.with_density(ISO).is_solid());
    }

    #[test]
    fn cell_corners_follow_the_table_convention() {
        let mut buffer = VoxelBuffer::new(2);
        for i in 0..8usize {
            buffer.set(i & 1, (i >> 1) & 1, (i >> 2) & 1, Sample(i as u16));
        }
        let corners = buffer.cell_corners(0, 0, 0).map(|s| s.0);
        assert_eq!(corners, [0, 1, 2, 3, 4, 5, 6, 7]);
    }

    #[test]
    #[should_panic(expected = "needs 27 samples")]
    fn from_samples_rejects_a_bad_length() {
        VoxelBuffer::from_samples(vec![Sample::AIR; 26], 3);
    }
}
