//! A buffer's solid samples as bits, made once per build
//! (`docs/visibility.md`).
//!
//! A row along x is one `u64` (a buffer is at most [`MAX_SIZE`] samples a
//! side). Every set of cells a build needs comes from four rows by bit
//! operations: the mesher's cut cells, the culling's rock and open cells,
//! its regions and roofs. Nothing else reads the samples to ask which
//! are solid.

use atlas_voxel::{Sample, VoxelBuffer};

use crate::flying_edges::MAX_SIZE;

/// The solid samples of a buffer, a bit per sample (`x`) in a row per
/// (`y`, `z`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Masks {
    n: usize,
    /// Per row (`y + n z`), bit `x` set when sample (x, y, z) is solid.
    rows: Box<[u64]>,
    /// The same of those whose material is [flat-shaded](atlas_voxel::Material::flat_shaded).
    faceted: Box<[u64]>,
    /// The bits of the cells a row holds: bases `0..n - 1`.
    cells: u64,
}

impl Masks {
    /// # Panics
    /// If `buffer.size()` exceeds [`MAX_SIZE`].
    pub fn of_buffer(buffer: &VoxelBuffer) -> Masks {
        let n = buffer.size();
        assert!(n <= MAX_SIZE, "buffer of {n} samples: at most {MAX_SIZE}");
        let (mut rows, mut faceted) = (vec![0; n * n].into_boxed_slice(), vec![0; n * n].into_boxed_slice());
        #[cfg(target_arch = "x86_64")]
        let done = is_x86_feature_detected!("avx2") && {
            // A copy for each length of row a chunk has: with it known, the loop is quicker.
            // SAFETY: the processor has AVX2.
            match n {
                MAX_SIZE => unsafe { rows_by_32::<MAX_SIZE>(buffer.samples(), &mut rows, &mut faceted) },
                34 => unsafe { rows_by_32::<34>(buffer.samples(), &mut rows, &mut faceted) },
                _ => {}
            }
            n == MAX_SIZE || n == 34
        };
        #[cfg(not(target_arch = "x86_64"))]
        let done = false;
        if !done {
            for (i, line) in buffer.samples().chunks_exact(n.max(1)).enumerate() {
                (rows[i], faceted[i]) = row_of(line);
            }
        }
        let cells = if n < 2 { 0 } else { u64::MAX >> (65 - n) };
        Masks { n, rows, faceted, cells }
    }

    /// Samples a side.
    pub fn size(&self) -> usize {
        self.n
    }

    /// All rows, (y, z) at `y + size z`.
    pub(crate) fn rows(&self) -> &[u64] {
        &self.rows
    }

    /// The solid samples of a flat-shaded material, as [`Masks::rows`].
    pub(crate) fn faceted(&self) -> &[u64] {
        &self.faceted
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

/// The solid samples of a line, and those of them that are flat-shaded.
fn row_of(line: &[Sample]) -> (u64, u64) {
    line.iter().enumerate().fold((0, 0), |(rows, faceted), (i, s)| {
        let solid = s.is_solid();
        (rows | (solid as u64) << i, faceted | ((solid && s.material().flat_shaded()) as u64) << i)
    })
}

/// [`row_of`] of every line of `N` samples (32 to 64), 32 at a time: its first 32 and its last,
/// which overlap where it is shorter than 64.
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
fn rows_by_32<const N: usize>(samples: &[Sample], rows: &mut [u64], faceted: &mut [u64]) {
    use atlas_voxel::Material;
    use std::arch::x86_64::*;
    // Bit 7 of a density says solid.
    const { assert!(atlas_voxel::ISO == 127) };
    // Stone, deep stone, and ids unknown, which read as stone.
    const { assert!(Material::Stone as i16 == 4 && Material::DeepStone as i16 == 5 && Material::Moss as i16 == 8) };
    let bits = |a: __m256i, b: __m256i| _mm256_movemask_epi8(_mm256_permute4x64_epi64::<0b11_01_10_00>(_mm256_packs_epi16(a, b))) as u32 as u64;
    const { assert!(32 <= N && N <= 64) };
    for ((line, solid), faceted) in samples.as_chunks::<N>().0.iter().zip(rows).zip(faceted) {
        (*solid, *faceted) = (0, 0);
        for from in [0, N - 32] {
            // SAFETY: 32 samples from `from` on are in the line.
            let v = unsafe { [_mm256_loadu_si256(line.as_ptr().add(from).cast()), _mm256_loadu_si256(line.as_ptr().add(from + 16).cast())] };
            let rock = |v: __m256i| {
                let id = _mm256_srli_epi16::<8>(v);
                let stone = _mm256_cmpeq_epi16(_mm256_or_si256(id, _mm256_set1_epi16(1)), _mm256_set1_epi16(5));
                _mm256_or_si256(stone, _mm256_cmpgt_epi16(id, _mm256_set1_epi16(8)))
            };
            let s = bits(_mm256_slli_epi16::<8>(v[0]), _mm256_slli_epi16::<8>(v[1]));
            *solid |= s << from;
            *faceted |= (s & bits(rock(v[0]), rock(v[1]))) << from;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use atlas_voxel::{density_from_distance, Material};

    /// Each set of cells against its definition, corner by corner.
    #[test]
    fn cell_sets_follow_their_corners() {
        for n in [2, 7, 33, 34, 64] {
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

    /// The quick way against the plain one: any sample there is, all 65536, in rows of 64, and
    /// as many as fit in rows of 34.
    #[test]
    fn rows_are_their_samples() {
        for n in [MAX_SIZE, 34] {
            let buffer = VoxelBuffer::from_fn(n, |x, y, z| Sample((x + n * (y + n * z)) as u16 ^ (z as u16) << 9));
            let masks = Masks::of_buffer(&buffer);
            for (i, line) in buffer.samples().chunks(n).enumerate() {
                assert_eq!((masks.rows[i], masks.faceted[i]), row_of(line), "n {n} row {i}");
            }
        }
    }
}
