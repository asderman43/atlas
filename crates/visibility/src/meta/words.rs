//! A chunk's solid samples as a tree of words, four a side at each step: exact, and only
//! where rock and air mix.
//!
//! The 64³ samples split into 4³ blocks of 16, those into 4³ of 4, those into 4³
//! samples. A block has a bit for each of its 64 parts: all rock; and one: some of
//! each. Only parts with some of each go on. All rock and all air cost nothing below the
//! block they are in, so a chunk costs what its surface does: 8 bytes for each 4³ samples
//! it passes through.
//!
//! A line steps by the largest block that is all air. It stops in the first sample that
//! is solid, taken as a cube round it: half a cell from the mesh at most.

use bevy_math::{prelude::*, Vec3A};

use atlas_mesh::Masks;
use atlas_voxel::APRON;

use super::{cube::Cube, Meta, Pass};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct Block {
    rock: u64,
    mixed: u64,
    /// Its first mixed part, in the blocks or the leaves; the others follow.
    first: u32,
}

#[derive(PartialEq, Eq)]
pub struct Words {
    /// The first is the whole chunk.
    blocks: Box<[Block]>,
    /// 4³ samples each, a bit: solid.
    leaves: Box<[u64]>,
}

/// The 4³ samples from `lo` on.
fn leaf(masks: &Masks, lo: [usize; 3]) -> u64 {
    let mut out = 0;
    for i in 0..16 {
        out |= (masks.row(lo[1] + (i & 3), lo[2] + (i >> 2)) >> lo[0] & 15) << (4 * i);
    }
    out
}

/// A line (`d`) from `from`, in a leaf's own samples, through the part of it between the
/// corners `within` (from the eye): whether it stops at a solid one, and whether it meets the
/// surface, as [`Meta::pass`] has it.
fn in_leaf(leaf: u64, from: Vec3, d: Vec3, within: (Vec3, Vec3)) -> (bool, bool) {
    let inverse = d.recip();
    let (p, q) = (within.0 * inverse, within.1 * inverse);
    let all = |v: Vec3, of: f32| Vec3::select(d.cmpeq(Vec3::ZERO), Vec3::splat(of), v);
    let mut t = all(p.min(q), 0.0).max_element().max(0.0);
    let end = all(p.max(q), f32::INFINITY).min_element();
    let up = Vec3::select(d.cmpgt(Vec3::ZERO), Vec3::ONE, Vec3::ZERO);
    let mut skims = false;
    // No more than ten samples lie along a line through 4 x 4 x 4.
    for _ in 0..12 {
        let p = (from + d * (t + 1e-3)).clamp(Vec3::ZERO, Vec3::splat(3.999));
        let c = p.floor();
        let i = c.x as u32 | (c.y as u32) << 2 | (c.z as u32) << 4;
        if leaf >> i & 1 != 0 {
            return (true, true);
        }
        let out = all((c + up - from) * inverse, f32::INFINITY).min_element();
        skims |= c.y > 0.0 && leaf >> (i - 4) & 1 != 0 && p.y.min(from.y + d.y * out) - c.y < 0.5;
        t = out.max(t + 1e-3);
        if t >= end {
            break;
        }
    }
    (false, skims)
}

fn place(i: usize) -> [usize; 3] {
    [i & 3, i >> 2 & 3, i >> 4]
}

impl Words {
    /// Whether a sample of the chunk's buffer is solid.
    pub fn solid(&self, s: UVec3) -> bool {
        let part = |shift: u32| (s.x >> shift & 3 | (s.y >> shift & 3) << 2 | (s.z >> shift & 3) << 4) as u64;
        let nth = |b: &Block, i: u64| (b.first + (b.mixed & ((1 << i) - 1)).count_ones()) as usize;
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
}

impl Meta for Words {
    fn of(masks: &Masks) -> Self {
        let mut blocks = vec![Block::default()];
        let mut leaves = Vec::new();
        for i in 0..64 {
            let at = place(i).map(|v| v * 16);
            let mut block = Block { first: leaves.len() as u32, ..Block::default() };
            for j in 0..64 {
                let p = place(j);
                match leaf(masks, [at[0] + p[0] * 4, at[1] + p[1] * 4, at[2] + p[2] * 4]) {
                    0 => {}
                    u64::MAX => block.rock |= 1 << j,
                    some => {
                        block.mixed |= 1 << j;
                        leaves.push(some);
                    }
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

    fn bytes(&self) -> usize {
        self.blocks.len() * size_of::<Block>() + self.leaves.len() * 8
    }

    fn pass(&self, a: Vec3, d: Vec3, length: f32, inside: bool) -> Pass {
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
        let mut t = 0.0f32;
        let mut skims = false;
        // The leaf and the block last stepped through: the next step is mostly there too.
        let (mut in_block, mut block) = (64, Block::default());
        let (mut in_leaf, mut leaf) = (64, 0u64);
        while t < length {
            let p = (a + d * (t + 1e-3)).clamp(Vec3A::splat(64.0), Vec3A::splat(127.999));
            let [x, y, z] = p.to_array().map(f32::to_bits);
            let i = x >> 21 & 3 | (y >> 21 & 3) << 2 | (z >> 21 & 3) << 4;
            let mut bits = 21;
            let mut rock = root.rock >> i & 1 != 0;
            if root.mixed >> i & 1 != 0 {
                if i != in_block {
                    (in_block, in_leaf) = (i, 64);
                    block = blocks[(root.first + (root.mixed & ((1 << i) - 1)).count_ones()) as usize];
                }
                let j = x >> 19 & 3 | (y >> 19 & 3) << 2 | (z >> 19 & 3) << 4;
                bits = 19;
                rock = block.rock >> j & 1 != 0;
                if block.mixed >> j & 1 != 0 {
                    if j != in_leaf {
                        in_leaf = j;
                        leaf = leaves[(block.first + (block.mixed & ((1 << j) - 1)).count_ones()) as usize];
                    }
                    rock = leaf >> (x >> 17 & 3 | (y >> 17 & 3) << 2 | (z >> 17 & 3) << 4) & 1 != 0;
                    bits = 17;
                }
            }
            if rock {
                let at_once = t == 0.0;
                return Pass { meets: skims || !(at_once && inside), stops: true, at_once, at: t };
            }
            let mask = u32::MAX << bits;
            let edge = Vec3A::new(f32::from_bits(x & mask), f32::from_bits(y & mask), f32::from_bits(z & mask)) + up * (1u32 << (bits - 17)) as f32;
            let out = Vec3A::select(still, Vec3A::INFINITY, (edge - a) * inverse).min_element();
            // The mesh stands up to a cell over its highest sample, the cube half: a line
            // through the half between meets it, though it may go on.
            if bits == 17 && !skims && p.y.min(a.y + d.y * out) - f32::from_bits(y & mask) < 0.5 {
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

    fn shade(&self, cube: &mut Cube, lo: Vec3, cell: f32) -> Option<bool> {
        let (first, last) = (lo, lo + super::CELLS as f32 * cell);
        // The samples `s..s + n`, as cubes, within the chunk's own cells.
        let corner = |s: [usize; 3]| lo + (Vec3::from(s.map(|v| v as f32)) - APRON as f32 - 0.5) * cell;
        let place_of = |s: [usize; 3], n: usize| (corner(s).max(first), corner(s.map(|v| v + n)).min(last));
        let eye = (-lo / cell + APRON as f32 + 0.5).to_array();
        // The four parts of a block along an axis, the nearest to the eye first.
        let order = |axis: usize, at: usize, n: usize| {
            let e = ((eye[axis] - at as f32) / n as f32).floor().clamp(0.0, 3.0) as i32;
            let mut out = [0, 1, 2, 3];
            out.sort_unstable_by_key(|k: &usize| (*k as i32 - e).abs());
            out
        };
        let each = |at: [usize; 3], n: usize, of: u64, f: &mut dyn FnMut(usize, [usize; 3])| {
            let [xs, ys, zs] = [order(0, at[0], n), order(1, at[1], n), order(2, at[2], n)];
            for z in zs {
                for y in ys {
                    if of >> (4 * y + 16 * z) & 15 == 0 {
                        continue;
                    }
                    for x in xs {
                        let i = x + 4 * y + 16 * z;
                        if of >> i & 1 != 0 {
                            f(i, [at[0] + x * n, at[1] + y * n, at[2] + z * n]);
                        }
                    }
                }
            }
        };
        let mut any = false;
        let nth = |b: &Block, i: usize| (b.first + (b.mixed & ((1u64 << i) - 1)).count_ones()) as usize;
        let root = &self.blocks[0];
        each([0; 3], 16, root.rock | root.mixed, &mut |i, at| {
            let (a, b) = place_of(at, 16);
            if a.cmpge(b).any() {
                return;
            }
            if root.rock >> i & 1 != 0 {
                any |= cube.meets(a, b, true);
                return;
            }
            if !cube.meets(a, b, false) {
                return;
            }
            let block = &self.blocks[nth(root, i)];
            each(at, 4, block.rock | block.mixed, &mut |j, at| {
                let (a, b) = place_of(at, 4);
                if a.cmpge(b).any() {
                    return;
                }
                if block.rock >> j & 1 != 0 {
                    any |= cube.meets(a, b, true);
                    return;
                }
                let leaf = self.leaves[nth(block, j)];
                let from = Vec3::from(eye) - Vec3::from(at.map(|v| v as f32));
                cube.each_line(a, b, |d| {
                    let (stops, meets) = in_leaf(leaf, from, d, (a / cell, b / cell));
                    any |= meets;
                    stops
                });
            });
        });
        Some(any)
    }

    fn rows(&self) -> Option<Box<[u64]>> {
        let mut out = vec![0u64; 64 * 64];
        let mut leaf_at = |at: [usize; 3], leaf: u64| {
            for i in 0..16 {
                out[at[1] + (i & 3) + 64 * (at[2] + (i >> 2))] |= (leaf >> (4 * i) & 15) << at[0];
            }
        };
        let (mut next, root) = (1, &self.blocks[0]);
        for i in 0..64 {
            let mixed = root.mixed >> i & 1 != 0;
            let block = if mixed { self.blocks[next] } else { Block { rock: if root.rock >> i & 1 != 0 { u64::MAX } else { 0 }, ..Block::default() } };
            next += mixed as usize;
            let mut leaf = block.first as usize;
            for j in 0..64 {
                let (a, b) = (place(i), place(j));
                let at = [0, 1, 2].map(|k| a[k] * 16 + b[k] * 4);
                if block.rock >> j & 1 != 0 {
                    leaf_at(at, u64::MAX);
                } else if block.mixed >> j & 1 != 0 {
                    leaf_at(at, self.leaves[leaf]);
                    leaf += 1;
                }
            }
        }
        Some(out.into())
    }

    fn solid_by(&self, p: Vec3, _masks: Option<&Masks>) -> bool {
        let c = (p + APRON as f32).floor().as_ivec3().clamp(IVec3::ZERO, IVec3::splat(62)).as_uvec3();
        (0..8).any(|i| self.solid(c + UVec3::new(i & 1, i >> 1 & 1, i >> 2)))
    }

    fn cut_by(&self, p: Vec3, _masks: Option<&Masks>) -> Option<bool> {
        let c = (p + APRON as f32).floor().as_ivec3().clamp(IVec3::ZERO, IVec3::splat(62)).as_uvec3();
        let solid = (0..8).filter(|i| self.solid(c + UVec3::new(i & 1, i >> 1 & 1, i >> 2))).count();
        Some((1..8).contains(&solid))
    }

    fn pick(&self, random: [f32; 4]) -> Option<Vec3> {
        if self.leaves.is_empty() {
            return None;
        }
        // A leaf, by the block that holds it.
        let n = (random[0] * self.leaves.len() as f32) as u32;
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
        let at = |k: usize| (i[k] * 16 + j[k] * 4) as f32 + random[k + 1] * 4.0 - APRON as f32 - 0.5;
        Some(Vec3::new(at(0), at(1), at(2)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use atlas_voxel::{Material, Sample, VoxelBuffer};

    fn blobs(seed: u32, n: usize) -> Masks {
        let mut s = seed;
        let mut next = move || {
            s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (s >> 8) as f32 / (1 << 24) as f32
        };
        let balls: Vec<(Vec3, f32)> = (0..n).map(|_| (Vec3::new(next(), next(), next()) * 64.0, 1.0 + next() * 12.0)).collect();
        let solid = |p: Vec3| balls.iter().any(|b| b.0.distance(p) < b.1);
        Masks::of_buffer(&VoxelBuffer::from_fn(64, |x, y, z| if solid(Vec3::new(x as f32, y as f32, z as f32)) { Sample::new(255, Material::Stone) } else { Sample::AIR }))
    }

    /// Every line stops where the samples say, walked a cube at a time.
    #[test]
    fn lines_stop_where_the_samples_say() {
        let (mut stopped, mut passed) = (0, 0);
        for seed in 1..9 {
            let masks = blobs(seed, seed as usize * 4);
            let words = Words::of(&masks);
            let mut s = seed;
            let mut next = || {
                s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (s >> 8) as f32 / (1 << 24) as f32
            };
            for _ in 0..4000 {
                let (a, b) = (Vec3::new(next(), next(), next()) * 60.0, Vec3::new(next(), next(), next()) * 60.0);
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
                    let c = (a + d * (i as f32 / 40.0) + 2.5 + off).as_uvec3().min(UVec3::splat(63));
                    masks.row(c.y as usize, c.z as usize) >> c.x & 1 != 0
                }));
                if deep(0.05) {
                    assert!(pass.stops, "{a} to {b} passes rock");
                    stopped += 1;
                } else if !near() {
                    assert!(!pass.stops, "{a} to {b} stops in air");
                    passed += 1;
                }
            }
        }
        assert!(stopped > 1000 && passed > 1000, "{stopped} {passed}");
    }

    #[test]
    fn it_holds_every_sample() {
        for seed in 1..6 {
            let masks = blobs(seed * 11, 3 * seed as usize);
            let words = Words::of(&masks);
            let rows = words.rows().unwrap();
            for i in 0..64 * 64 * 64u32 {
                let s = UVec3::new(i & 63, i >> 6 & 63, i >> 12);
                assert_eq!(rows[(s.y + 64 * s.z) as usize] >> s.x & 1 != 0, words.solid(s), "{s}");
                assert_eq!(words.solid(s), masks.row(s.y as usize, s.z as usize) >> s.x & 1 != 0, "{s}");
            }
        }
    }

    #[test]
    fn picks_lie_where_rock_and_air_mix() {
        let masks = blobs(5, 6);
        let words = Words::of(&masks);
        for i in 0..500 {
            let r = |k: u32| (i as f32 * 0.618_034 * (k + 1) as f32).fract();
            let p = words.pick([r(0), r(1), r(2), r(3)]).unwrap() + 2.5;
            let lo = (p / 4.0).floor().as_uvec3() * 4;
            let leaf = leaf(&masks, lo.to_array().map(|v| v as usize));
            assert!(leaf != 0 && leaf != u64::MAX, "{p}");
        }
        let air = Words::of(&blobs(1, 0));
        assert!(air.pick([0.3; 4]).is_none() && air.bytes() == size_of::<Block>());
    }
}
