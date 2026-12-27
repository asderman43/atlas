//! Where trees grow: the forest field, and the placement of each tree.

use bevy_math::prelude::*;

use super::{cell_hash, column_top, smoothstep, unit, Felled, Kind, Tree, CELL};
use crate::{
    generator::{Shape, WorldGen},
    lod::NodeKey,
    noise::{fbm2, hash, perlin2},
};
use atlas_voxel::{size::level_as_wide, Material, VoxelBuffer};

/// How much of the candidate lattice a node at `level` keeps: every
/// `thin`th cell each way. All up to chunks 240 units wide (level 2, by default).
pub fn thinning(level: u8) -> i32 {
    1 << level.saturating_sub(level_as_wide(2))
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// The forest field at `p`, 0 (no forest) to 1 (closed forest), and the
/// share of conifers there. `height` is the ground's, `slope` its
/// gradient (rise per unit).
pub fn forest(gen: &WorldGen, p: Vec2, height: f32, slope: f32, rock: f32) -> (f32, f32) {
    let (seed, plants) = (gen.seed, &gen.params().plants);
    // Moisture: slow.
    let wet = 0.5 + 0.55 * fbm2(p.x / plants.forest_size, p.y / plants.forest_size, 3, seed + 401);
    // Altitude: up to the tree line.
    let high = smoothstep(plants.tree_line.0, plants.tree_line.1, height);
    let moisture = wet - 0.6 * high;
    // Clearings, a few hundred units across.
    let clear = smoothstep(-0.5, -0.32, perlin2(p.x / plants.clearing_size, p.y / plants.clearing_size, seed + 409));
    let ground = smoothstep(0.75, 0.4, slope) * (1.0 - smoothstep(0.1, 0.4, rock));
    let f = smoothstep(plants.forest.0, plants.forest.1, moisture) * clear * ground * (1.0 - high);
    // Conifers take over up high, and on the slopes.
    let conifer = smoothstep(45.0, 110.0, height).max(0.7 * smoothstep(0.3, 0.6, slope)).max(0.25 * smoothstep(0.55, 0.9, wet));
    (f, conifer)
}

/// How trees stand at a place.
#[derive(Clone, Copy, Debug)]
pub struct Stand {
    /// The forest's, 0 to 1.
    pub density: f32,
    /// The share of conifers in it.
    pub conifer: f32,
    /// 0 under the tree line to 1 where trees end.
    high: f32,
    /// The share of places that have a tree, lone ones too: one place per [`CELL`] units square.
    pub keep: f32,
}

/// How trees stand at `p`, on ground that takes them (grass, a desert's sand, the tundra's
/// snow), of this height and slope.
pub fn stand(gen: &WorldGen, p: Vec2, height: f32, slope: f32, shape: &Shape) -> Stand {
    let (plants, b) = (&gen.params().plants, shape.biome);
    let (density, conifer) = forest(gen, p, height, slope, shape.rock);
    let high = smoothstep(plants.tree_line.0, plants.tree_line.1, height);
    let flat = smoothstep(0.75, 0.3, slope) * (1.0 - high);
    // Biomes (`docs/design/biomes.md`): plains and savanna open up, wet
    // country closes into forest, the tundra keeps a thin taiga,
    // the desert only cacti.
    let open = (1.0 - 0.85 * b.plains) * (1.0 - 0.9 * b.savanna) * (1.0 - b.desert);
    let density = (density * open).max(0.95 * b.lush * flat * (1.0 - smoothstep(0.1, 0.4, shape.rock)));
    let density = lerp(density, 0.22 * flat, b.tundra);
    // Lone trees in the meadows, where the forest field is low;
    // more on the savanna, cacti in the desert.
    let lone = (plants.lone_trees + plants.savanna_trees * b.savanna) * flat * (1.0 - b.desert) + plants.cacti * b.desert * flat;
    let keep = density * plants.forest_density + lone;
    Stand { density, conifer, high, keep }
}

/// The trees standing in node `key`, whose buffer (generator + edits) is
/// `buffer`: those whose root lies in its owned cells.
pub fn place(gen: &WorldGen, key: NodeKey, buffer: &VoxelBuffer, felled: &Felled) -> Vec<Tree> {
    let (min, max) = (key.low(), key.high());
    let (origin, step) = (key.place(), key.spacing());
    let thin = thinning(key.level);
    let lattice = (CELL * thin) as f32;
    let n = buffer.size();
    let seed = gen.seed;
    // Those that may stand, before the generator is asked, and what is known of them: the
    // cell's hash, its root's height, the ground there and its slope.
    let (mut places, mut may) = (Vec::new(), Vec::new());
    // The cells on the lattice whose jittered points can fall in the node.
    let (c0, c1) = ((min.xz() / lattice).floor().as_ivec2() - 1, (max.xz() / lattice).floor().as_ivec2() + 1);
    for cz in c0.y..=c1.y {
        for cx in c0.x..=c1.x {
            let cell = IVec2::new(cx, cz) * thin;
            let h = cell_hash(cell, seed, 0x51ed);
            let jitter = Vec2::new(unit(h), unit(hash(h ^ 0x9e37))) * 0.7 + 0.15;
            let p = cell.as_vec2() * CELL as f32 + jitter * CELL as f32;
            if p.x < min.x || p.x >= max.x || p.y < min.z || p.y >= max.z {
                continue;
            }
            if felled.contains(cell) {
                continue;
            }
            // The ground: the four buffer columns round it.
            let l = (p - origin.xz()) / step;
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
            let root_y = origin.y + local * step;
            if root_y < min.y || root_y >= max.y {
                continue;
            }
            // Rise per unit (`tops` are in steps, and a step apart).
            let gx = (y(1) - y(0) + y(3) - y(2)) / 2.0;
            let gz = (y(2) - y(0) + y(3) - y(1)) / 2.0;
            let slope = (gx * gx + gz * gz).sqrt();
            // Most cells fail here, before the generator is asked.
            if slope > 0.75 {
                continue;
            }
            places.push(p);
            may.push((cell, h, root_y, ground, slope));
        }
    }
    let mut trees = Vec::new();
    // (Asked together: that is eight times as quick.)
    for ((shape, p), (cell, h, root_y, ground, slope)) in gen.shapes_at(&places).into_iter().zip(places).zip(may) {
        let r = unit(hash(h ^ 0x2545));
        // The generator's surface: not a cave floor, not what was built.
        if (root_y - shape.height).abs() > 1.5 + step {
            continue;
        }
        let b = shape.biome;
        match ground {
            Material::Sand if b.desert < 0.5 => continue,
            Material::Snow if b.tundra < 0.5 => continue,
            _ => {}
        }
        let Stand { density, conifer, high, keep } = stand(gen, p, root_y, slope, &shape);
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
        } else if k < 0.15 {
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
    trees
}
