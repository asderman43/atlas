//! BC7 encoding, mode 6 only: 4×4 texels of RGBA in 16 bytes, a byte a texel.
//!
//! Mode 6 has one line of 16 steps through the block's colours, with 8-bit
//! ends: no partitions, so nothing to search for, and enough for the terrain's
//! small palettes. Alpha (the height) lies on the same line.

/// How far along the line each index is, of 64 (the format's own table).
const STEPS: [i32; 16] = [0, 4, 9, 13, 17, 21, 26, 30, 34, 38, 43, 47, 51, 55, 60, 64];

/// Error in alpha counts this much of one in a colour: it only orders the
/// materials where they meet. A height that has nothing to do with the colour
/// (a photo's) would else choose the line, and the colours come out as squares.
const ALPHA: f32 = 0.02;

type Texel = [f32; 4];

/// A square RGBA8 image whose side is a power of two, block by block.
/// Sides under 4 are filled up by repeating.
pub fn encode(rgba: &[u8], side: usize, out: &mut Vec<u8>) {
    debug_assert_eq!(rgba.len(), side * side * 4);
    let blocks = side.div_ceil(4);
    for by in 0..blocks {
        for bx in 0..blocks {
            let block = std::array::from_fn(|i| {
                let at = ((by * 4 + i / 4) % side * side + (bx * 4 + i % 4) % side) * 4;
                std::array::from_fn(|c| rgba[at + c] as f32)
            });
            out.extend_from_slice(&encode_block(&block));
        }
    }
}

fn encode_block(block: &[Texel; 16]) -> [u8; 16] {
    let (a, b) = principal_ends(block);
    let mut best = fit(block, a, b);
    // The ends that suit the indices found best; twice is all that pays.
    for _ in 0..2 {
        let Some((a, b)) = least_squares(block, &best.indices) else { break };
        let next = fit(block, a, b);
        if next.error >= best.error {
            break;
        }
        best = next;
    }
    best.pack()
}

/// Ends of the block along the direction it varies most in, alpha counted as in `fit`.
fn principal_ends(block: &[Texel; 16]) -> (Texel, Texel) {
    let weight = ALPHA.sqrt();
    let scaled = block.map(|[r, g, b, a]| [r, g, b, a * weight]);
    let (lo, hi) = widest(&scaled);
    (std::array::from_fn(|c| if c == 3 { lo[c] / weight } else { lo[c] }), std::array::from_fn(|c| if c == 3 { hi[c] / weight } else { hi[c] }))
}

fn widest(block: &[Texel; 16]) -> (Texel, Texel) {
    let mean: Texel = std::array::from_fn(|c| block.iter().map(|t| t[c]).sum::<f32>() / 16.0);
    let mut cov = [[0.0f32; 4]; 4];
    for t in block {
        for i in 0..4 {
            for j in 0..4 {
                cov[i][j] += (t[i] - mean[i]) * (t[j] - mean[j]);
            }
        }
    }
    // Power iteration from the channel that varies most.
    let first = (0..4).max_by(|&a, &b| cov[a][a].total_cmp(&cov[b][b])).unwrap_or(0);
    let mut axis = cov[first];
    for _ in 0..6 {
        let next: Texel = std::array::from_fn(|i| (0..4).map(|j| cov[i][j] * axis[j]).sum());
        let length = next.iter().map(|v| v * v).sum::<f32>().sqrt();
        if length < 1e-6 {
            return (mean, mean);
        }
        axis = next.map(|v| v / length);
    }
    let along = |t: &Texel| (0..4).map(|c| (t[c] - mean[c]) * axis[c]).sum::<f32>();
    let (lo, hi) = block.iter().map(along).fold((f32::MAX, f32::MIN), |(lo, hi), v| (lo.min(v), hi.max(v)));
    (std::array::from_fn(|c| mean[c] + axis[c] * lo), std::array::from_fn(|c| mean[c] + axis[c] * hi))
}

/// The ends that bring the block closest with these indices, unless they are all one.
fn least_squares(block: &[Texel; 16], indices: &[u8; 16]) -> Option<(Texel, Texel)> {
    let (mut aa, mut ab, mut bb) = (0.0, 0.0, 0.0);
    let (mut ax, mut bx) = ([0.0f32; 4], [0.0f32; 4]);
    for (t, &i) in block.iter().zip(indices) {
        let b = STEPS[i as usize] as f32 / 64.0;
        let a = 1.0 - b;
        aa += a * a;
        ab += a * b;
        bb += b * b;
        for c in 0..4 {
            ax[c] += a * t[c];
            bx[c] += b * t[c];
        }
    }
    let det = aa * bb - ab * ab;
    (det.abs() > 1e-4).then(|| (std::array::from_fn(|c| (ax[c] * bb - bx[c] * ab) / det), std::array::from_fn(|c| (bx[c] * aa - ax[c] * ab) / det)))
}

/// A block as mode 6 can say it.
struct Fit {
    /// 7 bits a channel, and the bit all four share below them.
    ends: [([u8; 4], u8); 2],
    indices: [u8; 16],
    error: f32,
}

/// The nearest end that can be said: 7 bits a channel and one shared lowest bit.
fn quantise(end: Texel) -> ([u8; 4], u8) {
    let with = |p: u8| -> ([u8; 4], f32) {
        let q = end.map(|v| (((v - p as f32) / 2.0).round()).clamp(0.0, 127.0) as u8);
        let error = (0..4).map(|c| ((q[c] * 2 + p) as f32 - end[c]).powi(2)).sum();
        (q, error)
    };
    let (zero, one) = (with(0), with(1));
    if zero.1 <= one.1 { (zero.0, 0) } else { (one.0, 1) }
}

fn fit(block: &[Texel; 16], a: Texel, b: Texel) -> Fit {
    let ends = [quantise(a), quantise(b)];
    let whole = ends.map(|(q, p)| q.map(|v| (v * 2 + p) as i32));
    let line: [Texel; 16] = STEPS.map(|w| std::array::from_fn(|c| (((64 - w) * whole[0][c] + w * whole[1][c] + 32) >> 6) as f32));
    let mut indices = [0; 16];
    let mut error = 0.0;
    for (t, index) in block.iter().zip(&mut indices) {
        let off = |p: &Texel| (t[0] - p[0]).powi(2) + (t[1] - p[1]).powi(2) + (t[2] - p[2]).powi(2) + ALPHA * (t[3] - p[3]).powi(2);
        let (i, e) = line.iter().map(off).enumerate().min_by(|x, y| x.1.total_cmp(&y.1)).unwrap_or((0, 0.0));
        *index = i as u8;
        error += e;
    }
    Fit { ends, indices, error }
}

impl Fit {
    fn pack(mut self) -> [u8; 16] {
        // The first index has no top bit: it must be in the lower half.
        if self.indices[0] >= 8 {
            self.ends.swap(0, 1);
            self.indices = self.indices.map(|i| 15 - i);
        }
        let mut bits = 1u128 << 6;
        let mut at = 7;
        let mut put = |v: u8, n: u32| {
            bits |= (v as u128) << at;
            at += n;
        };
        for c in 0..4 {
            put(self.ends[0].0[c], 7);
            put(self.ends[1].0[c], 7);
        }
        put(self.ends[0].1, 1);
        put(self.ends[1].1, 1);
        for (i, &index) in self.indices.iter().enumerate() {
            put(index, if i == 0 { 3 } else { 4 });
        }
        debug_assert_eq!(at, 128);
        bits.to_le_bytes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A mode 6 block back to texels, as the format's description says.
    fn decode(block: &[u8; 16]) -> [[u8; 4]; 16] {
        let bits = u128::from_le_bytes(*block);
        assert_eq!(bits & 0x7f, 0x40, "mode 6");
        let mut at = 7;
        let mut take = |n: u32| {
            let v = (bits >> at) as u32 & ((1 << n) - 1);
            at += n;
            v as i32
        };
        let mut ends = [[0; 4]; 2];
        for c in 0..4 {
            for end in &mut ends {
                end[c] = take(7) * 2;
            }
        }
        for end in &mut ends {
            let p = take(1);
            end.iter_mut().for_each(|v| *v += p);
        }
        std::array::from_fn(|i| {
            let w = STEPS[take(if i == 0 { 3 } else { 4 }) as usize];
            std::array::from_fn(|c| (((64 - w) * ends[0][c] + w * ends[1][c] + 32) >> 6) as u8)
        })
    }

    #[test]
    fn a_plain_block_and_a_ramp_come_back() {
        for shade in [[0u8; 4], [255; 4], [96, 160, 62, 120]] {
            let back = decode(&encode_block(&[shade.map(f32::from); 16]));
            for t in back {
                assert!((0..4).all(|c| t[c].abs_diff(shade[c]) <= 1), "{shade:?} came back as {t:?}");
            }
        }
        // Falling, so the first index is in the upper half before the ends are swapped.
        let ramp: [Texel; 16] = std::array::from_fn(|i| [240.0 - 10.0 * i as f32, 200.0 - 8.0 * i as f32, 90.0, 30.0 + 12.0 * i as f32]);
        for (want, got) in ramp.iter().zip(decode(&encode_block(&ramp))) {
            assert!((0..4).all(|c| (want[c] - got[c] as f32).abs() <= 6.0), "{want:?} came back as {got:?}");
        }
    }

    #[test]
    fn a_height_of_its_own_leaves_the_colour() {
        // The colour changes across, the height down, and more, as in a photo.
        let block: [Texel; 16] = std::array::from_fn(|i| [100.0 + 8.0 * (i % 4) as f32, 90.0 + 8.0 * (i % 4) as f32, 80.0, 20.0 * (i / 4) as f32]);
        for (want, got) in block.iter().zip(decode(&encode_block(&block))) {
            assert!((0..3).all(|c| (want[c] - got[c] as f32).abs() <= 4.0), "{want:?} came back as {got:?}");
        }
    }

    #[test]
    fn sides_under_a_block_are_one_block() {
        for side in [1, 2, 4, 8] {
            let mut out = Vec::new();
            encode(&vec![77; side * side * 4], side, &mut out);
            assert_eq!(out.len(), side.div_ceil(4).pow(2) * 16);
        }
    }
}
