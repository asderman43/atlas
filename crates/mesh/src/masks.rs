//! A buffer's solid samples as bits, made once per build
//! (`docs/visibility.md`).
//!
//! A row along x is one `u64` (a buffer is at most [`MAX_SIZE`] samples a
//! side). Every set of cells a build needs comes from four rows by bit
//! operations: the mesher's cut cells, the culling's rock and open cells,
//! its regions, tops and roofs. Nothing else reads the samples to ask which
//! are solid.

use atlas_voxel::VoxelBuffer;

use crate::flying_edges::MAX_SIZE;

/// The solid samples of a buffer, a bit per sample (`x`) in a row per
/// (`y`, `z`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Masks {
    n: usize,
    /// Per row (`y + n z`), bit `x` set when sample (x, y, z) is solid.
    rows: Box<[u64]>,
    /// The bits of the cells a row holds: bases `0..n - 1`.
    cells: u64,
}

impl Masks {
    /// # Panics
    /// If `buffer.size()` exceeds [`MAX_SIZE`].
    pub fn of_buffer(buffer: &VoxelBuffer) -> Masks {
        let n = buffer.size();
        assert!(n <= MAX_SIZE, "buffer of {n} samples: at most {MAX_SIZE}");
        let rows = buffer.samples().chunks_exact(n.max(1)).map(|line| line.iter().enumerate().fold(0u64, |b, (i, s)| b | (s.is_solid() as u64) << i)).collect();
        let cells = if n < 2 { 0 } else { u64::MAX >> (65 - n) };
        Masks { n, rows, cells }
    }

    /// Samples a side.
    pub fn size(&self) -> usize {
        self.n
    }

    /// The solid samples of row (y, z), a bit per x.
    pub fn row(&self, y: usize, z: usize) -> u64 {
        self.rows[y + self.n * z]
    }

    /// The four sample rows the cells of row (y, z) read: (y, z), (y + 1,
    /// z), (y, z + 1), (y + 1, z + 1).
    pub fn quad(&self, y: usize, z: usize) -> [u64; 4] {
        [self.row(y, z), self.row(y + 1, z), self.row(y, z + 1), self.row(y + 1, z + 1)]
    }

    /// The cells based in row (y, z) with all eight corners solid, a bit
    /// per base x.
    pub fn rock(&self, y: usize, z: usize) -> u64 {
        self.rock_of(self.quad(y, z))
    }

    /// The cells based in row (y, z) with all eight corners empty.
    pub fn empty(&self, y: usize, z: usize) -> u64 {
        self.empty_of(self.quad(y, z))
    }

    /// The cells based in row (y, z) the surface passes through: their
    /// corners disagree.
    pub fn cut(&self, y: usize, z: usize) -> u64 {
        self.cut_of(self.quad(y, z))
    }

    /// [`Masks::cut`] from the row's [`Masks::quad`], for a caller that
    /// reads the quad itself.
    pub fn cut_of(&self, r: [u64; 4]) -> u64 {
        !(self.rock_of(r) | self.empty_of(r)) & self.cells
    }

    fn rock_of(&self, r: [u64; 4]) -> u64 {
        let all = r[0] & r[1] & r[2] & r[3];
        all & all >> 1 & self.cells
    }

    fn empty_of(&self, r: [u64; 4]) -> u64 {
        let any = r[0] | r[1] | r[2] | r[3];
        !any & !(any >> 1) & self.cells
    }

    /// The cells based in row (y, z) with an empty corner: not rock.
    pub fn open(&self, y: usize, z: usize) -> u64 {
        !self.rock(y, z) & self.cells
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use atlas_voxel::{density_from_distance, Material, Sample};

    /// Each set of cells against its definition, corner by corner.
    #[test]
    fn cell_sets_follow_their_corners() {
        for n in [2, 7, 33, 64] {
            let mut buffer = VoxelBuffer::new(n);
            let mut seed = 12345u64 ^ n as u64;
            for z in 0..n {
                for y in 0..n {
                    for x in 0..n {
                        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                        // Mostly in runs, so whole cells of either kind occur.
                        let solid = (x / 3 + y / 2 + z) % 4 != 0 || seed >> 60 == 0;
                        let d = density_from_distance(if solid { 2.0 } else { -2.0 });
                        buffer.set(x, y, z, Sample::new(d, Material::Stone));
                    }
                }
            }
            let masks = Masks::of_buffer(&buffer);
            assert_eq!(masks.size(), n);
            for z in 0..n - 1 {
                for y in 0..n - 1 {
                    let (rock, empty, cut, open) = (masks.rock(y, z), masks.empty(y, z), masks.cut(y, z), masks.open(y, z));
                    for x in 0..64 {
                        let bit = |m: u64| m >> x & 1 == 1;
                        if x + 1 >= n {
                            assert!(!bit(rock) && !bit(empty) && !bit(cut) && !bit(open), "n {n}: no cell at x {x}");
                            continue;
                        }
                        let solid: Vec<bool> = (0..8).map(|c| buffer.get(x + (c & 1), y + (c >> 1 & 1), z + (c >> 2)).is_solid()).collect();
                        let all = solid.iter().all(|&s| s);
                        let none = solid.iter().all(|&s| !s);
                        assert_eq!(bit(rock), all, "n {n} rock at {x} {y} {z}");
                        assert_eq!(bit(empty), none, "n {n} empty at {x} {y} {z}");
                        assert_eq!(bit(cut), !all && !none, "n {n} cut at {x} {y} {z}");
                        assert_eq!(bit(open), !all, "n {n} open at {x} {y} {z}");
                    }
                }
            }
        }
    }
}
