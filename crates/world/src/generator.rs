//! The world generator: a pure function of world position.
//!
//! Nothing here depends on the world's size or on neighbouring samples in an
//! array, so a chunk generated on demand anywhere, at any LOD step, matches
//! the dense window bit for bit where the two meet (`docs/design/world-and-lod.md`).
//!
//! - **Height** (`shape`): a continent (lowlands far from the window,
//!   upland around it), warped rolling hills, ridged-multifractal mountains
//!   that grow taller away from the window, terraced mesas with ragged
//!   ledges.
//! - **Distance**: `(h − y) / √(1 + |∇h|²)`, so the density ramp is the
//!   same width on a cliff as on a meadow. Rock adds 3D noise, too weak to
//!   lift anything off a slope but enough to hollow and overhang a cliff.
//!   Caves are tunnels where two 3D noises are both near zero; away from
//!   the start, caverns, tunnels and crawlways reach down to [`DEEP_FLOOR`],
//!   with entrances and ravines (`docs/design/caves-and-mountains.md`).
//! - **Density** is `density_from_distance(distance / step)`: at every LOD
//!   step the ramp spans about two samples, so coarse chunks stay smooth.

mod caves;
mod cones;
mod fill;
mod layers;
pub mod params;
mod rows;
mod shape;
mod survey;
mod window;
#[cfg(test)]
mod quick_tests;

use std::sync::{Arc, Mutex, OnceLock};

use bevy_math::prelude::*;
use bevy_platform::collections::HashMap;

use super::{
    lanes::{on_lanes, Lanes},
    noise::hash,
    terrain::{Terrain, CHUNK, STRIDE},
};
pub use cones::{Formation, Formations};
pub use params::Params;
pub use survey::Surface;
use shape::step as smoothstep_between;
use atlas_voxel::{density_from_distance, size::{units, VOXEL}, APRON, Material, Sample};

/// No generated surface lies below this: the ground ends at [`LOWEST`], and
/// the deepest caves stop at [`DEEP_FLOOR`]. Below it the
/// generator is solid rock (`lod::below_ground` skips such nodes unbuilt).
pub const GROUND_FLOOR: f32 = -124.0;
/// The deep caves (caverns, tunnels, crawlways) close above this.
pub const DEEP_FLOOR: f32 = -116.0;

/// Chunks in the dense, editable window: 240 units wide and half as high, by default. Its samples
/// are as many for voxels of 2, so it is wider; and no more than eight times as many for small ones.
pub const WINDOW_CHUNKS: UVec3 = {
    let times = if CHUNK < 64 { 2 } else { 1 } * if VOXEL < 1.0 { 2 } else { 1 };
    UVec3::new(4 * times, 2 * times, 4 * times)
};

/// The start's extent in x and z, from the world's origin: the land is upland there, and grows
/// wilder away from it. (The window's by default; the land mustn't change with that.)
pub const START: Vec2 = Vec2::splat(244.0);

/// No ground is lower, whatever the land's values are: `lod::below_ground` and the deep caves'
/// floor need rock under it.
pub const LOWEST: f32 = -60.0;

/// The start's shallow tunnels lie between these depths below the column's
/// surface, and above [`CAVE_FLOOR`].
const CAVE_DEPTH: (f32, f32) = (3.0, 42.0);
const CAVE_FLOOR: f32 = 6.0;
/// A cave noise's wavelength over this is its distance per noise unit: its typical slope.
const SLOPE: f32 = 1.6;
/// The sun's direction over the ground (`app.rs` `SUN`), for sunny slopes.
const SUNWARD: Vec2 = Vec2::new(-0.707, 0.707);
/// Stalactites and stalagmites: at most one per this many units square (`cones.rs`).
const FORM_CELL: f32 = 8.0;

/// Parameters of the generated world.
#[derive(Clone, Debug)]
pub struct WorldGen {
    pub seed: u32,
    /// The start's extent in x and z, from the origin ([`START`]).
    pub window: Vec2,
    pub(crate) rules: Arc<Rules>,
}

/// [`Params`], and what is worked out from them once.
#[derive(Debug)]
pub(crate) struct Rules {
    params: Params,
    fields: caves::Fields,
    fingerprint: u64,
}

impl Default for WorldGen {
    fn default() -> Self {
        WorldGen::new(Params::default())
    }
}

impl WorldGen {
    /// The world of `params`, by their seed.
    pub fn new(params: Params) -> Self {
        // (The text has every value: another value, another text.)
        let fingerprint = format!("{params:?}").bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x0100_0000_01b3));
        let (seed, fields) = (params.world.seed, caves::fields(&params));
        WorldGen { seed, window: START, rules: Arc::new(Rules { params, fields, fingerprint }) }
    }

    /// The same with another seed: a saved world keeps its own.
    pub fn with_seed(&self, seed: u32) -> Self {
        let mut params = self.params().clone();
        params.world.seed = seed;
        WorldGen { window: self.window, ..WorldGen::new(params) }
    }

    /// The values it is made by. Its seed is [`Self::seed`], which a test may
    /// set alone.
    #[inline(always)]
    pub fn params(&self) -> &Params {
        &self.rules.params
    }

    /// Tells sets of values apart: another one, another world (but for the seed).
    pub fn fingerprint(&self) -> u64 {
        self.rules.fingerprint
    }
}

/// The large-scale shape at one column.
#[derive(Clone, Copy, Debug, Default)]
pub struct Shape {
    pub height: f32,
    /// 0 for soil, 1 for bare rock.
    pub rock: f32,
    /// Cave tunnel radius, in noise units: 0 where there are no caves.
    pub cave: f32,
    /// Noise for patches of dirt, in [-1, 1].
    pub patch: f32,
    /// Deep caves and ravines here: 0 round the start (which stays as it
    /// was), 1 from 450 out.
    pub deep: f32,
    /// Where tunnels may break the surface, 0 to 1.
    pub entrance: f32,
    /// A ravine: distance from its centre line, half width at the top, and
    /// depth (half width 0: none).
    pub ravine: Vec3,
    /// Mountain kinds (`docs/design/caves-and-mountains.md` §5), 0 to 1: frozen
    /// peaks (snow lower and on steeper ground) and stony peaks (no snow).
    pub frozen: f32,
    pub stony: f32,
    /// The biome weights here (`docs/design/biomes.md`), from the climate.
    pub biome: Biome,
}

/// The climate at a column (`WorldGen::climate`): heat and moisture, 0 to
/// 1, both 0.5 round the start (which stays as it was).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Climate {
    pub heat: f32,
    pub moist: f32,
}

/// How much a column is of each biome (`docs/design/biomes.md`), 0 to 1; all 0 is
/// the temperate mix the world had before biomes (meadows, forests).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Biome {
    /// Hot and dry: sand and dunes, cacti, no grass.
    pub desert: f32,
    /// Hot: dry yellow grass, lone flat-topped acacias.
    pub savanna: f32,
    /// Cold: snow down to the lowlands, sparse conifers.
    pub tundra: f32,
    /// Wet: closed forest.
    pub lush: f32,
    /// Dry and temperate: open grass, few trees, many flowers.
    pub plains: f32,
    /// Cool and moist: broadleaf canopies orange, red and gold (a tint over
    /// the temperate mix, not a share of it).
    pub autumn: f32,
}

impl WorldGen {
    /// The biome weights of a climate. Each is 0 at the start's
    /// climate (0.5, 0.5).
    pub fn biome(&self, climate: Climate) -> Biome {
        let shape::Biomes { desert, savanna, tundra, lush, plains, autumn } = shape::biomes(&self.params().biomes, [climate.heat, climate.moist]);
        Biome { desert, savanna, tundra, lush, plains, autumn }
    }
}

/// One column, ready to fill: of its [`Shape`] only what `fill` reads, so
/// that cached [`Columns`] stay small (40 bytes a column).
#[derive(Clone, Copy, Debug)]
struct Column {
    height: f32,
    rock: f32,
    cave: f32,
    deep: f32,
    entrance: f32,
    ravine: Vec3,
    /// `1 / √(1 + |∇h|²)`: turns a height difference into a distance.
    scale: f32,
    top: Material,
}

impl Column {
    fn new(shape: &Shape, scale: f32, top: Material) -> Self {
        let Shape { height, rock, cave, deep, entrance, ravine, .. } = *shape;
        Column { height, rock, cave, deep, entrance, ravine, scale, top }
    }
}

/// What decides whether a block over some columns has any surface: kept
/// per column footprint, so the rest of a vertical stack of chunks is known
/// empty (sky) or full (bedrock) without generating its columns again.
#[derive(Clone, Copy, Debug)]
pub struct Bounds {
    pub min: f32,
    pub max: f32,
    pub step: i32,
    pub caves: bool,
    /// Deep caves: carved anywhere down to [`DEEP_FLOOR`].
    pub deep: bool,
    /// How far below the surface a ravine reaches.
    pub ravine: f32,
    /// How far rough cliffs reach over the highest surface, and under the lowest.
    pub rough: f32,
}

impl Bounds {
    /// Whether `ny` samples up from sample `y0` are all one side of the surface:
    /// `Some(solid)` if so.
    pub fn uniform(self, y0: i32, ny: usize) -> Option<bool> {
        let (step, y0) = (units(self.step), units(y0));
        let top = y0 + (ny as f32 - 1.0) * step;
        let margin = self.rough + 2.0 * step + 1.0;
        let caves = if self.caves { CAVE_DEPTH.1 } else { 0.0 }.max(self.ravine);
        // Deep caves can be anywhere above their floor.
        let floor = if self.deep { DEEP_FLOOR } else { f32::INFINITY };
        if y0 > self.max + margin {
            Some(false)
        } else if top < (self.min - margin - caves).min(floor - margin) {
            Some(true)
        } else {
            None
        }
    }
}

/// The columns of a block of samples, `n[0] × n[1]` at `step`.
pub struct Columns {
    origin: IVec2,
    step: i32,
    n: [usize; 2],
    columns: Vec<Column>,
    /// Lowest and highest surface height.
    pub min: f32,
    pub max: f32,
    any_caves: bool,
    /// Deep caves sampled here (they reach down to [`DEEP_FLOOR`]).
    any_deep: bool,
    /// The deepest ravine.
    ravine: f32,
    /// [`Bounds::rough`].
    rough: f32,
    /// A node's: those of the nodes a level coarser on its faces ([`Self::on_face`]).
    faces: Option<Box<Columns>>,
}

/// Samples along a node's face at twice its step.
const FACE: usize = STRIDE / 2 + 1;

impl Columns {
    /// The columns of a node's face `face` (`-x, +x, -y, +y, -z, +z`) at twice its step, as
    /// the node a level coarser across it has them, if these are a node's
    /// ([`WorldGen::node_columns`]).
    pub fn on_face(&self, face: usize) -> Option<Columns> {
        let all = self.faces.as_deref()?;
        let end = if face % 2 == 0 { 0 } else { FACE - 1 };
        let (x, z) = match face / 2 {
            0 => (end..end + 1, 0..FACE),
            1 => (0..FACE, 0..FACE),
            _ => (0..FACE, end..end + 1),
        };
        let origin = all.origin + IVec2::new(x.start as i32, z.start as i32) * all.step;
        let n = [x.len(), z.len()];
        let columns: Vec<Column> = z.flat_map(|k| x.clone().map(move |i| (i, k))).map(|(i, k)| all.columns[i + FACE * k]).collect();
        // (The bounds of all the faces: only wider than this one's.)
        Some(Columns { origin, n, columns, faces: None, ..*all })
    }

    pub fn bounds(&self) -> Bounds {
        Bounds { min: self.min, max: self.max, step: self.step, caves: self.any_caves, deep: self.any_deep, ravine: self.ravine, rough: self.rough }
    }
}

/// Recent [`WorldGen::columns`], shared: the nodes stacked over one
/// footprint (same level, x and z index, any y) ask for the same columns,
/// about half a millisecond a 64² block. The least recently asked go first once over
/// [`Self::LIMIT`] columns; a block being worked out is waited for, not
/// worked out twice. Thread-safe; clones share the cache.
#[derive(Clone, Default)]
pub struct ColumnCache(Arc<Mutex<ColumnMap>>);

/// Seed, fingerprint, window (its bits: the shape depends on its centre), origin, step
/// and size.
type ColumnKey = (u32, u64, [u32; 2], IVec2, i32, [usize; 2]);

#[derive(Default)]
struct ColumnMap {
    blocks: HashMap<ColumnKey, (Arc<OnceLock<Arc<Columns>>>, u64)>,
    /// Columns held, and the clock for least recently used.
    held: usize,
    clock: u64,
}

impl ColumnCache {
    /// Columns kept: 256 blocks of 64², about 51 MB (`Column` is 40 bytes, and a node's faces
    /// have a quarter as many again).
    pub const LIMIT: usize = 256 * 64 * 64;

    /// `gen.columns(origin, step, n)`, from the cache if there.
    pub fn columns(&self, gen: &WorldGen, origin: IVec2, step: i32, n: [usize; 2]) -> Arc<Columns> {
        let key = (gen.seed, gen.fingerprint(), gen.window.to_array().map(f32::to_bits), origin, step, n);
        let slot = {
            let Ok(mut map) = self.0.lock() else {
                return Arc::new(gen.columns(origin, step, n));
            };
            map.clock += 1;
            let clock = map.clock;
            if let Some((slot, used)) = map.blocks.get_mut(&key) {
                *used = clock;
                slot.clone()
            } else {
                let size = n[0] * n[1];
                while map.held + size > Self::LIMIT && !map.blocks.is_empty() {
                    let oldest = *map.blocks.iter().min_by_key(|(_, (_, used))| *used).map(|(k, _)| k).unwrap();
                    map.blocks.remove(&oldest);
                    map.held -= oldest.5[0] * oldest.5[1];
                }
                let slot = Arc::new(OnceLock::new());
                map.blocks.insert(key, (slot.clone(), clock));
                map.held += size;
                slot
            }
        };
        slot.get_or_init(|| Arc::new(if n == [CHUNK; 2] { gen.node_columns(origin, step) } else { gen.columns(origin, step, n) })).clone()
    }
}

impl WorldGen {
    /// The start's centre in x and z.
    pub fn window_centre(&self) -> Vec2 {
        self.window * 0.5
    }

    /// The shape of the column at `(x, z)`, in world units.
    pub fn shape(&self, x: f32, z: f32) -> Shape {
        let mut out = [Shape::default()];
        self.shapes(x, z).store(&mut out);
        out[0]
    }

    /// The shapes of the columns `at`, together.
    pub fn shapes_at(&self, at: &[Vec2]) -> Vec<Shape> {
        shapes_among(self, at)
    }

    /// The columns of a block whose sample `(i, k)` is the world's sample
    /// `origin + (i, k) · step`.
    pub fn columns(&self, origin: IVec2, step: i32, n: [usize; 2]) -> Columns {
        // One extra column each side, for the slope.
        with_shapes(self, origin - step, step, n.map(|n| n + 2), |shapes| self.columns_of(shapes, n[0] + 2, 0, 1, origin, step, n))
    }

    /// [`Self::columns`] of a node's buffer, with those of its faces a level coarser: they are
    /// among the same places.
    pub fn node_columns(&self, origin: IVec2, step: i32) -> Columns {
        let wide = CHUNK + 2;
        with_shapes(self, origin - step, step, [wide; 2], |shapes| {
            let mut columns = self.columns_of(shapes, wide, 0, 1, origin, step, [CHUNK; 2]);
            // The faces begin at sample APRON; a coarse column's neighbours are two samples off.
            let faces = self.columns_of(shapes, wide, APRON - 1, 2, origin + APRON as i32 * step, 2 * step, [FACE; 2]);
            columns.faces = Some(Box::new(faces));
            columns
        })
    }

    /// The ground of a column whose height rises by `gx` and `gz` a unit: its slope and what lies
    /// on top.
    #[inline(always)]
    fn top(&self, shape: &Shape, gx: f32, gz: f32) -> (f32, Material) {
        let (snow, base_level) = (&self.params().ground, self.params().land.base_level);
        let slope = (gx * gx + gz * gz).sqrt();
        // Facing the sun: the downhill direction is −∇h.
        let sunny = if slope > 0.05 { (-Vec2::new(gx, gz) / slope).dot(SUNWARD) * slope.min(1.0) } else { 0.0 };
        // Tundra: snow down to the lowlands; deserts and savanna none.
        let b = shape.biome;
        let snow_line = snow.snow_line + snow.snow_waver * shape.patch + snow.snow_sun * sunny - 110.0 * shape.frozen + 1000.0 * shape.stony.powi(2)
            - (snow.snow_line - base_level).max(0.0) * smoothstep_between(0.35, 0.75, b.tundra + 0.15 * shape.patch)
            + 300.0 * (b.desert + b.savanna).min(1.0);
        // High above the line snow lies on any ground: the shader
        // bares steep faces by the mesh's own normal (smooth, unlike
        // this per-sample slope, which speckles rugged peaks).
        let holds = snow.snow_slope + 0.45 * shape.frozen + 4.0 * smoothstep_between(snow_line, snow_line + 120.0, shape.height);
        let top = if shape.height > snow_line && slope < holds {
            Material::Snow
        } else if shape.rock > 0.5 || slope > 1.25 {
            Material::Stone
        } else if b.desert + 0.2 * shape.patch > 0.5 {
            // The desert: sand, on slopes too.
            Material::Sand
        } else if slope > 0.95 + 0.25 * shape.patch {
            // Steep banks show earth.
            Material::Dirt
        } else {
            Material::Grass
        };
        (slope, top)
    }

    /// Columns from the shapes of a grid `wide` across: their neighbours' too, every `every`th
    /// place, from `(first, first)` on.
    fn columns_of(&self, shapes: &[Shape], wide: usize, first: usize, every: usize, origin: IVec2, step: i32, n: [usize; 2]) -> Columns {
        let at = |i: usize, k: usize| first + every * i + wide * (first + every * k);
        let h = |i: usize, k: usize| shapes[at(i, k)].height;
        let (mut min, mut max, mut any_caves, mut any_deep, mut ravine) = (f32::MAX, f32::MIN, false, false, 0.0f32);
        let mut columns = Vec::with_capacity(n[0] * n[1]);
        for k in 1..=n[1] {
            for i in 1..=n[0] {
                let shape = shapes[at(i, k)];
                let gx = (h(i + 1, k) - h(i - 1, k)) / units(2 * step);
                let gz = (h(i, k + 1) - h(i, k - 1)) / units(2 * step);
                let (slope, top) = self.top(&shape, gx, gz);
                min = min.min(shape.height);
                max = max.max(shape.height);
                any_caves |= shape.cave > 0.0;
                any_deep |= shape.deep > 0.0;
                ravine = ravine.max(if shape.ravine.y > 0.0 { shape.ravine.z } else { 0.0 });
                columns.push(Column::new(&shape, 1.0 / (1.0 + slope * slope).sqrt(), top));
            }
        }
        // Roughness is of the distance to a slope, which is less than the height over it.
        let most = self.params().ground.cliff_roughness;
        let rough = columns.iter().fold(most, |rough, c| {
            let by = most * c.rock / c.scale;
            rough.max(c.height + by - max).max(min - c.height + by)
        });
        Columns {
            origin,
            step,
            n,
            columns,
            min,
            max,
            any_caves,
            any_deep,
            ravine,
            rough,
            faces: None,
        }
    }

    /// Whether a block of `ny` samples from `y0` at `step` over these columns
    /// is all one side of the surface: `Some(solid)` if so.
    pub fn uniform(columns: &Columns, y0: i32, ny: usize) -> Option<bool> {
        columns.bounds().uniform(y0, ny)
    }
}

/// Hands `then` the shapes of a grid of columns ([`shapes`]), in memory each thread keeps: a
/// node's are 0.3 MB, and new pages of it take longer than the noises on a busy machine.
fn with_shapes<T>(gen: &WorldGen, origin: IVec2, step: i32, n: [usize; 2], then: impl FnOnce(&[Shape]) -> T) -> T {
    thread_local!(static ROOM: std::cell::RefCell<Vec<Shape>> = const { std::cell::RefCell::new(Vec::new()) });
    let mut room = ROOM.take();
    shapes(gen, origin, step, n, &mut room);
    let out = then(&room[..n[0] * n[1]]);
    // (Not the window's: that is made seldom, and large.)
    if room.len() <= 2 * CHUNK * CHUNK {
        ROOM.set(room);
    }
    out
}

on_lanes! {
    /// The shapes of a grid of columns, `n[0] × n[1]` at `step` from `origin`: the first of
    /// `out`, which grows if it is too short.
    fn shapes(gen: &WorldGen, origin: IVec2, step: i32, n: [usize; 2], out: &mut Vec<Shape>) -> () = shapes_on
}

on_lanes! {
    fn shapes_among(gen: &WorldGen, at: &[Vec2]) -> Vec<Shape> = shapes_among_on
}

#[inline(always)]
fn shapes_among_on<V: Lanes>(gen: &WorldGen, at: &[Vec2]) -> Vec<Shape> {
    let mut out = vec![Shape::default(); at.len().next_multiple_of(V::N)];
    for (at, out) in at.chunks(V::N).zip(out.chunks_mut(V::N)) {
        // (The last ones filled up with one of them.)
        let of = |i: usize| at.get(i).unwrap_or(&at[0]);
        gen.shapes(V::from_fn(|i| of(i).x), V::from_fn(|i| of(i).y)).store(out);
    }
    out.truncate(at.len());
    out
}

#[inline(always)]
fn shapes_on<V: Lanes>(gen: &WorldGen, origin: IVec2, step: i32, n: [usize; 2], out: &mut Vec<Shape>) {
    let count = n[0] * n[1];
    let at = |j: usize| (origin + IVec2::new((j % n[0]) as i32, (j / n[0]) as i32) * step).as_vec2() * VOXEL;
    if out.len() < count.next_multiple_of(V::N) {
        out.resize(count.next_multiple_of(V::N), Shape::default());
    }
    for j in (0..count).step_by(V::N) {
        gen.shapes(V::from_fn(|i| at(j + i).x), V::from_fn(|i| at(j + i).y)).store(&mut out[j..]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use atlas_voxel::size::PER_UNIT;

    /// Nothing the generator makes reaches below `GROUND_FLOOR`: sampled
    /// over 80 km (lowlands, ranges) and around the start, every surface
    /// is above it, and a block under it is solid rock.
    #[test]
    fn no_surface_lies_below_the_ground_floor() {
        let g = WorldGen::default();
        let mut lowest = f32::MAX;
        let mut rng = 0x1234_5678u32;
        let mut next = || {
            rng ^= rng << 13;
            rng ^= rng >> 17;
            rng ^= rng << 5;
            (rng as f32 / u32::MAX as f32) * 80_000.0 - 40_000.0
        };
        // Far and wide, and near the start closer together.
        for _ in 0..40_000 {
            let (x, z) = (next(), next());
            lowest = lowest.min(g.shape(x, z).height);
        }
        for z in (-300..300).step_by(7) {
            for x in (-300..300).step_by(7) {
                lowest = lowest.min(g.shape(x as f32, z as f32).height);
            }
        }
        assert!(lowest > GROUND_FLOOR + 1.0, "ground at {lowest}");
        const { assert!(CAVE_FLOOR > GROUND_FLOOR && DEEP_FLOOR > GROUND_FLOOR) };
        // Around the start (caves): a block just under the floor
        // is all solid.
        let columns = g.columns(IVec2::new(-60, -60), 1, [64, 64]);
        assert!(columns.bounds().min > GROUND_FLOOR + 1.0);
        let block = g.fill(&columns, (GROUND_FLOOR * PER_UNIT) as i32 - 63, 64);
        assert!(block.iter().all(|s| s.is_solid()));
    }

    #[test]
    fn a_block_matches_the_window_where_they_overlap() {
        let gen = WorldGen::default();
        let mut terrain = Terrain::new(UVec3::new(1, 1, 1));
        gen.generate(&mut terrain);
        let [nx, ny, nz] = terrain.dims();
        // A block straddling the window's corner.
        let origin = IVec3::new(CHUNK as i32 / 2 - 2, 0, CHUNK as i32 / 2 + 8);
        let n = 40;
        let columns = gen.columns(origin.xz(), 1, [n, n]);
        let block = gen.fill(&columns, origin.y, ny);
        let mut compared = 0;
        for k in 0..n {
            for j in 0..ny {
                for i in 0..n {
                    let p = origin + IVec3::new(i as i32, j as i32, k as i32);
                    if (p.x as usize) < nx && (p.z as usize) < nz {
                        assert_eq!(block[i + n * (j + ny * k)], terrain.get(p.x as usize, p.y as usize, p.z as usize), "at {p}");
                        compared += 1;
                    }
                }
            }
        }
        assert!(compared > 1000);
    }

    #[test]
    fn coarse_blocks_keep_a_ramp() {
        // At any step, densities along a column change by at most two ramps
        // a sample away from the surface: no hard steps.
        let gen = WorldGen::default();
        for step in [1, 4, 16] {
            let columns = gen.columns(IVec2::new(-700, 300), step, [24, 24]);
            let ny = 64;
            let y0 = ((columns.min * PER_UNIT) as i32 - 20 * step).max((-200.0 * PER_UNIT) as i32);
            let block = gen.fill(&columns, y0, ny);
            let mut ramped = 0;
            for c in 0..24 * 24 {
                let (i, k) = (c % 24, c / 24);
                for j in 0..ny - 1 {
                    let a = block[i + 24 * (j + ny * k)].density();
                    let b = block[i + 24 * (j + 1 + ny * k)].density();
                    if (a > 127) != (b > 127) {
                        ramped += (a != 255 && a != 0 || b != 255 && b != 0) as usize;
                    }
                }
            }
            assert!(ramped > 0, "no crossing at step {step}");
        }
    }

    #[test]
    fn uniform_blocks_are_really_uniform() {
        let gen = WorldGen::default();
        for (origin, step) in [(IVec2::new(-300, 900), 1), (IVec2::new(2000, -1500), 8), (IVec2::new(100, 100), 2)] {
            let columns = gen.columns(origin, step, [16, 16]);
            for y0 in ((-400.0 * PER_UNIT) as i32..(600.0 * PER_UNIT) as i32).step_by(40) {
                if let Some(solid) = WorldGen::uniform(&columns, y0, 16) {
                    let block = gen.fill(&columns, y0, 16);
                    assert!(block.iter().all(|s| s.is_solid() == solid), "{origin} step {step} y0 {y0}");
                }
            }
        }
    }

    #[test]
    fn the_window_is_inland() {
        let gen = WorldGen::default();
        let w = gen.window;
        // The border is dry land.
        for t in 0..100 {
            let f = t as f32 / 100.0;
            for p in [Vec2::new(f * w.x, 0.0), Vec2::new(f * w.x, w.y), Vec2::new(0.0, f * w.y), Vec2::new(w.x, f * w.y)] {
                let h = gen.shape(p.x, p.y).height;
                assert!(h > gen.params().land.base_level + 2.0, "border at {p} is {h}");
            }
        }
    }

    #[test]
    fn coarse_chunks_show_the_top_layer() {
        // Grass at every step: the solid sample next to the surface takes the
        // top material, however far down the step puts it. Caves are carved
        // at every step, so a coarse lattice can sample a cave mouth there:
        // its floor (gravel, moss) is the top then.
        let gen = WorldGen::default();
        for step in [1, 2, 4, 8] {
            let columns = gen.columns(IVec2::new(1000, -800), step, [16, 16]);
            let y0 = ((columns.min * PER_UNIT) as i32 / step - 4) * step;
            let block = gen.fill(&columns, y0, 12);
            for c in 0..16 * 16 {
                if columns.columns[c].top != Material::Grass {
                    continue;
                }
                let first_solid = (0..12).rev().map(|j| block[c % 16 + 16 * (j + 12 * (c / 16))]).find(|s| s.is_solid());
                if let Some(s) = first_solid.filter(|s| !matches!(s.material(), Material::Gravel | Material::Moss)) {
                    assert_eq!(s.material(), Material::Grass, "step {step}");
                }
            }
        }
    }

    #[test]
    fn rock_never_floats_on_gentle_ground() {
        // Where the slope is gentle, every column is solid below its surface
        // and open above it: one crossing.
        let gen = WorldGen::default();
        let columns = gen.columns(IVec2::new(0, 0), 1, [60, 60]);
        let block = gen.fill(&columns, 0, 124);
        for c in 0..60 * 60 {
            let col = &columns.columns[c];
            if col.scale < 0.8 || col.cave > 0.0 {
                continue;
            }
            let crossings = (0..123)
                .filter(|&j| block[c % 60 + 60 * (j + 124 * (c / 60))].is_solid() != block[c % 60 + 60 * (j + 1 + 124 * (c / 60))].is_solid())
                .count();
            assert!(crossings <= 1, "column {c} crosses {crossings} times");
        }
    }

    /// A land column well away from the start and ravines, high
    /// enough for deep caves under it.
    fn far_land(gen: &WorldGen, from: Vec2) -> Vec2 {
        (0..400)
            .map(|i| from + Vec2::new((i % 20) as f32, (i / 20) as f32) * 97.0)
            .find(|p| {
                let s = gen.shape(p.x, p.y);
                s.deep == 1.0 && s.height > gen.params().land.base_level + 30.0 && s.height < 200.0 && s.ravine.y == 0.0
            })
            .expect("no far land")
    }

    #[test]
    fn deep_caves_hollow_the_underground() {
        let gen = WorldGen::default();
        let mut open = 0usize;
        let mut total = 0usize;
        let mut caverns = 0usize;
        for from in [Vec2::new(1500.0, 1200.0), Vec2::new(-2600.0, 400.0), Vec2::new(800.0, -3100.0)] {
            let p = far_land(&gen, from);
            let n = 64;
            let columns = gen.columns((p * PER_UNIT).as_ivec2() - n as i32 / 2, 1, [n, n]);
            let (y0, ny) = ((DEEP_FLOOR * PER_UNIT) as i32, ((columns.min - DEEP_FLOOR) * PER_UNIT) as usize);
            let block = gen.fill(&columns, y0, ny);
            for k in 0..n {
                for i in 0..n {
                    let c = &columns.columns[i + n * k];
                    let mut run = 0;
                    for j in 0..ny {
                        let y = units(y0 + j as i32);
                        if y > c.height - 15.0 {
                            break;
                        }
                        total += 1;
                        if !block[i + n * (j + ny * k)].is_solid() {
                            open += 1;
                            run += 1;
                            // Twenty open in a column: a cavern.
                            if run == (20.0 * PER_UNIT) as i32 {
                                caverns += 1;
                            }
                        } else {
                            run = 0;
                        }
                    }
                }
            }
        }
        let share = open as f64 / total as f64;
        println!("underground open: {:.1}% of {total}; {caverns} columns through caverns", 100.0 * share);
        assert!((0.03..0.3).contains(&share), "{:.1}% open", 100.0 * share);
        assert!(caverns > 50);
    }

    #[test]
    fn caves_open_at_entrances_and_ravines() {
        let gen = WorldGen::default();
        let (mut entrances, mut ravines) = (0, 0);
        for z in (-3000..3000).step_by(23) {
            for x in (-3000..3000).step_by(23) {
                let s = gen.shape(x as f32, z as f32);
                if s.deep < 1.0 {
                    continue;
                }
                let ravine = s.ravine.y > 3.0 && s.ravine.x < 1.0;
                if s.entrance < 0.9 && !ravine {
                    continue;
                }
                // Open just under the surface, with ground round it.
                let columns = gen.columns((IVec2::new(x, z).as_vec2() * PER_UNIT).as_ivec2(), 1, [1, 1]);
                let y = ((s.height - 6.0) * PER_UNIT).floor() as i32;
                if !gen.fill(&columns, y, 1)[0].is_solid() {
                    if ravine {
                        ravines += 1;
                    } else {
                        entrances += 1;
                    }
                }
            }
        }
        println!("{entrances} entrance and {ravines} ravine columns open 6 under the ground");
        assert!(entrances > 5 && ravines > 5);
    }

}

#[cfg(test)]
mod material_tests {
    use super::*;
    use atlas_voxel::size::{AS_EVER, PER_UNIT};

    /// A deep block under far land: 64 × 64 columns from `DEEP_FLOOR` up.
    fn deep_block(gen: &WorldGen, at: IVec2) -> (Vec<Sample>, i32, usize) {
        let columns = gen.columns(at, 1, [64, 64]);
        let (y0, ny) = (DEEP_FLOOR as i32, 100usize);
        (gen.fill(&columns, y0, ny), y0, ny)
    }

    #[test]
    fn caves_have_gravel_floors_moss_and_deep_stone() {
        let gen = WorldGen::default();
        let ground = gen.params().ground;
        let (block, y0, ny) = deep_block(&gen, IVec2::new(840, 900));
        let at = |i: usize, j: usize, k: usize| block[i + 64 * (j + ny * k)];
        let mut count = [0usize; 9];
        for k in 0..64 {
            for j in 0..ny {
                for i in 0..64 {
                    let s = at(i, j, k);
                    if !s.is_solid() {
                        continue;
                    }
                    let m = s.material();
                    count[m as usize] += 1;
                    let y = y0 + j as i32;
                    if m == Material::DeepStone {
                        assert!((y as f32) < ground.deep_stone + ground.deep_stone_blend, "deep stone at {y}");
                    }
                    // Gravel lies on floors: open above it.
                    if m == Material::Gravel && j + 1 < ny {
                        assert!(!at(i, j + 1, k).is_solid(), "gravel under rock at {i} {y} {k}");
                    }
                }
            }
        }
        // (How much of each is told for a block 64 units wide.)
        if !AS_EVER {
            return;
        }
        assert!(count[Material::DeepStone as usize] > count[Material::Stone as usize], "{count:?}");
        assert!(count[Material::Gravel as usize] > 100, "{count:?}");
        assert!(count[Material::Moss as usize] > 0, "{count:?}");
    }

    #[test]
    fn formations_stand_in_caverns() {
        let gen = WorldGen::default();
        let mut seen = 0;
        for cz in (100..160).step_by(3) {
            for cx in (90..150).step_by(3) {
                let cell = IVec2::new(cx, cz);
                for f in gen.formations(cell).iter() {
                    seen += 1;
                    // Inside its cell, upright, from the rock into the open.
                    assert_eq!((f.centre / FORM_CELL).floor().as_ivec2(), cell);
                    assert!(f.radius > 0.5 && f.radius <= 2.4);
                    assert!((f.tip - f.base).abs() > 1.5);
                    // Solid along it, in the generated world: at the sample
                    // nearest its axis, a third of the way out from the
                    // base, where it is wide enough to hold that sample.
                    let xz = (f.centre * PER_UNIT).round() * VOXEL;
                    let y = ((f.base + (f.tip - f.base) / 3.0) * PER_UNIT).round() * VOXEL;
                    let along = (y - f.tip) / (f.base - f.tip);
                    if f.radius * along * 0.85 < xz.distance(f.centre) + 0.1 {
                        continue;
                    }
                    let mid = (Vec3::new(xz.x, y, xz.y) * PER_UNIT).as_ivec3();
                    let columns = gen.columns(mid.xz(), 1, [1, 1]);
                    let s = gen.fill(&columns, mid.y, 1)[0];
                    assert!(s.is_solid(), "{f:?}: open at {mid}");
                }
                // Cached: the same answer again.
                assert_eq!(gen.formations(cell), gen.place_formations(cell).into());
            }
        }
        assert!(seen > 10, "only {seen} formations");
    }
}

#[cfg(test)]
mod mountain_tests {
    use super::*;
    use crate::lod::WORLD_TOP;

    #[test]
    fn great_peaks_rise_high_but_under_the_world_top() {
        let gen = WorldGen::default();
        let (mut top, mut over_450, mut meadows, mut n) = (f32::MIN, 0, 0, 0);
        let mut highest = Vec2::ZERO;
        for k in -100..100 {
            for i in -100..100 {
                let p = Vec2::new(i as f32 * 200.0 + 37.0, k as f32 * 200.0 - 11.0);
                let s = gen.shape(p.x, p.y);
                n += 1;
                if s.height > top {
                    (top, highest) = (s.height, p);
                }
                over_450 += (s.height > 450.0) as u32;
                meadows += (s.height > gen.params().mountains.meadow.0 && s.height < gen.params().mountains.meadow.1 + 40.0 && s.rock < 0.5) as u32;
            }
        }
        // The crest near the highest sample, finely.
        for k in -60..=60 {
            for i in -60..=60 {
                top = top.max(gen.shape(highest.x + i as f32 * 4.0, highest.y + k as f32 * 4.0).height);
            }
        }
        eprintln!("top {top} near {highest}, over 450: {over_450}, meadow-high soil {meadows} of {n}");
        assert!(top < WORLD_TOP - 20.0, "peak at {top}");
        assert!(top > 520.0, "highest peak only {top}");
        assert!(over_450 > 20, "{over_450} columns over 450");
        assert!(meadows > 200, "{meadows} high grassy columns");
    }
}

#[cfg(test)]
mod speed_tests {
    use super::*;

    /// Proving the caves' cheap rejects up a column (`Last`) changes no
    /// sample: blocks filled with the proofs and with every sample worked
    /// out alone match, at the start (shallow tunnels), over deep caves,
    /// ravines and entrances, at steps 1 and 2, the blocks' ends included.
    #[test]
    fn proofs_change_no_sample() {
        let gen = WorldGen::default();
        let mut carved = 0;
        for (origin, step, n, y0, ny) in [
            (IVec2::new(40, 60), 1, [24, 24], -10, 70),
            (IVec2::new(1437, 1203), 1, [24, 20], -117, 140),
            (IVec2::new(-2611, 395), 1, [20, 24], -100, 150),
            (IVec2::new(800, -3100), 1, [16, 16], -118, 160),
            (IVec2::new(-480, 600), 2, [24, 24], -60, 60),
            (IVec2::new(1500, 1200), 2, [16, 24], -120, 90),
        ] {
            let columns = gen.columns(origin, step, n);
            let proved = gen.fill_proving(&columns, y0, ny, true);
            let alone = gen.fill_proving(&columns, y0, ny, false);
            assert!(proved == alone, "block at {origin} step {step} differs");
            carved += alone.iter().filter(|s| !s.is_solid()).count();
        }
        // Some caves were there to carve.
        assert!(carved > if atlas_voxel::size::AS_EVER { 10_000 } else { 1000 }, "{carved}");
    }

    #[test]
    fn a_column_stays_small() {
        assert_eq!(std::mem::size_of::<Column>(), 40);
    }

    /// The cache hands every node of a stack the same columns, worked out
    /// once even when asked at once, and keeps no more than its limit.
    #[test]
    fn the_column_cache_shares_and_stays_bounded() {
        let gen = WorldGen::default();
        let cache = ColumnCache::default();
        let n = [64, 64];
        let asked: Vec<Arc<Columns>> = std::thread::scope(|s| {
            let jobs: Vec<_> = (0..4).map(|_| s.spawn(|| cache.columns(&gen, IVec2::new(-60, 120), 1, n))).collect();
            jobs.into_iter().map(|j| j.join().unwrap()).collect()
        });
        assert!(asked.iter().all(|c| Arc::ptr_eq(c, &asked[0])));
        let fresh = gen.columns(IVec2::new(-60, 120), 1, n);
        assert!(gen.fill(&asked[0], 0, 64) == gen.fill(&fresh, 0, 64));
        // Another step or origin is another block.
        assert!(!Arc::ptr_eq(&cache.columns(&gen, IVec2::new(-60, 120), 2, n), &asked[0]));
        let blocks = ColumnCache::LIMIT / (n[0] * n[1]);
        for i in 0..blocks as i32 + 3 {
            cache.columns(&gen, IVec2::new(i * 1000, 0), 64, n);
        }
        let map = cache.0.lock().unwrap();
        assert!(map.held <= ColumnCache::LIMIT && map.blocks.len() == blocks, "{} blocks", map.blocks.len());
    }
}
