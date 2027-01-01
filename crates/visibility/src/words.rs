//! A chunk's solid samples as a tree of words, four a side at each step: exact, and only
//! where rock and air mix.
//!
//! The 64³ samples split into 4³ blocks of 16, those into 4³ of 4, those into 4³
//! samples. A block has a bit for each of its 64 parts: all rock; and one: some of
//! each. Only parts with some of each go on. All rock and all air cost nothing below the
//! block they are in, so a chunk costs what its surface does: 8 bytes for each 4³ samples
//! it passes through.
//!
//! A chunk's buffer may be smaller than the 64³: past its last sample, on each axis, that one
//! is repeated. No line asks of what lies wholly beyond it, and none of that has a leaf.
//!
//! A line steps by the largest block that is all air. It stops in the first sample that
//! is solid, taken as a cube round it: half a cell from the mesh at most.

use bevy_math::{prelude::*, Vec3A};

use atlas_mesh::Masks;
use atlas_voxel::{APRON, CHUNK};

use crate::Pass;

/// The highest place of a line, as [`Words::pass`] keeps them: just inside the buffer's last sample.
pub(crate) const TOP: f32 = 64.0 + CHUNK as f32 - 0.001;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
#[repr(C)]
pub(crate) struct Block {
    rock: u64,
    mixed: u64,
    /// Its first mixed part, in the blocks or the leaves; the others follow.
    first: u64,
}

/// The first block, and where the others and the leaves lie: for `fan/eight.rs`.
#[derive(Clone, Copy, Default)]
#[repr(C)]
pub(crate) struct Root {
    block: Block,
    blocks: u64,
    leaves: u64,
}

#[derive(PartialEq, Eq)]
pub struct Words {
    /// The first is the whole chunk.
    blocks: Box<[Block]>,
    /// 4³ samples each, a bit: solid.
    leaves: Box<[u64]>,
}

/// The 4³ samples from `lo` on; past the buffer's last one, on each axis, that one again.
fn leaf(masks: &Masks, lo: [usize; 3]) -> u64 {
    let last = masks.size() - 1;
    let mut out = 0;
    for i in 0..16 {
        let row = masks.row((lo[1] + (i & 3)).min(last), (lo[2] + (i >> 2)).min(last));
        // The last sample's bit, on to the top.
        let row = row | 0u64.wrapping_sub(row >> last & 1) << last;
        out |= (row >> lo[0] & 15) << (4 * i);
    }
    out
}

fn place(i: usize) -> [usize; 3] {
    [i & 3, i >> 2 & 3, i >> 4]
}

/// The parts from `lo` to `hi` along each axis, as bits of a block. By `lo + 4 * hi`,
/// either way round.
const SPANS: [[u64; 16]; 3] = {
    let mut out = [[0; 16]; 3];
    let mut i = 0;
    while i < 64 * 16 {
        let (part, span) = (i % 64, i / 64);
        let (lo, hi) = if span % 4 < span / 4 { (span % 4, span / 4) } else { (span / 4, span % 4) };
        let at = [part & 3, part >> 2 & 3, part >> 4];
        let mut axis = 0;
        while axis < 3 {
            if at[axis] >= lo && at[axis] <= hi {
                out[axis][span] |= 1 << part;
            }
            axis += 1;
        }
        i += 1;
    }
    out
};

/// The parts of the box round two places of a block, whose size is `1 << shift - 17`
/// samples a part. Places are as [`Words::pass`] keeps them.
#[inline(always)]
fn span(a: [u32; 3], b: [u32; 3], shift: u32) -> u64 {
    let of = |axis: usize| SPANS[axis][(a[axis] >> shift & 3 | (b[axis] >> shift & 3) << 2) as usize];
    of(0) & of(1) & of(2)
}

impl Words {
    /// Whether a sample of the chunk's buffer is solid.
    pub fn solid(&self, s: UVec3) -> bool {
        let part = |shift: u32| (s.x >> shift & 3 | (s.y >> shift & 3) << 2 | (s.z >> shift & 3) << 4) as u64;
        let nth = |b: &Block, i: u64| b.first as usize + (b.mixed & ((1 << i) - 1)).count_ones() as usize;
        let (root, i) = (&self.blocks[0], part(4));
        if root.mixed >> i & 1 == 0 {
            return root.rock >> i & 1 != 0;
        }
        let (block, j) = (&self.blocks[nth(root, i)], part(2));
        if block.mixed >> j & 1 == 0 {
            return block.rock >> j & 1 != 0;
        }
        self.leaves[nth(block, j)] >> part(0) & 1 != 0
    }

    /// From a chunk's samples.
    pub fn of(masks: &Masks) -> Self {
        let mut blocks = vec![Block::default()];
        let mut leaves = Vec::new();
        for i in 0..64 {
            let at = place(i).map(|v| v * 16);
            let mut block = Block { first: leaves.len() as u64, ..Block::default() };
            for j in 0..64 {
                let p = place(j);
                let lo = [at[0] + p[0] * 4, at[1] + p[1] * 4, at[2] + p[2] * 4];
                match leaf(masks, lo) {
                    u64::MAX => block.rock |= 1 << j,
                    // One wholly past the buffer is never asked of: left as air.
                    some if some != 0 && lo.iter().all(|&v| v < masks.size()) => {
                        block.mixed |= 1 << j;
                        leaves.push(some);
                    }
                    _ => {}
                }
            }
            if block.rock == u64::MAX {
                blocks[0].rock |= 1 << i;
            } else if block.rock | block.mixed != 0 {
                blocks[0].mixed |= 1 << i;
                blocks.push(block);
            }
        }
        blocks[0].first = 1;
        Words { blocks: blocks.into(), leaves: leaves.into() }
    }

    /// Good for as long as this lives.
    pub(crate) fn root(&self) -> Root {
        Root { block: self.blocks[0], blocks: self.blocks.as_ptr() as u64, leaves: self.leaves.as_ptr() as u64 }
    }

    pub fn bytes(&self) -> usize {
        self.blocks.len() * size_of::<Block>() + self.leaves.len() * 8
    }

    /// A line from `a` along `d` (a unit long), `length` to where it leaves the chunk, all in
    /// owned cells (`0..CELLS`). `inside`: it starts here, at the eye.
    pub fn pass(&self, a: Vec3, d: Vec3, length: f32, inside: bool) -> Pass {
        // Sample `s` is the cube `s..s + 1`.
        //
        // Places are kept 64 up, in 64..128: there the top six bits of a float's fraction
        // are the sample, those above bit 19 the block of 4, above 21 the block of 16. So
        // the sample and the edge of a block are masks, not roundings.
        let a = Vec3A::from(a) + (APRON as f32 + 0.5 + 64.0);
        let d = Vec3A::from(d);
        let inverse = d.recip();
        let up = Vec3A::select(d.cmpgt(Vec3A::ZERO), Vec3A::ONE, Vec3A::ZERO);
        let still = d.cmpeq(Vec3A::ZERO);
        let (blocks, leaves) = (&self.blocks[..], &self.leaves[..]);
        let root = blocks[0];
        let place = |t: f32| (a + d * (t + 1e-3)).clamp(Vec3A::splat(64.0), Vec3A::splat(TOP));
        // Nothing but air in the box round the whole way.
        if (root.rock | root.mixed) & span(place(0.0).to_array().map(f32::to_bits), place(length).to_array().map(f32::to_bits), 21) == 0 {
            return Pass::default();
        }
        // Where the block of `1 << bits - 17` samples round a place is left.
        let leaves_at = |at: [u32; 3], bits: u32| {
            let [x, y, z] = at.map(|v| f32::from_bits(v & u32::MAX << bits));
            let edge = Vec3A::new(x, y, z) + up * (1u32 << (bits - 17)) as f32;
            Vec3A::select(still, Vec3A::INFINITY, (edge - a) * inverse).min_element()
        };
        // Its last place on the way there, or the line's.
        let last = |at: [u32; 3], out: f32, bits: u32| {
            let lo = Vec3A::from_array(at.map(|v| f32::from_bits(v & u32::MAX << bits)));
            let hi = Vec3A::from_array(at.map(|v| f32::from_bits(v | !(u32::MAX << bits))));
            place(out.min(length)).clamp(lo, hi).to_array().map(f32::to_bits)
        };
        let mut t = 0.0f32;
        let mut skims = false;
        // The leaf and the block last stepped through: the next step is mostly there too.
        let (mut in_block, mut block) = (64, Block::default());
        let (mut in_leaf, mut leaf) = (64, 0u64);
        while t < length {
            let p = place(t);
            let [x, y, z] = p.to_array().map(f32::to_bits);
            let i = x >> 21 & 3 | (y >> 21 & 3) << 2 | (z >> 21 & 3) << 4;
            let mut bits = 21;
            let mut rock = root.rock >> i & 1 != 0;
            if root.mixed >> i & 1 != 0 {
                if i != in_block {
                    (in_block, in_leaf) = (i, 64);
                    block = blocks[root.first as usize + (root.mixed & ((1 << i) - 1)).count_ones() as usize];
                    let out = leaves_at([x, y, z], 21);
                    if (block.rock | block.mixed) & span([x, y, z], last([x, y, z], out, 21), 19) == 0 {
                        t = out.max(t + 1e-3);
                        continue;
                    }
                }
                let j = x >> 19 & 3 | (y >> 19 & 3) << 2 | (z >> 19 & 3) << 4;
                bits = 19;
                rock = block.rock >> j & 1 != 0;
                if block.mixed >> j & 1 != 0 {
                    if j != in_leaf {
                        in_leaf = j;
                        leaf = leaves[block.first as usize + (block.mixed & ((1 << j) - 1)).count_ones() as usize];
                        // With the samples under it, which it might skim; those of the leaf
                        // below aren't at hand.
                        let out = leaves_at([x, y, z], 19);
                        let end = last([x, y, z], out, 19);
                        let box_ = span([x, y, z], end, 17);
                        let low = y.min(end[1]) >> 17 & 3;
                        if leaf & (box_ | box_ >> 4) == 0 && (skims || low > 0) {
                            t = out.max(t + 1e-3);
                            continue;
                        }
                    }
                    rock = leaf >> (x >> 17 & 3 | (y >> 17 & 3) << 2 | (z >> 17 & 3) << 4) & 1 != 0;
                    bits = 17;
                }
            }
            if rock {
                let at_once = t == 0.0;
                return Pass { meets: skims || !(at_once && inside), stops: true, at_once, at: t };
            }
            let out = leaves_at([x, y, z], bits);
            // The mesh stands up to a cell over its highest sample, the cube half: a line
            // through the half between meets it, though it may go on.
            if bits == 17 && !skims && p.y.min(a.y + d.y * out) - f32::from_bits(y & u32::MAX << bits) < 0.5 {
                skims = if y >> 17 & 3 > 0 {
                    leaf >> (x >> 17 & 3 | ((y >> 17 & 3) - 1) << 2 | (z >> 17 & 3) << 4) & 1 != 0
                } else {
                    y >> 17 & 63 > 0 && self.solid(UVec3::new(x >> 17 & 63, (y >> 17 & 63) - 1, z >> 17 & 63))
                };
            }
            t = out.max(t + 1e-3);
        }
        Pass { meets: skims, ..Pass::default() }
    }

    /// Whether `p` (owned cells) is in rock: in the cube round a solid sample, as lines take it.
    pub fn solid_at(&self, p: Vec3) -> bool {
        self.solid((p + APRON as f32 + 0.5).floor().as_ivec3().clamp(IVec3::ZERO, IVec3::splat(CHUNK as i32 - 1)).as_uvec3())
    }

    /// Whether the chunk is solid at `p` (owned cells) or a cell beside it.
    pub fn solid_by(&self, p: Vec3) -> bool {
        let c = (p + APRON as f32).floor().as_ivec3().clamp(IVec3::ZERO, IVec3::splat(CHUNK as i32 - 2)).as_uvec3();
        (0..8).any(|i| self.solid(c + UVec3::new(i & 1, i >> 1 & 1, i >> 2)))
    }

    /// Whether the surface passes the cell holding `p` (owned cells).
    pub fn cut_by(&self, p: Vec3) -> bool {
        let c = (p + APRON as f32).floor().as_ivec3().clamp(IVec3::ZERO, IVec3::splat(CHUNK as i32 - 2)).as_uvec3();
        let solid = (0..8).filter(|i| self.solid(c + UVec3::new(i & 1, i >> 1 & 1, i >> 2))).count();
        (1..8).contains(&solid)
    }

    /// A place in the chunk (owned cells) where it has surface, by chance.
    pub fn pick(&self, random: [f32; 4]) -> Option<Vec3> {
        if self.leaves.is_empty() {
            return None;
        }
        // A leaf, by the block that holds it.
        let n = (random[0] * self.leaves.len() as f32) as u64;
        let b = self.blocks[1..].partition_point(|b| b.first <= n);
        let mut mixed = self.blocks[b].mixed;
        for _ in 0..n - self.blocks[b].first {
            mixed &= mixed - 1;
        }
        let mut i = self.blocks[0].mixed;
        for _ in 1..b {
            i &= i - 1;
        }
        if mixed == 0 || i == 0 {
            return None;
        }
        let (i, j) = (place(i.trailing_zeros() as usize), place(mixed.trailing_zeros() as usize));
        // (A leaf may reach past the buffer.)
        let at = |k: usize| ((i[k] * 16 + j[k] * 4) as f32 + random[k + 1] * 4.0).min(CHUNK as f32) - APRON as f32 - 0.5;
        Some(Vec3::new(at(0), at(1), at(2)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use atlas_voxel::{Material, Sample, VoxelBuffer};

    /// The chunks the game has: the clamps go by [`CHUNK`].
    const SIZES: [usize; 1] = [CHUNK];

    fn masks(size: usize, solid: impl Fn(Vec3) -> bool) -> Masks {
        Masks::of_buffer(&VoxelBuffer::from_fn(size, |x, y, z| if solid(Vec3::new(x as f32, y as f32, z as f32)) { Sample::new(255, Material::Stone) } else { Sample::AIR }))
    }

    fn blobs(size: usize, seed: u32, n: usize) -> Masks {
        let mut s = seed;
        let mut next = move || {
            s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (s >> 8) as f32 / (1 << 24) as f32
        };
        let scale = size as f32 / 64.0;
        let balls: Vec<(Vec3, f32)> = (0..n).map(|_| (Vec3::new(next(), next(), next()) * size as f32, (1.0 + next() * 12.0) * scale)).collect();
        masks(size, |p| balls.iter().any(|b| b.0.distance(p) < b.1))
    }

    /// Every line stops where the samples say, walked a cube at a time.
    #[test]
    fn lines_stop_where_the_samples_say() {
        for size in SIZES {
            let (mut stopped, mut passed) = (0, 0);
            let cells = (size - 2 * APRON) as f32;
            for seed in 1..9 {
                let masks = blobs(size, seed, seed as usize * 4);
                let words = Words::of(&masks);
                let mut s = seed;
                let mut next = || {
                    s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    (s >> 8) as f32 / (1 << 24) as f32
                };
                for _ in 0..4000 {
                    let (a, b) = (Vec3::new(next(), next(), next()) * cells, Vec3::new(next(), next(), next()) * cells);
                    let (d, length) = ((b - a).normalize(), a.distance(b));
                    let pass = words.pass(a, d, length, true);
                    // In small steps: a cube only grazed may go either way.
                    let deep = |by: f32| (0..(length * 40.0) as usize).any(|i| {
                        let p = a + d * (i as f32 / 40.0) + 2.5;
                        let c = p.as_uvec3();
                        let f = p - p.floor();
                        masks.row(c.y as usize, c.z as usize) >> c.x & 1 != 0 && f.min(1.0 - f).min_element() > by
                    });
                    let near = || (0..=(length * 40.0) as usize + 1).any(|i| (0..8).any(|k| {
                        let off = Vec3::new((k & 1) as f32, (k >> 1 & 1) as f32, (k >> 2) as f32) * 0.1 - 0.05;
                        let c = (a + d * (i as f32 / 40.0) + 2.5 + off).as_uvec3().min(UVec3::splat(size as u32 - 1));
                        masks.row(c.y as usize, c.z as usize) >> c.x & 1 != 0
                    }));
                    if deep(0.05) {
                        assert!(pass.stops, "{size} a side: {a} to {b} passes rock");
                        stopped += 1;
                    } else if !near() {
                        assert!(!pass.stops, "{size} a side: {a} to {b} stops in air");
                        passed += 1;
                    }
                }
            }
            assert!(stopped > 1000 && passed > 1000, "{size} a side: {stopped} {passed}");
        }
    }

    #[test]
    fn it_holds_every_sample() {
        for size in SIZES {
            for seed in 1..6 {
                let masks = blobs(size, seed * 11, 3 * seed as usize);
                let words = Words::of(&masks);
                let n = size as u32;
                for i in 0..n * n * n {
                    let s = UVec3::new(i % n, i / n % n, i / (n * n));
                    assert_eq!(words.solid(s), masks.row(s.y as usize, s.z as usize) >> s.x & 1 != 0, "{size} a side: {s}");
                }
            }
        }
    }

    /// A buffer smaller than the tree is repeated on to its edge: rock stays rock, and what has
    /// no sample of the buffer makes no leaf.
    #[test]
    fn past_the_buffer_nothing_costs() {
        for size in SIZES {
            let rock = Words::of(&masks(size, |_| true));
            assert_eq!(rock.bytes(), size_of::<Block>(), "{size} a side");
            assert!(rock.solid(UVec3::splat(63)), "{size} a side");
            // A floor: one layer of leaves, as many a side as have a sample of the buffer.
            let floor = Words::of(&masks(size, |p| p.y < 17.0));
            assert_eq!(floor.leaves.len(), size.div_ceil(4).pow(2), "{size} a side");
        }
    }

    #[test]
    fn picks_lie_where_rock_and_air_mix() {
        for size in SIZES {
            let masks = blobs(size, 5, 6);
            let words = Words::of(&masks);
            for i in 0..500 {
                let r = |k: u32| (i as f32 * 0.618_034 * (k + 1) as f32).fract();
                let p = words.pick([r(0), r(1), r(2), r(3)]).unwrap() + 2.5;
                let lo = (p / 4.0).floor().as_uvec3() * 4;
                let leaf = leaf(&masks, lo.to_array().map(|v| v as usize));
                assert!(leaf != 0 && leaf != u64::MAX, "{size} a side: {p}");
            }
            let air = Words::of(&blobs(size, 1, 0));
            assert!(air.pick([0.3; 4]).is_none() && air.bytes() == size_of::<Block>());
        }
    }
}
