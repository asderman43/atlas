//! Where trees grow (`docs/foliage.md`): a pure function of world position,
//! like the generator, so every LOD node, every rebuild and every reload
//! agrees without storing anything but the trees felled.
//!
//! One candidate per [`CELL`]-unit cell, jittered. A forest field decides
//! which stand, from climate and terrain, as real forests do: a slow
//! moisture field, wetter near lakes, rivers and the sea; thinning toward
//! the tree line and on steep or rocky ground; clearings cut by a second,
//! faster field. Its edge is a short ramp, so forests have edges rather
//! than fading out, and meadows keep a few lone trees.
//!
//! The ground is the node's own buffer (generator + edits), so a tree
//! stands on what is drawn: dig under it and it goes; a tree needs grass at
//! its root and the generator's surface there (no trees on cave floors or
//! on what you built). Coarse nodes keep a lattice subset of the
//! candidates, at most `(60·4/CELL)²` per node: the same trees as near,
//! fewer, drawn wider.

use std::sync::Arc;

use bevy::{platform::collections::HashSet, prelude::*};

use super::{
    generator::{Biome, WorldGen},
    lod::NodeKey,
    noise::{fbm2, hash, perlin2},
};
use crate::voxel_terrain::isosurface::{dual::crossing_t, Material, VoxelBuffer};

/// Candidate cell size, in world units.
pub const CELL: i32 = 6;

/// Heights where forests thin out, to none at the top.
pub const TREE_LINE: (f32, f32) = (95.0, 160.0);

/// The kinds of tree.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Kind {
    /// Round canopy clusters: valleys and meadows.
    Broadleaf,
    /// Stacked cones: slopes and high ground.
    Conifer,
    /// Pale thin trunks: shores.
    Birch,
    /// Bare and dead: rare, high and exposed.
    Snag,
    /// A canopy blob on the ground: forest edges.
    Bush,
    /// A green column with arms: deserts (`docs/biomes.md`).
    Cactus,
    /// A flat umbrella crown on a forked trunk: savanna.
    Acacia,
}

/// A tree that stands.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tree {
    /// Its candidate cell (what felling records).
    pub cell: IVec2,
    /// Its root, in world units, on the ground.
    pub root: Vec3,
    pub kind: Kind,
    /// Size factor, about 0.6–1.4.
    pub scale: f32,
    /// Rotation about the vertical, radians.
    pub yaw: f32,
    /// Lean of the trunk's top, as a horizontal offset per unit of height.
    pub lean: Vec2,
    /// Canopy colour variation, -1 to 1.
    pub tint: f32,
    /// How dry its leaves are, 0 (green) to 1 (straw): savanna and plains.
    pub dry: f32,
    /// How far its leaves have turned, 0 to 1 (cool, moist land).
    pub autumn: f32,
}

impl Tree {
    /// Its height, in world units.
    pub fn height(&self) -> f32 {
        self.scale
            * match self.kind {
                Kind::Broadleaf => 9.0,
                Kind::Conifer => 13.0,
                Kind::Birch => 10.0,
                Kind::Snag => 8.0,
                Kind::Bush => 2.2,
                Kind::Cactus => 3.6,
                Kind::Acacia => 7.5,
            }
    }

    /// The trunk's radius, for felling and the character (0: none).
    pub fn trunk(&self) -> f32 {
        self.scale
            * match self.kind {
                Kind::Broadleaf => 0.4,
                Kind::Conifer => 0.35,
                Kind::Birch => 0.25,
                Kind::Snag => 0.3,
                Kind::Bush => 0.0,
                Kind::Cactus => 0.32,
                Kind::Acacia => 0.3,
            }
    }
}

/// Felled trees' cells: gone for good (saved).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Felled(pub Arc<HashSet<IVec2>>);

impl Felled {
    pub fn contains(&self, cell: IVec2) -> bool {
        self.0.contains(&cell)
    }

    pub fn insert(&mut self, cell: IVec2) -> bool {
        Arc::make_mut(&mut self.0).insert(cell)
    }
}

/// How much of the candidate lattice a node at `level` keeps: every
/// `thin`th cell each way.
pub fn thinning(level: u8) -> i32 {
    1 << level.saturating_sub(2)
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn unit(h: u32) -> f32 {
    (h >> 8) as f32 / (1u32 << 24) as f32
}

fn cell_hash(cell: IVec2, seed: u32, salt: u32) -> u32 {
    hash((cell.x as u32).wrapping_mul(0x8da6_b343) ^ (cell.y as u32).wrapping_mul(0xd816_3841) ^ hash(seed ^ salt))
}

/// The forest field at `p`, 0 (no forest) to 1 (closed forest), and the
/// share of conifers there. `height` is the ground's, `above` its height
/// over the water level, `slope` its gradient (rise per unit).
pub fn forest(seed: u32, p: Vec2, height: f32, above: f32, slope: f32, rock: f32) -> (f32, f32) {
    // Moisture: slow, and wetter within a walk of water.
    let wet = 0.5 + 0.55 * fbm2(p.x / 900.0, p.y / 900.0, 3, seed + 401);
    let shore = 0.15 * smoothstep(12.0, 3.0, above);
    // Altitude: up to the tree line.
    let high = smoothstep(TREE_LINE.0, TREE_LINE.1, height);
    let moisture = wet + shore - 0.6 * high;
    // Clearings, a few hundred units across.
    let clear = smoothstep(-0.5, -0.32, perlin2(p.x / 150.0, p.y / 150.0, seed + 409));
    let ground = smoothstep(0.75, 0.4, slope) * (1.0 - smoothstep(0.1, 0.4, rock));
    let f = smoothstep(0.5, 0.56, moisture) * clear * ground * (1.0 - high);
    // Conifers take over up high, and on the slopes.
    let conifer = smoothstep(45.0, 110.0, height).max(0.7 * smoothstep(0.3, 0.6, slope)).max(0.25 * smoothstep(0.55, 0.9, wet));
    (f, conifer)
}

/// The ground of a buffer column (sample `x, z`): its top surface in
/// buffer units, and the material under it. `None` if the column is solid
/// at the buffer's top (the ground goes on above) or has no ground.
fn column_top(buffer: &VoxelBuffer, x: usize, z: usize) -> Option<(f32, Material)> {
    let n = buffer.size();
    if buffer.get(x, n - 1, z).is_solid() {
        return None;
    }
    for y in (0..n - 1).rev() {
        let s = buffer.get(x, y, z);
        if s.is_solid() {
            let above = buffer.get(x, y + 1, z).density();
            let t = crossing_t(s.density(), above);
            return Some((y as f32 + t, s.material()));
        }
    }
    None
}

/// The trees standing in node `key`, whose buffer (generator + edits) is
/// `buffer`: those whose root lies in its owned cells.
pub fn place(gen: &WorldGen, key: NodeKey, buffer: &VoxelBuffer, felled: &Felled) -> Vec<Tree> {
    let (min, max) = (key.min(), key.max());
    let (origin, step) = (key.sample_origin(), key.step());
    let thin = thinning(key.level);
    let lattice = CELL * thin;
    let n = buffer.size();
    let seed = gen.seed;
    let mut trees = Vec::new();
    // The cells on the lattice whose jittered points can fall in the node.
    let (c0, c1) = (min.xz().div_euclid(IVec2::splat(lattice)) - 1, max.xz().div_euclid(IVec2::splat(lattice)) + 1);
    for cz in c0.y..=c1.y {
        for cx in c0.x..=c1.x {
            let cell = IVec2::new(cx, cz) * thin;
            let h = cell_hash(cell, seed, 0x51ed);
            let jitter = Vec2::new(unit(h), unit(hash(h ^ 0x9e37))) * 0.7 + 0.15;
            let p = cell.as_vec2() * CELL as f32 + jitter * CELL as f32;
            if p.x < min.x as f32 || p.x >= max.x as f32 || p.y < min.z as f32 || p.y >= max.z as f32 {
                continue;
            }
            if felled.contains(cell) {
                continue;
            }
            // The ground: the four buffer columns round it.
            let l = (p - origin.xz().as_vec2()) / step as f32;
            let (i, k) = (l.x.floor() as usize, l.y.floor() as usize);
            if i + 1 >= n || k + 1 >= n {
                continue;
            }
            let Some(tops) = [(0, 0), (1, 0), (0, 1), (1, 1)].iter().map(|&(a, b)| column_top(buffer, i + a, k + b)).collect::<Option<Vec<_>>>() else {
                continue;
            };
            // On grass; on sand only in the desert, snow in the tundra
            // (checked once the generator is asked).
            let ground = tops[0].1;
            if tops.iter().any(|t| t.1 != ground) || !matches!(ground, Material::Grass | Material::Sand | Material::Snow) {
                continue;
            }
            let f = l - Vec2::new(i as f32, k as f32);
            let y = |j: usize| tops[j].0;
            let local = (y(0) * (1.0 - f.x) + y(1) * f.x) * (1.0 - f.y) + (y(2) * (1.0 - f.x) + y(3) * f.x) * f.y;
            let root_y = origin.y as f32 + local * step as f32;
            if root_y < min.y as f32 || root_y >= max.y as f32 {
                continue;
            }
            // Rise per unit (buffer units are steps both ways).
            let gx = (y(1) - y(0) + y(3) - y(2)) / 2.0;
            let gz = (y(2) - y(0) + y(3) - y(1)) / 2.0;
            let slope = (gx * gx + gz * gz).sqrt();
            let r = unit(hash(h ^ 0x2545));
            // Most cells fail here, before the generator is asked.
            if slope > 0.75 {
                continue;
            }
            let shape = gen.shape(p.x, p.y);
            // The generator's surface: not a cave floor, not what was built.
            if (root_y - shape.height).abs() > 1.5 + step as f32 {
                continue;
            }
            let above = root_y - shape.water;
            if above < 1.0 {
                continue;
            }
            let b = shape.biome;
            match ground {
                Material::Sand if b.desert < 0.5 => continue,
                Material::Snow if b.tundra < 0.5 => continue,
                _ => {}
            }
            let (density, conifer) = forest(seed, p, root_y, above, slope, shape.rock);
            let high = smoothstep(TREE_LINE.0, TREE_LINE.1, root_y);
            let flat = smoothstep(0.75, 0.3, slope) * (1.0 - high);
            // Biomes (`docs/biomes.md`): plains and savanna open up, wet
            // country closes into forest, the tundra keeps a thin taiga,
            // the desert only cacti.
            let open = (1.0 - 0.85 * b.plains) * (1.0 - 0.9 * b.savanna) * (1.0 - b.desert);
            let density = (density * open).max(0.95 * b.lush * flat * (1.0 - smoothstep(0.1, 0.4, shape.rock)));
            let density = lerp(density, 0.22 * flat, b.tundra);
            // Lone trees in the meadows, where the forest field is low;
            // more on the savanna, cacti in the desert.
            let lone = (0.012 + 0.03 * b.savanna) * flat * (1.0 - b.desert) + 0.035 * b.desert * flat;
            let keep = density * 0.9 + lone;
            if r >= keep {
                continue;
            }
            let k = unit(hash(h ^ 0x7f4a));
            let edge = density < 0.6 && density > 0.02;
            let kind = if ground == Material::Sand {
                Kind::Cactus
            } else if k < 0.85 * b.savanna {
                Kind::Acacia
            } else if b.tundra > 0.5 {
                if k < 0.06 { Kind::Snag } else { Kind::Conifer }
            } else if edge && k < 0.3 {
                Kind::Bush
            } else if k < 0.03 + 0.12 * high {
                Kind::Snag
            } else if k < 0.6 * smoothstep(7.0, 2.5, above) {
                Kind::Birch
            } else if unit(hash(h ^ 0x1234)) < conifer {
                Kind::Conifer
            } else {
                Kind::Broadleaf
            };
            let s = unit(hash(h ^ 0x3c6e));
            // Smaller toward the tree line and the edges.
            let scale = (0.75 + 0.6 * s) * (1.0 - 0.4 * high) * (0.85 + 0.15 * density.min(1.0) / 1.0);
            let a = unit(hash(h ^ 0x4b1d)) * std::f32::consts::TAU;
            let lean = Vec2::new(a.cos(), a.sin()) * 0.06 * unit(hash(h ^ 0x6a09));
            trees.push(Tree {
                cell,
                root: Vec3::new(p.x, root_y, p.y),
                kind,
                scale,
                yaw: unit(hash(h ^ 0x5be0)) * std::f32::consts::TAU,
                lean,
                tint: unit(hash(h ^ 0x0f0f)) * 2.0 - 1.0,
                dry: (b.savanna + 0.5 * b.plains).min(1.0),
                autumn: b.autumn,
            });
        }
    }
    trees
}

/// Grass tuft spacing, in world units.
pub const TUFT: f32 = 1.25;

/// A tuft of grass blades, or flowers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tuft {
    /// Its root, on the ground, in world units.
    pub root: Vec3,
    /// Blade height, in world units.
    pub height: f32,
    pub yaw: f32,
    /// Colour variation, -1 to 1.
    pub tint: f32,
    /// A flower's colour index (0–3), if it is one.
    pub flower: Option<u8>,
    /// How dry the blades are, 0 (green) to 1 (straw): savanna and plains.
    pub dry: f32,
    /// A cluster of glowing cave mushrooms instead, of this hue (0–2).
    pub glow: Option<u8>,
}

/// The grass tufts of level-0 node `key` (buffer `buffer`, generator +
/// edits): on grass ground above the water, the denser where the ground
/// is flatter, with a few flowers. Near the camera only (the window and
/// the ring round it).
pub fn grass(gen: &WorldGen, key: NodeKey, buffer: &VoxelBuffer) -> Vec<Tuft> {
    if key.level != 0 {
        return Vec::new();
    }
    let (min, max) = (key.min(), key.max());
    let origin = key.sample_origin();
    let n = buffer.size();
    let seed = gen.seed;
    // The ground's top per buffer column, once.
    let tops: Vec<Option<(f32, Material)>> = (0..n * n).map(|j| column_top(buffer, j % n, j / n)).collect();
    // The water level per 6-unit block (the generator is slow per tuft).
    let mut water: bevy::platform::collections::HashMap<IVec2, (f32, Biome)> = Default::default();
    let mut tufts = Vec::new();
    let (c0, c1) = ((min.xz().as_vec2() / TUFT).floor().as_ivec2(), (max.xz().as_vec2() / TUFT).ceil().as_ivec2());
    for cz in c0.y..c1.y {
        for cx in c0.x..c1.x {
            let cell = IVec2::new(cx, cz);
            let h = cell_hash(cell, seed, 0x9a55);
            let p = (cell.as_vec2() + Vec2::new(unit(h), unit(hash(h ^ 0x77))) * 0.9 + 0.05) * TUFT;
            if p.x < min.x as f32 || p.x >= max.x as f32 || p.y < min.z as f32 || p.y >= max.z as f32 {
                continue;
            }
            let l = p - origin.xz().as_vec2();
            let (i, k) = (l.x.floor() as usize, l.y.floor() as usize);
            if i + 1 >= n || k + 1 >= n {
                continue;
            }
            let at = |a: usize, b: usize| tops[(i + a) + n * (k + b)];
            let (Some(t00), Some(t10), Some(t01), Some(t11)) = (at(0, 0), at(1, 0), at(0, 1), at(1, 1)) else { continue };
            if [t00, t10, t01, t11].iter().any(|t| t.1 != Material::Grass) {
                continue;
            }
            let f = l - Vec2::new(i as f32, k as f32);
            let y = (t00.0 * (1.0 - f.x) + t10.0 * f.x) * (1.0 - f.y) + (t01.0 * (1.0 - f.x) + t11.0 * f.x) * f.y + origin.y as f32;
            if y < min.y as f32 || y >= max.y as f32 {
                continue;
            }
            let slope = Vec2::new(t10.0 - t00.0 + t11.0 - t01.0, t01.0 - t00.0 + t11.0 - t10.0).length() / 2.0;
            let r = unit(hash(h ^ 0x3131));
            // Thinner on slopes, and in patches.
            let patch = 0.65 + 0.35 * perlin2(p.x / 23.0, p.y / 23.0, seed + 421);
            if r > patch * (1.0 - smoothstep(0.35, 0.8, slope)) {
                continue;
            }
            let block = (p / CELL as f32).floor().as_ivec2();
            let (level, b) = *water.entry(block).or_insert_with(|| {
                let c = (block.as_vec2() + 0.5) * CELL as f32;
                (gen.water_level(c.x, c.y), gen.climate(c).biome())
            });
            if y < level + 0.4 {
                continue;
            }
            let k = unit(hash(h ^ 0x5151));
            // Plains are full of flowers; the savanna has none.
            let flower = (k < (0.035 + 0.14 * b.plains) * (1.0 - b.savanna)).then(|| (hash(h ^ 0x6161) % 4) as u8);
            tufts.push(Tuft {
                root: Vec3::new(p.x, y, p.y),
                // Savanna grass grows tall.
                height: (0.45 + 0.5 * unit(hash(h ^ 0x4141))) * (0.6 + 0.6 * patch) * (1.0 + 0.6 * b.savanna),
                yaw: unit(hash(h ^ 0x2121)) * std::f32::consts::TAU,
                tint: unit(hash(h ^ 0x1111)) * 2.0 - 1.0,
                flower,
                dry: (b.savanna + 0.4 * b.plains).min(1.0),
                glow: None,
            });
        }
    }
    tufts
}

/// Glowing mushroom spacing, in world units.
pub const SHROOM: f32 = 2.5;

/// The glowing mushroom clusters of level-0 node `key` (buffer `buffer`):
/// in patches on cave floors, that is ground with rock over it (in the
/// buffer's column, or the generated surface well above a node whose top
/// a cave crosses). Near the camera only, like the grass.
pub fn mushrooms(gen: &WorldGen, key: NodeKey, buffer: &VoxelBuffer) -> Vec<Tuft> {
    if key.level != 0 {
        return Vec::new();
    }
    let (min, max) = (key.min(), key.max());
    let origin = key.sample_origin();
    let n = buffer.size();
    let seed = gen.seed;
    // The generated surface per 6-unit block.
    let mut ground: bevy::platform::collections::HashMap<IVec2, f32> = Default::default();
    let mut found = Vec::new();
    let (c0, c1) = ((min.xz().as_vec2() / SHROOM).floor().as_ivec2(), (max.xz().as_vec2() / SHROOM).ceil().as_ivec2());
    for cz in c0.y..c1.y {
        for cx in c0.x..c1.x {
            let cell = IVec2::new(cx, cz);
            let h = cell_hash(cell, seed, 0x5a7e);
            let p = (cell.as_vec2() + Vec2::new(unit(h), unit(hash(h ^ 0x77))) * 0.9 + 0.05) * SHROOM;
            if p.x < min.x as f32 || p.x >= max.x as f32 || p.y < min.z as f32 || p.y >= max.z as f32 {
                continue;
            }
            // In patches: most of a cave has none.
            let patch = smoothstep(0.15, 0.45, perlin2(p.x / 19.0, p.y / 19.0, seed + 433));
            if unit(hash(h ^ 0x3131)) > 0.55 * patch {
                continue;
            }
            let l = p - origin.xz().as_vec2();
            let (i, k) = (l.x.floor() as usize, l.y.floor() as usize);
            if i + 1 >= n || k + 1 >= n {
                continue;
            }
            let block = (p / CELL as f32).floor().as_ivec2();
            let surface = *ground.entry(block).or_insert_with(|| {
                let c = (block.as_vec2() + 0.5) * CELL as f32;
                gen.shape(c.x, c.y).height
            });
            let buried = ((origin.y + n as i32 - 1) as f32) < surface - 6.0;
            // Floors down the column: solid under empty, at the cell and
            // its +x and +z neighbours alike (flat enough to stand on).
            let floor = |x: usize, y: usize, z: usize| buffer.get(x, y, z).is_solid() && !buffer.get(x, y + 1, z).is_solid();
            let mut covered = buried || buffer.get(i, n - 1, k).is_solid();
            let mut picked = None;
            for y in (1..n - 1).rev() {
                let s = buffer.get(i, y, k);
                if floor(i, y, k) && covered && floor(i + 1, y, k) && floor(i, y, k + 1) {
                    picked = Some((y, s));
                    // The deepest floor in reach of the hash's choice.
                    if unit(hash(h ^ (y as u32 * 0x9e37))) < 0.6 {
                        break;
                    }
                }
                if s.is_solid() {
                    covered = true;
                }
            }
            let Some((y, s)) = picked else { continue };
            if matches!(s.material(), Material::Grass | Material::Snow | Material::Sand) {
                continue;
            }
            let t = crossing_t(s.density(), buffer.get(i, y + 1, k).density());
            let root = Vec3::new(p.x, origin.y as f32 + y as f32 + t, p.y);
            if root.y < min.y as f32 || root.y >= max.y as f32 {
                continue;
            }
            found.push(Tuft {
                root,
                height: 0.3 + 0.35 * unit(hash(h ^ 0x4141)),
                yaw: unit(hash(h ^ 0x2121)) * std::f32::consts::TAU,
                tint: unit(hash(h ^ 0x1111)) * 2.0 - 1.0,
                flower: None,
                dry: 0.0,
                // Mostly teal; violet and amber in their own patches.
                glow: Some(match perlin2(p.x / 61.0, p.y / 61.0, seed + 437) {
                    v if v > 0.3 => 1,
                    v if v < -0.35 => 2,
                    _ => 0,
                }),
            });
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::voxel_terrain::world::{edits::EditStore, lod::node_buffer, lod::BoundsCache};

    fn trees_of(gen: &WorldGen, key: NodeKey, felled: &Felled) -> Vec<Tree> {
        let edits = EditStore::default();
        let lo = key.sample_origin();
        let overlay = edits.overlay(lo, lo + 64 * key.step());
        match node_buffer(key, gen, &overlay, &BoundsCache::default()) {
            Some(b) => place(gen, key, &b, felled),
            None => Vec::new(),
        }
    }

    /// Nodes round the start, level 0, on the surface row.
    fn surface_nodes(level: u8, r: i32) -> Vec<NodeKey> {
        let mut keys = Vec::new();
        for z in -r..=r {
            for x in -r..=r {
                keys.push(NodeKey { level, index: IVec3::new(x, 0, z) });
            }
        }
        keys
    }

    #[test]
    fn trees_stand_on_grass_and_in_their_node() {
        let gen = WorldGen::default();
        let mut total = 0;
        for key in surface_nodes(0, 3) {
            for t in trees_of(&gen, key, &Felled::default()) {
                total += 1;
                let (lo, hi) = (key.min().as_vec3(), key.max().as_vec3());
                assert!(t.root.cmpge(lo).all() && t.root.cmplt(hi).all(), "{t:?} outside {key:?}");
                let shape = gen.shape(t.root.x, t.root.z);
                assert!(t.root.y > shape.water + 1.0, "{t:?} in the water");
                assert!((t.root.y - shape.height).abs() < 2.5, "{t:?} not on the generator's ground ({})", shape.height);
            }
        }
        assert!(total > 50, "only {total} trees round the start");
    }

    #[test]
    fn placement_is_the_same_every_time_and_coarse_nodes_keep_a_subset() {
        let gen = WorldGen::default();
        let fine: Vec<Tree> = surface_nodes(0, 3).into_iter().flat_map(|k| trees_of(&gen, k, &Felled::default())).collect();
        let again: Vec<Tree> = surface_nodes(0, 3).into_iter().flat_map(|k| trees_of(&gen, k, &Felled::default())).collect();
        assert_eq!(fine, again);
        // Level 3 keeps every second cell each way: those of the fine trees
        // on that lattice it also places, at about the same spot.
        let coarse: Vec<Tree> = [IVec3::new(0, 0, 0), IVec3::new(-1, 0, 0), IVec3::new(0, 0, -1), IVec3::new(-1, 0, -1)]
            .into_iter()
            .flat_map(|index| trees_of(&gen, NodeKey { level: 3, index }, &Felled::default()))
            .collect();
        let cells: HashSet<IVec2> = coarse.iter().map(|t| t.cell).collect();
        let lattice: Vec<&Tree> = fine.iter().filter(|t| t.cell.x.rem_euclid(2) == 0 && t.cell.y.rem_euclid(2) == 0).collect();
        let shared = lattice.iter().filter(|t| cells.contains(&t.cell)).count();
        assert!(shared * 10 >= lattice.len() * 7, "{shared} of {} lattice trees kept coarse", lattice.len());
        assert!(coarse.iter().all(|t| t.cell.x.rem_euclid(2) == 0 && t.cell.y.rem_euclid(2) == 0));
    }

    #[test]
    fn felled_trees_stay_gone() {
        let gen = WorldGen::default();
        let key = surface_nodes(0, 3).into_iter().max_by_key(|&k| trees_of(&gen, k, &Felled::default()).len()).unwrap();
        let trees = trees_of(&gen, key, &Felled::default());
        let mut felled = Felled::default();
        felled.insert(trees[0].cell);
        let after = trees_of(&gen, key, &felled);
        assert_eq!(after.len(), trees.len() - 1);
        assert!(after.iter().all(|t| t.cell != trees[0].cell));
    }

    #[test]
    fn forests_thin_toward_the_tree_line_and_on_steep_ground() {
        let p = Vec2::new(1234.0, -567.0);
        let seed = 7;
        let wet = |h: f32, slope: f32| (0..200).map(|i| forest(seed, p + Vec2::new(i as f32 * 37.0, 0.0), h, 30.0, slope, 0.0).0).sum::<f32>();
        assert!(wet(40.0, 0.1) > wet(130.0, 0.1));
        assert_eq!(wet(170.0, 0.1), 0.0);
        assert!(wet(40.0, 0.1) > wet(40.0, 0.6));
        assert_eq!(wet(40.0, 0.8), 0.0);
    }

    #[test]
    fn grass_grows_on_grass_above_the_water() {
        let gen = WorldGen::default();
        let edits = EditStore::default();
        let mut total = 0;
        for key in surface_nodes(0, 2) {
            let lo = key.sample_origin();
            let Some(b) = node_buffer(key, &gen, &edits.overlay(lo, lo + 64), &BoundsCache::default()) else { continue };
            for t in grass(&gen, key, &b) {
                total += 1;
                assert!(t.root.cmpge(key.min().as_vec3()).all() && t.root.cmplt(key.max().as_vec3()).all());
                assert!(t.root.y > gen.water_level(t.root.x, t.root.z) - 0.5, "{t:?} under water");
            }
        }
        assert!(total > 10_000, "{total} tufts round the start");
    }

    #[test]
    fn mushrooms_glow_on_cave_floors_under_rock() {
        let gen = WorldGen::default();
        let edits = EditStore::default();
        let mut total = 0;
        for y in [-1, 0] {
            for z in -4..=4 {
                for x in -4..=4 {
                    let key = NodeKey { level: 0, index: IVec3::new(x, y, z) };
                    let lo = key.sample_origin();
                    let Some(b) = node_buffer(key, &gen, &edits.overlay(lo, lo + 64), &BoundsCache::default()) else { continue };
                    for t in mushrooms(&gen, key, &b) {
                        total += 1;
                        assert!(t.glow.is_some() && t.flower.is_none());
                        assert!(t.root.cmpge(key.min().as_vec3()).all() && t.root.cmplt(key.max().as_vec3()).all());
                        // Under the generated surface: rock over it.
                        assert!(t.root.y < gen.shape(t.root.x, t.root.z).height - 1.0, "{t:?} under the sky");
                    }
                }
            }
        }
        assert!(total > 50, "{total} mushroom clusters round the start");
    }
}
