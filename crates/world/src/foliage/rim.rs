//! The trees of a node that reach out of it into others, found without building it
//! (`docs/plans/object-visibility.md`).
//!
//! A node out of sight has no samples, and [`place`] needs them. But a tree needs only the
//! four columns round its root: those of the few candidates near enough are made, the rest
//! of the buffer is left air, and `place` does the rest. So what it finds is what the node
//! would have, to the bit, and nothing here decides where a tree stands.

use bevy_math::prelude::*;

use super::{cell_hash, forest, place, smoothstep, thinning, unit, Felled, Tree, CELL};
use crate::{edits::Overlay, generator::WorldGen, lod::NodeKey, noise::hash, terrain::CHUNK};
use atlas_voxel::VoxelBuffer;

/// The tallest kind at scale 1, and the farthest any reaches sideways from its root with its
/// canopy as wide as it is near by.
const TALL: f32 = 13.3;
const WIDE: f32 = 5.0;
/// How far under its root any goes: a far bush, drawn wide.
const DEEP: f32 = 3.6;

/// The trees rooted in `key` that may reach into one of `boxes`: all that do, and some near
/// them that don't. Canopies are drawn `wide` times as wide as near by; `margin` is kept
/// round them. `edits`: those over the node, as its buffer would have them.
pub fn reaching(gen: &WorldGen, key: NodeKey, boxes: &[(Vec3, Vec3)], wide: f32, margin: f32, edits: &Overlay, felled: &Felled) -> Vec<Tree> {
    let at = candidates(gen, key, boxes, wide, margin, felled);
    if at.is_empty() {
        return Vec::new();
    }
    let mut buffer = VoxelBuffer::new(CHUNK);
    let step = key.step();
    for p in at {
        let l = ((p - key.place().xz()) / key.spacing()).floor().as_ivec2();
        let from = key.sample_origin() + IVec3::new(l.x, 0, l.y) * step;
        let mut block = gen.fill(&gen.columns(from.xz(), step, [2, 2]), from.y, CHUNK);
        if edits.lays(step) {
            edits.lay_over_block(&mut block, from, [2, CHUNK, 2], step);
        }
        for (i, s) in block.into_iter().enumerate() {
            buffer.set(l.x as usize + i % 2, i / 2 % CHUNK, l.y as usize + i / (2 * CHUNK), s);
        }
    }
    place(gen, key, &buffer, felled)
}

/// Where the candidates are that may stand and reach: the generator's height says it, and what
/// `place` would keep on level ground (a slope only thins them).
fn candidates(gen: &WorldGen, key: NodeKey, boxes: &[(Vec3, Vec3)], wide: f32, margin: f32, felled: &Felled) -> Vec<Vec2> {
    let plants = &gen.params().plants;
    let (min, max) = (key.low(), key.high());
    // `place` keeps no tree whose ground is further from the generator's.
    let off = 1.5 + key.spacing();
    let thin = thinning(key.level);
    let lattice = (CELL * thin) as f32;
    let (c0, c1) = ((min.xz() / lattice).floor().as_ivec2() - 1, (max.xz() / lattice).floor().as_ivec2() + 1);
    let mut out = Vec::new();
    for cz in c0.y..=c1.y {
        for cx in c0.x..=c1.x {
            let cell = IVec2::new(cx, cz) * thin;
            let h = cell_hash(cell, gen.seed, 0x51ed);
            let jitter = Vec2::new(unit(h), unit(hash(h ^ 0x9e37))) * 0.7 + 0.15;
            // (Word for word as `place`: the last bit counts at a border.)
            let p = cell.as_vec2() * CELL as f32 + jitter * CELL as f32;
            let scale = 0.75 + 0.6 * unit(hash(h ^ 0x3c6e));
            let (side, tall) = (scale * WIDE * wide + margin, scale * TALL + margin);
            let inside = p.cmpge(min.xz()).all() && p.cmplt(max.xz()).all();
            // What a tree there may reach, its root anywhere from `low` to `high`.
            let reaches = |low: f32, high: f32| boxes.iter().any(|(lo, hi)| p.cmpge(lo.xz() - side).all() && p.cmple(hi.xz() + side).all() && low - DEEP - margin <= hi.y && high + tall >= lo.y);
            // Most are too far in: told before the generator is asked.
            if !inside || !reaches(min.y, max.y) || felled.contains(cell) {
                continue;
            }
            let shape = gen.shape(p.x, p.y);
            let (low, high) = ((shape.height - off).max(min.y), (shape.height + off).min(max.y));
            if low > high || !reaches(low, high) {
                continue;
            }
            let b = shape.biome;
            let flat = 1.0 - smoothstep(plants.tree_line.0, plants.tree_line.1, low);
            let open = (1.0 - 0.85 * b.plains) * (1.0 - 0.9 * b.savanna) * (1.0 - b.desert);
            let density = (forest(gen, p, low, 0.0, shape.rock).0 * open).max(0.95 * b.lush * flat * (1.0 - smoothstep(0.1, 0.4, shape.rock)));
            let density = density + (0.22 * flat - density) * b.tundra;
            let lone = (plants.lone_trees + plants.savanna_trees * b.savanna) * flat * (1.0 - b.desert) + plants.cacti * b.desert * flat;
            if unit(hash(h ^ 0x2545)) < density * plants.forest_density + lone {
                out.push(p);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{edits::EditStore, lod::{node_buffer, BoundsCache}};
    use atlas_voxel::{size::{level_as_wide, units, PER_UNIT}, Sample};

    /// What a node's few columns say is what the whole node says, dug ground too: every tree
    /// found is one of its own, and each that stands near a side is found.
    #[test]
    fn its_columns_alone_tell_a_nodes_trees_at_the_rim() {
        let gen = WorldGen::default();
        let mut edits = EditStore::default();
        // A trench through the woods, a unit or two under the grass.
        let samples = |v: i32| (v as f32 * PER_UNIT) as i32;
        for x in samples(-1000)..samples(-600) {
            for z in samples(-200)..samples(-190) {
                let y = samples(gen.shape(units(x), units(z)).height as i32);
                (y - samples(1)..y + samples(3)).for_each(|y| edits.set(IVec3::new(x, y, z), Sample::AIR));
            }
        }
        let (mut near, mut all) = (0, 0);
        for level in 0..=level_as_wide(2) {
            let at = NodeKey::at(Vec3::new(-795.0, gen.shape(-795.0, -194.0).height, -194.0), level);
            for i in 0..27 {
                let key = NodeKey { level, index: at.index + IVec3::new(i % 3, i / 3 % 3, i / 9) - 1 };
                let lo = key.sample_origin();
                let over = edits.overlay(lo, lo + CHUNK as i32 * key.step());
                let Some(buffer) = node_buffer(key, &gen, &over, &BoundsCache::default()) else { continue };
                let whole = place(&gen, key, &buffer, &Felled::default());
                let (min, max) = (key.low(), key.high());
                let beside = [(max.with_y(min.y).with_z(min.z), max + 60.0)];
                let got = reaching(&gen, key, &beside, 1.0, 0.0, &over, &Felled::default());
                assert!(got.iter().all(|t| whole.contains(t)), "{key:?} has no such tree");
                for t in whole.iter().filter(|t| t.root.x > max.x - 3.0) {
                    assert!(got.contains(t), "{key:?}: {t:?} isn't found");
                    near += 1;
                }
                all += whole.len();
            }
        }
        assert!(near > 10 && all > 10 * near, "{near} of {all} trees stand by the side: too few to tell");
    }
}
