//! The world generator: a pure function of world position.
//!
//! Nothing here depends on the world's size or on neighbouring samples in an
//! array, so a chunk generated on demand anywhere, at any LOD step, matches
//! the dense window bit for bit where the two meet (`docs/world-and-lod.md`).
//!
//! - **Height** (`shape`): a continent (sea far from the window, land
//!   around it), warped rolling hills, ridged-multifractal mountains that
//!   grow taller away from the window, terraced mesas with ragged ledges,
//!   the start valley's lake, and highland lakes (`lake_at`): bowls cut
//!   into high ground on a sparse grid, dammed by a rim where the ground
//!   falls away, each with its own water level (`water_level`).
//! - **Distance**: `(h − y) / √(1 + |∇h|²)`, so the density ramp is the
//!   same width on a cliff as on a meadow. Rock adds 3D noise, too weak to
//!   lift anything off a slope but enough to hollow and overhang a cliff.
//!   Caves are tunnels where two 3D noises are both near zero; away from
//!   the start, caverns, tunnels and crawlways reach down to [`DEEP_FLOOR`],
//!   with entrances and ravines (`docs/caves-and-mountains.md`).
//! - **Density** is `density_from_distance(distance / step)`: at every LOD
//!   step the ramp spans about two samples, so coarse chunks stay smooth.

use std::cell::RefCell;

use bevy::{platform::collections::HashMap, prelude::*};

use super::{
    noise::{fbm2, hash, perlin2, perlin3, ridged2},
    terrain::{Terrain, STRIDE},
};
use crate::voxel_terrain::isosurface::{density_from_distance, dual::APRON, Material, Sample};

/// The sea's and the start lake's water level, in samples.
pub const SEA_LEVEL: f32 = 17.3;
/// No generated surface lies below this: the sea floor bottoms out at
/// `SEA_LEVEL - 11` (hills only raise land above it), lakes and rivers sit
/// above the sea, and the deepest caves stop at [`DEEP_FLOOR`]. Below it the
/// generator is solid rock (`lod::below_ground` skips such nodes unbuilt).
pub const GROUND_FLOOR: f32 = -124.0;
/// The deep caves (caverns, tunnels, crawlways) close above this.
pub const DEEP_FLOOR: f32 = -116.0;

/// A [`WaterLevels`] level for a column the generator left dry: below
/// any floor, so flooding gives it nothing.
pub const NO_WATER: f32 = -1.0e6;
/// How far above its water level a column's generated ground must be for
/// the column to count as dry land ([`WorldGen::water_levels`]).
pub const DRY_MARGIN: f32 = 1.0;

/// Chunks in the dense, editable, simulated window.
pub const WINDOW_CHUNKS: UVec3 = UVec3::new(4, 2, 4);

/// Amplitude of the 3D noise on rock, in samples. With the noise's
/// frequency (`ROCK_NOISE`), its vertical slope stays below 1, so on gentle
/// ground the surface stays a heightfield; only cliffs overhang. Broad and
/// gentle: rock leans and hollows in big shapes, its faces stay clean planes.
const ROCK_AMPLITUDE: f32 = 3.0;
const ROCK_NOISE: f32 = 1.0 / 22.0;

/// The start's shallow tunnels lie between these depths below the column's
/// surface, and above [`CAVE_FLOOR`].
const CAVE_DEPTH: (f32, f32) = (3.0, 42.0);
const CAVE_FLOOR: f32 = 6.0;
/// Cave noise wavelength, and its distance per noise unit (wavelength over
/// the noise's typical slope).
const CAVE_SCALE: f32 = 45.0;
const CAVE_DISTANCE: f32 = CAVE_SCALE / 1.6;
/// Caves are left out of chunks sampled coarser than this: they're
/// underground, and their tunnels would alias.
const CAVE_MAX_STEP: i32 = 2;

/// Deep caves (`docs/caves-and-mountains.md`): caverns are big blobs of a
/// squashed noise above a threshold, with pillars where a tall thin noise
/// is high; tunnels and crawlways are the two-noise kind, long and wide or
/// short and narrow. Wavelengths (x/z, y), and distance per noise unit.
/// They are in level-0 chunks only (step 1, about 90 to 180 units round
/// the camera): further out they would only be walls hidden underground,
/// millions of triangles of them.
const CAVERN_SCALE: (f32, f32) = (90.0, 45.0);
const CAVERN_DISTANCE: f32 = CAVERN_SCALE.1 / 1.6;
const DEEP_MAX_STEP: i32 = 1;
const PILLAR_SCALE: (f32, f32) = (16.0, 70.0);
const PILLAR_DISTANCE: f32 = PILLAR_SCALE.0 / 1.6;
const TUNNEL_SCALE: f32 = 70.0;
const CRAWL_SCALE: f32 = 24.0;
/// No cavern this near the surface.
const CAVERN_COVER: f32 = 12.0;
/// The sea's band, below and above its level, that no deep cave enters
/// next to low ground: water can't reach a cave below it or above it.
const SEA_BAND: (f32, f32) = (20.0, 2.0);

/// Stone turns to deep stone below this height, over a dithered band
/// `DEEP_STONE_BLEND` deep (`docs/caves-and-mountains.md` §4).
const DEEP_STONE_Y: f32 = -10.0;
const DEEP_STONE_BLEND: f32 = 8.0;
/// Snow lies above this height, give or take `SNOW_WAVER`, where the
/// ground is gentler than `SNOW_SLOPE` (a height gradient); higher on
/// slopes facing the sun, lower in frozen regions, never on stony peaks.
pub const SNOW_LINE: f32 = 300.0;
const SNOW_WAVER: f32 = 30.0;
const SNOW_SLOPE: f32 = 0.75;
/// The sun's direction over the ground (`demo.rs` `SUN`), for sunny slopes.
const SUNWARD: Vec2 = Vec2::new(-0.707, 0.707);
/// How much the great peaks add along the ranges, at most.
const PEAK_HEIGHT: f32 = 400.0;
/// Meadow plateaus' height range.
const MEADOW: (f32, f32) = (150.0, 250.0);
/// Beds this far below their water are gravel, not sand.
const GRAVEL_DEPTH: f32 = 6.0;
/// Stalactites and stalagmites: at most one per this many units square,
/// in this share of cells (`formations`).
const FORM_CELL: f32 = 8.0;
const FORM_CHANCE: u32 = 80;
/// Moss grows in caves where a slow 3D noise is over this.
const MOSS: f32 = 0.4;
const MOSS_SCALE: f32 = 40.0;

/// Parameters of the generated world.
#[derive(Clone, Debug)]
pub struct WorldGen {
    pub seed: u32,
    /// The window's extent in x and z, in samples, from the origin.
    pub window: Vec2,
}

impl Default for WorldGen {
    fn default() -> Self {
        let w = (WINDOW_CHUNKS * STRIDE as u32).as_vec3() + 2.0 * APRON as f32;
        WorldGen { seed: 7, window: Vec2::new(w.x, w.z) }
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
    /// Noise for patches of dirt and the beach line, in [-1, 1].
    pub patch: f32,
    /// The water level here: a highland lake's, or [`SEA_LEVEL`].
    pub water: f32,
    /// The continent noise, before the start is raised out of the sea:
    /// lower towards the coasts (rivers route down it).
    pub continent: f32,
    /// Deep caves and ravines here: 0 round the start (which stays as it
    /// was), 1 from 450 out.
    pub deep: f32,
    /// 0 in and near a lake or river (where deep caves stay 30 under the
    /// ground), 1 well away from them.
    pub dry: f32,
    /// Where tunnels may break the surface, 0 to 1.
    pub entrance: f32,
    /// A ravine: distance from its centre line, half width at the top, and
    /// depth (half width 0: none).
    pub ravine: Vec3,
    /// Mountain kinds (`docs/caves-and-mountains.md` §5), 0 to 1: frozen
    /// peaks (snow lower and on steeper ground) and stony peaks (no snow).
    pub frozen: f32,
    pub stony: f32,
    /// The biome weights here (`docs/biomes.md`), from the climate.
    pub biome: Biome,
}

/// The climate at a column (`WorldGen::climate`): heat and moisture, 0 to
/// 1, both 0.5 round the start (which stays as it was).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Climate {
    pub heat: f32,
    pub moist: f32,
}

/// How much a column is of each biome (`docs/biomes.md`), 0 to 1; all 0 is
/// the temperate mix the world had before biomes (meadows, forests).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Biome {
    /// Hot and dry: sand and dunes, cacti, no grass.
    pub desert: f32,
    /// Hot: dry yellow grass, lone flat-topped acacias.
    pub savanna: f32,
    /// Cold: snow down to the shore, sparse conifers.
    pub tundra: f32,
    /// Wet: closed forest.
    pub lush: f32,
    /// Dry and temperate: open grass, few trees, many flowers.
    pub plains: f32,
    /// Cool and moist: broadleaf canopies orange, red and gold (a tint over
    /// the temperate mix, not a share of it).
    pub autumn: f32,
}

impl Climate {
    /// The biome weights of this climate. Each is 0 at the start's
    /// climate (0.5, 0.5).
    pub fn biome(self) -> Biome {
        let hot = smoothstep(0.56, 0.66, self.heat);
        let dry = smoothstep(0.49, 0.39, self.moist);
        let desert = hot * dry;
        let tundra = smoothstep(0.36, 0.27, self.heat);
        let savanna = smoothstep(0.6, 0.68, self.heat) * (1.0 - desert);
        let temperate = 1.0 - (desert + savanna + tundra).min(1.0);
        let lush = smoothstep(0.6, 0.7, self.moist) * temperate;
        let plains = smoothstep(0.42, 0.33, self.moist) * temperate;
        // Cool and moist: forests in autumn colours.
        let autumn = smoothstep(0.47, 0.41, self.heat) * (1.0 - tundra) * smoothstep(0.4, 0.5, self.moist);
        Biome { desert, savanna, tundra, lush, plains, autumn }
    }
}

/// A highland lake ([`WorldGen::lake_at`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lake {
    pub centre: Vec2,
    pub radius: f32,
    /// Water level, in samples.
    pub level: f32,
    /// Bed depth below the level at the centre.
    depth: f32,
    /// The long axis (unit), and how much longer than `radius` the lake
    /// is along it.
    pub axis: Vec2,
    pub stretch: f32,
}

impl Lake {
    /// How far `p` is from the centre, in radii: the long axis squeezed,
    /// shore lobes added. The water is where this is below [`LAKE_SHORE`]
    /// at most, the rim out to [`LAKE_RIM`].
    pub fn distance(&self, p: Vec2, seed: u32) -> f32 {
        let o = p - self.centre;
        let (u, v) = (o.dot(self.axis) / self.stretch, o.perp_dot(self.axis));
        Vec2::new(u, v).length() / self.radius + LAKE_LOBES * fbm2(p.x / 70.0, p.y / 70.0, 2, seed + 71)
    }

    /// Samples from the centre beyond which the lake changes nothing.
    pub fn reach(&self) -> f32 {
        lake_reach(self.radius * self.stretch)
    }
}

/// The highland lakes' grid: at most one lake per cell this wide.
pub const LAKE_CELL: f32 = 600.0;
/// Lake radii, in samples.
const LAKE_RADIUS: (f32, f32) = (40.0, 80.0);
/// Most a lake is stretched along its long axis.
const LAKE_STRETCH: f32 = 1.8;
/// How far a lake changes the ground beyond [`LAKE_CONE`] radii: its cone
/// steepens until it clears any mountain within this many samples.
const LAKE_CLEAR: f32 = 110.0;
/// Where a lake's cone (above its rim) starts to steepen, in radii.
const LAKE_CONE: f32 = 1.6;
/// How far, in radii, a lake's water reaches at most (its shore, pushed out
/// by lobes); its rim stands from there to [`LAKE_RIM`].
pub const LAKE_SHORE: f32 = 1.2;
/// The outer edge of the rim (in radii), at least a sample above the water
/// all round: a sheet of radius [`LAKE_SHORE`]..[`LAKE_RIM`] at the level
/// covers the water and stays inside the rim.
pub const LAKE_RIM: f32 = 1.45;
/// A lake cell has a candidate when its priority is at least this.
pub(super) const LAKE_ODDS: f32 = 0.2;
/// Lobe noise on a lake's shore, in radii.
const LAKE_LOBES: f32 = 0.3;
/// The window's height band (`Window::follow`), so a lake can sit inside one.
const BAND: f32 = (WINDOW_CHUNKS.y * STRIDE as u32) as f32;

/// How far a lake of `radius` changes the ground, in samples.
fn lake_reach(radius: f32) -> f32 {
    (LAKE_CONE + LAKE_LOBES) * radius + LAKE_CLEAR
}

/// The water level per world column over a region (a window): the sea's,
/// a lake's within its rim, or a river's in its channel. Built once for a
/// window ([`WorldGen::water_levels`], in the background with it), so
/// parking and flooding look levels up instead of asking the generator.
#[derive(Clone, Debug, Default)]
pub struct WaterLevels {
    origin: IVec2,
    size: IVec2,
    levels: Vec<f32>,
    /// Lake or river water, which flows (a river) or follows a flow (a
    /// lake feeding one): parking compares it loosely.
    flowing: Vec<bool>,
    /// Outside the region.
    fallback: f32,
}

impl WaterLevels {
    /// `level` everywhere: no lakes or rivers.
    pub fn flat(level: f32) -> Self {
        WaterLevels { fallback: level, ..default() }
    }

    fn index(&self, c: IVec2) -> Option<usize> {
        let o = c - self.origin;
        (o.cmpge(IVec2::ZERO).all() && o.cmplt(self.size).all()).then(|| (o.x + self.size.x * o.y) as usize)
    }

    /// The water level of world column `c`.
    pub fn at(&self, c: IVec2) -> f32 {
        self.index(c).map_or(self.fallback, |i| self.levels[i])
    }

    /// Whether column `c`'s water is a lake's or a river's.
    pub fn flowing(&self, c: IVec2) -> bool {
        self.index(c).is_some_and(|i| self.flowing[i])
    }
}

thread_local! {
    /// [`WorldGen::lake_at`] by seed and cell: a lake costs a dozen shape
    /// samples to place, and every column near it asks.
    static LAKES: RefCell<HashMap<(u32, IVec2), Option<Lake>>> = RefCell::new(HashMap::default());
    /// [`WorldGen::formations`] by seed and cell: each scans its column of
    /// cavern noise.
    static FORMS: FormationCache = RefCell::new(HashMap::default());
}

type FormationCache = RefCell<HashMap<(u32, IVec2), std::sync::Arc<[Formation]>>>;

/// A stalactite or stalagmite: an upright cone from `base` (in the rock)
/// to `tip`, `radius` wide at the base, round `centre` (world xz).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Formation {
    pub centre: Vec2,
    pub base: f32,
    pub tip: f32,
    pub radius: f32,
}

impl Formation {
    /// Signed distance-ish to the cone at `p`: positive inside.
    fn inside(&self, p: Vec3) -> f32 {
        let (lo, hi) = (self.base.min(self.tip), self.base.max(self.tip));
        if p.y < lo - 1.0 || p.y > hi + 1.0 {
            return f32::MIN;
        }
        let along = ((p.y - self.tip) / (self.base - self.tip)).clamp(0.0, 1.0);
        let r = self.radius * along;
        let side = r - p.xz().distance(self.centre);
        // Past the tip, outside; the base runs on into the rock.
        let end = (self.base - self.tip).signum() * (p.y - self.tip);
        side.min(end) * 0.85
    }
}

/// One column, ready to fill.
#[derive(Clone, Copy, Debug)]
struct Column {
    shape: Shape,
    /// `1 / √(1 + |∇h|²)`: turns a height difference into a distance.
    scale: f32,
    top: Material,
    /// The lowest of the eight columns round it: low ground beside the sea
    /// band keeps deep caves out of it.
    low: f32,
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
}

impl Bounds {
    /// Whether `ny` samples up from `y0` are all one side of the surface:
    /// `Some(solid)` if so.
    pub fn uniform(self, y0: i32, ny: usize) -> Option<bool> {
        let step = self.step as f32;
        let top = y0 as f32 + (ny as f32 - 1.0) * step;
        let margin = ROCK_AMPLITUDE + 2.0 * step + 1.0;
        let caves = if self.caves { CAVE_DEPTH.1 } else { 0.0 }.max(self.ravine);
        // Deep caves can be anywhere above their floor.
        let floor = if self.deep { DEEP_FLOOR } else { f32::INFINITY };
        if y0 as f32 > self.max + margin {
            Some(false)
        } else if top < (self.min - margin - caves).min(floor - margin) {
            Some(true)
        } else {
            None
        }
    }
}

impl Bounds {
    /// Whether samples up to `top` are all under the surface (its rock noise
    /// included): only a cave or a ravine can open there, and one reaches it
    /// from a node holding the surface, through open space the cave walk
    /// follows (`docs/cave-lod.md`).
    pub fn buried(self, top: f32) -> bool {
        top < self.min - ROCK_AMPLITUDE - 2.0 * self.step as f32 - 4.0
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
}

impl Columns {
    pub fn bounds(&self) -> Bounds {
        Bounds { min: self.min, max: self.max, step: self.step, caves: self.any_caves, deep: self.any_deep, ravine: self.ravine }
    }
}

impl WorldGen {
    /// The window's centre in x and z.
    pub fn window_centre(&self) -> Vec2 {
        self.window * 0.5
    }

    /// The start lake: centre and radius.
    fn lake(&self) -> (Vec2, f32) {
        (self.window * Vec2::new(0.42, 0.55), self.window.x * 0.26)
    }

    /// The shape of column `(x, z)`, in world samples: [`raw_shape`]
    /// with the highland lakes cut in.
    ///
    /// A lake of level `L` and radius `r`, at `d` radii from its centre
    /// (shore lobes added), lays three rules over the ground, each
    /// continuous, so the result is:
    /// - a **dam** raises the ground to `L + 1` out to [`LAKE_RIM`], then
    ///   falls away at a slope of 0.6: where the ground drops, a rim holds;
    /// - a **cap** lowers it to the bowl inside the shore (`L + 1` at the
    ///   shore, `depth` below `L` at the centre), then opens out as a cone
    ///   steepening until it clears any mountain: a cirque where the lake
    ///   is cut into a slope;
    /// - no rock, caves or terraces in the bowl.
    ///
    /// [`raw_shape`]: Self::raw_shape
    pub fn shape(&self, x: f32, z: f32) -> Shape {
        let mut shape = self.shape_with_water(x, z);
        // No entrance or ravine near water.
        shape.entrance *= shape.dry;
        shape.ravine.y *= shape.dry;
        shape
    }

    fn shape_with_water(&self, x: f32, z: f32) -> Shape {
        let p = Vec2::new(x, z);
        let mut shape = self.raw_shape(x, z);
        shape.water = SEA_LEVEL;
        let lake = self.lake_near(p);
        if let Some((lake, d)) = lake {
            let (l, r) = (lake.level, lake.radius);
            // A low mound along the rim, so it reads as a bank, not a ring.
            let mound = 2.0 * smoothstep(1.1, 1.3, d) * smoothstep(LAKE_RIM + 0.15, LAKE_RIM - 0.05, d);
            let dam = l + 1.0 + mound - (d - LAKE_RIM).max(0.0) * r * 0.6 - (d - LAKE_RIM - 0.5).max(0.0) * r * 4.0;
            let bowl = l + 1.0 - (2.0 + lake.depth) * smoothstep(1.15, 0.45, d);
            let steep = (d - LAKE_CONE).max(0.0) * r;
            let cap = bowl + (d - 1.15).max(0.0) * r * 0.8 + steep * steep * 0.05;
            shape.height = shape.height.max(dam).min(cap);
            let bed = smoothstep(LAKE_RIM + 0.3, LAKE_RIM, d);
            shape.rock *= 1.0 - bed;
            let keep = smoothstep(LAKE_RIM + 0.2, LAKE_RIM + 0.8, d);
            shape.cave *= keep;
            shape.dry *= keep;
            if d < LAKE_RIM {
                shape.water = l;
            }
        }
        // Rivers: their dams, then their caps (max and min over every
        // segment near, so continuous). No dam inside a lake.
        let Some(carve) = self.river_carve(p, lake.as_ref().map(|(l, _)| l)) else {
            return shape;
        };
        let banks = lake.map_or(1.0, |(_, d)| smoothstep(LAKE_SHORE, LAKE_RIM + 0.1, d));
        shape.height += (carve.dam - shape.height).max(0.0) * banks;
        shape.height = shape.height.min(carve.cap);
        shape.rock *= smoothstep(0.0, 4.0, carve.edge);
        let keep = smoothstep(6.0, 20.0, carve.edge);
        shape.cave *= keep;
        shape.dry *= keep;
        if let Some((lake, d)) = lake {
            // The rim, as the lake's dam made it (and steeply less inside
            // the shore, so the bowl is untouched): back, except where a
            // river of its own goes through.
            let r = lake.radius;
            let rim = lake.level + 1.0 - (d - LAKE_RIM).max(0.0) * r * 0.6 - (d - LAKE_RIM - 0.5).max(0.0) * r * 4.0 - (1.15 - d).max(0.0) * r * 2.0;
            shape.height = shape.height.max(rim.min(carve.through));
        }
        if lake.is_none_or(|(_, d)| d >= LAKE_RIM) {
            if let Some((_, level)) = carve.water {
                shape.water = level;
            }
        }
        shape
    }

    /// The water level of column `(x, z)`: a highland lake's within its
    /// rim, a river's in its channel, else [`SEA_LEVEL`]. Cheaper than
    /// [`shape`](Self::shape).
    pub fn water_level(&self, x: f32, z: f32) -> f32 {
        let p = Vec2::new(x, z);
        if let Some((lake, d)) = self.lake_near(p) {
            if d < LAKE_RIM {
                return lake.level;
            }
        }
        match self.river_carve(p, None).and_then(|c| c.water) {
            Some((_, level)) => level,
            None => SEA_LEVEL,
        }
    }

    /// [`water_level`](Self::water_level) for the columns from `min` to
    /// `max` (exclusive), as a [`WaterLevels`].
    ///
    /// Only where the generator put water: a column whose generated ground
    /// is [`DRY_MARGIN`] or more above its level is [`NO_WATER`], so a hole dug there below
    /// the sea or a lake stays dry until water flows into it.
    pub fn water_levels(&self, min: IVec2, max: IVec2) -> WaterLevels {
        let size = (max - min).max(IVec2::ZERO);
        let n = (size.x * size.y) as usize;
        let mut levels = vec![0.0; n];
        let mut flowing = vec![false; n];
        // Rows split over threads: the height costs a shape per column.
        let threads = std::thread::available_parallelism().map_or(4, |n| n.get()).min(16);
        let rows = (size.y as usize).div_ceil(threads).max(1);
        let width = size.x.max(1) as usize;
        std::thread::scope(|scope| {
            for (k, (levels, flowing)) in levels.chunks_mut(width * rows).zip(flowing.chunks_mut(width * rows)).enumerate() {
                scope.spawn(move || {
                    for (j, (level, flows)) in levels.iter_mut().zip(flowing.iter_mut()).enumerate() {
                        let c = (min + IVec2::new((j % width) as i32, (k * rows + j / width) as i32)).as_vec2();
                        let l = self.water_level(c.x, c.y);
                        // At the cell's centre, where the sim reads its
                        // floor, and a cell clear: a shore column the
                        // flood just reaches keeps the lake's level.
                        if self.shape(c.x + 0.5, c.y + 0.5).height >= l + DRY_MARGIN {
                            *level = NO_WATER;
                        } else {
                            *level = l;
                            *flows = l != SEA_LEVEL;
                        }
                    }
                });
            }
        });
        WaterLevels { origin: min, size, levels, flowing, fallback: SEA_LEVEL }
    }

    /// The lake whose reach covers `p`, and `p`'s distance from its centre
    /// in radii, shore lobes included. Lakes are kept far enough apart
    /// that at most one reaches any point.
    pub fn lake_near(&self, p: Vec2) -> Option<(Lake, f32)> {
        let cell = (p / LAKE_CELL).floor().as_ivec2();
        for dz in -1..=1 {
            for dx in -1..=1 {
                let c = cell + IVec2::new(dx, dz);
                // Cheap rejection before the cached lookup.
                if (self.lake_candidate(c).0 - p).length() > lake_reach(LAKE_RADIUS.1 * LAKE_STRETCH) {
                    continue;
                }
                let Some(lake) = self.lake_at(c) else { continue };
                if (p - lake.centre).length() < lake.reach() {
                    return Some((lake, lake.distance(p, self.seed)));
                }
            }
        }
        None
    }

    /// Lake cell `c`'s candidate: centre, and a priority (whether it is one
    /// at all: at least [`LAKE_ODDS`]), from the cell's hash alone.
    pub(super) fn lake_candidate(&self, c: IVec2) -> (Vec2, f32) {
        let h = hash(self.seed ^ hash(c.x as u32 ^ hash(c.y as u32 ^ 0x9e37_79b9)));
        let u = |k: u32| (hash(h ^ k) & 0xffff) as f32 / 65535.0;
        let centre = (c.as_vec2() + Vec2::new(0.25 + 0.5 * u(1), 0.25 + 0.5 * u(2))) * LAKE_CELL;
        (centre, u(3))
    }

    /// The highland lake in grid cell `c`, if it has one: a candidate
    /// ([`lake_candidate`](Self::lake_candidate)) that no stronger one
    /// nearby crowds out, on land well above the sea and away from the
    /// window's start, in a site that a rim of modest height can close,
    /// and inside one height band (bed to rim), so a window holds all of
    /// it. Its level is the ground's at its centre.
    pub fn lake_at(&self, c: IVec2) -> Option<Lake> {
        if let Some(cached) = LAKES.with(|l| l.borrow().get(&(self.seed, c)).copied()) {
            return cached;
        }
        let lake = self.place_lake(c);
        LAKES.with(|l| {
            let mut l = l.borrow_mut();
            if l.len() > 4096 {
                l.clear();
            }
            l.insert((self.seed, c), lake);
        });
        lake
    }

    fn place_lake(&self, c: IVec2) -> Option<Lake> {
        let (centre, priority) = self.lake_candidate(c);
        if priority < LAKE_ODDS {
            return None;
        }
        // Crowded out: reaches must never overlap.
        let apart = 2.0 * lake_reach(LAKE_RADIUS.1 * LAKE_STRETCH);
        for dz in -1..=1 {
            for dx in -1..=1 {
                let o = c + IVec2::new(dx, dz);
                if o == c {
                    continue;
                }
                let (other, p) = self.lake_candidate(o);
                if p >= LAKE_ODDS && (other - centre).length() < apart && (p, o.to_array()) > (priority, c.to_array()) {
                    return None;
                }
            }
        }
        if (centre - self.window_centre()).length() < 500.0 {
            return None;
        }
        // Lake country (`docs/regions.md`): lakes gather in their own
        // regions; elsewhere only one candidate in about seven keeps its
        // lake, or every high plain carries the same evenly spaced dots.
        // Around the start (within about 2 km) lakes stay as dense as they
        // were: it is lake country, and its rivers start from them.
        let start = smoothstep(2500.0, 1500.0, (centre - self.window_centre()).length());
        let district = smoothstep(-0.1, 0.3, fbm2(centre.x / 5000.0, centre.y / 5000.0, 2, self.seed + 83)).max(start);
        if (priority * 53.0).fract() > lerp(0.15, 1.0, district) {
            return None;
        }
        let radius = LAKE_RADIUS.0 + (LAKE_RADIUS.1 - LAKE_RADIUS.0) * (priority - LAKE_ODDS) / (1.0 - LAKE_ODDS);
        let depth = 4.0 + 6.0 * ((priority * 7.0).fract());
        let turn = (priority * 13.0).fract() * std::f32::consts::PI;
        let (axis, stretch) = (Vec2::from_angle(turn), 1.0 + (LAKE_STRETCH - 1.0) * (priority * 29.0).fract());
        let at = |p: Vec2| self.raw_shape(p.x, p.y);
        let middle = at(centre);
        if middle.rock > 0.5 {
            return None;
        }
        // The level a modest rim holds: at most 8 above the ground round
        // the rim (wherever the lobes put it), 16 above it further out, and
        // no higher than the middle (a lake cut into a slope is a cirque).
        let mut level = middle.height;
        for k in 0..16 {
            let a = Vec2::from_angle(k as f32 / 16.0 * std::f32::consts::TAU);
            let dir = (a.x * axis * stretch + a.y * axis.perp()) * radius;
            for (reach, above) in [(LAKE_RIM - LAKE_LOBES, 8.0), (LAKE_RIM + LAKE_LOBES, 8.0), (LAKE_RIM + 0.7, 16.0)] {
                level = level.min(at(centre + dir * reach).height + above);
            }
        }
        let level = level.floor() + 0.3;
        if level < SEA_LEVEL + 4.0 || middle.height - level > 30.0 {
            return None;
        }
        // Bed to rim inside one band, with room above for the window's top.
        let f = (level - depth - 4.0).rem_euclid(BAND);
        if f + depth + 4.0 + 20.0 > BAND {
            return None;
        }
        Some(Lake { centre, radius, level, depth, axis, stretch })
    }

    /// The shape of column `(x, z)` before the highland lakes.
    pub fn raw_shape(&self, x: f32, z: f32) -> Shape {
        let s = self.seed;
        let p = Vec2::new(x, z);
        let warp = Vec2::new(fbm2(x / 420.0, z / 420.0, 3, s + 1), fbm2(x / 420.0 + 5.2, z / 420.0 + 1.3, 3, s + 2));
        let q = p + warp * 90.0;
        let from_window = (p - self.window_centre()).length();
        let near = smoothstep(1500.0, 600.0, from_window);
        let around = smoothstep(260.0, 110.0, from_window);

        // Regions (`docs/regions.md`): slow fields that weight the terms
        // below, so a journey crosses plains, uplands, ranges and mesa
        // country instead of one mix everywhere. Near the window they give
        // way to the old weights, so the start stays as it was.
        // `wild`: 0 for low, gentle plains, 1 for rough uplands.
        let wild = smoothstep(-0.25, 0.25, fbm2(q.x / 7000.0, q.y / 7000.0, 2, s + 71));
        // Long mountain chains: crests of a slow ridged noise.
        let range = smoothstep(0.55, 0.9, ridged2(q.x / 6000.0, q.y / 6000.0, 2, s + 73));
        let mesa_country = smoothstep(0.0, 0.2, fbm2(q.x / 4000.0, q.y / 4000.0, 2, s + 79));

        // Land, 0 on the sea floor to 1 inland; the window is always inland.
        // Continents and oceans tens of km across, with detailed coasts.
        let continent = fbm2(q.x / 9000.0, q.y / 9000.0, 6, s + 3) + 0.1;
        let land = smoothstep(-0.12, 0.18, continent.max(0.6 * near));
        let calm = 0.45 + 0.55 * smoothstep(140.0, 420.0, from_window);
        let roughness = lerp(lerp(0.45, 1.7, wild), 1.0, near);
        let hills = calm * (8.0 * roughness * fbm2(q.x / 190.0, q.y / 190.0, 3, s + 4) + 2.5 * fbm2(q.x / 45.0, q.y / 45.0, 2, s + 5));
        let base = lerp(SEA_LEVEL - 11.0, SEA_LEVEL + 7.0, land) + land * hills;

        // The start lake, its shore pushed into lobes by noise.
        let (lake, radius) = self.lake();
        let d = (p - lake).length() / radius + 0.3 * fbm2(x / 45.0, z / 45.0, 2, s + 9);
        let lakeness = smoothstep(1.0, 0.5, d);
        let off_lake = smoothstep(0.95, 1.5, d);

        // Mountains: massifs that grow taller away from the window, terraced
        // where a regional mask says mesa; and the window's own smaller
        // peaks, always terraced.
        // Away from the start, massifs rise along the ranges (the massif
        // noise shapes peaks along them), plus a few lone ones in the wilds.
        let massif_noise = fbm2(q.x / 950.0, q.y / 950.0, 3, s + 11);
        let lone = smoothstep(-0.05, 0.35, massif_noise);
        let regional = (range * smoothstep(-0.35, 0.15, massif_noise)).max(0.35 * lone * wild);
        let massif = lerp(regional, lone, near) * land;
        let ridges = ridged2(q.x / 330.0, q.y / 330.0, 5, s + 23);
        let tall = 40.0 + 330.0 * smoothstep(250.0, 1400.0, from_window);
        let massif = massif * tall * ridges.powf(1.3);
        // A narrow transition: half-terraced hills grow risers that are
        // neither cliff nor slope.
        let mesa = smoothstep(0.2, 0.26, fbm2(q.x / 700.0, q.y / 700.0, 2, s + 41)) * lerp(mesa_country, 1.0, near);
        let step = 4.5 + 3.5 * (0.5 + 0.5 * perlin2(q.x / 500.0, q.y / 500.0, s + 43));
        // Only real heights terrace: low swells stay smooth hills.
        let massif = lerp(massif, self.terrace(massif, step, q), mesa * smoothstep(4.0, 14.0, massif)) * off_lake;
        let local = around * smoothstep(0.05, 0.3, fbm2(x / 110.0 + 13.0, z / 110.0 - 7.0, 3, s + 31));
        let local = local * 34.0 * (0.3 + 0.8 * ridged2(x / 38.0, z / 38.0, 3, s + 37));
        let local = self.terrace(local, 5.0, q) * off_lake;
        // Great peaks: knife-edged crests of a sharper ridged noise, raised
        // where a range runs high and the massif noise agrees, far from the
        // start only. Added after the terraces: peaks aren't mesas.
        let far = smoothstep(1200.0, 2400.0, from_window);
        let peak_mask = smoothstep(0.3, 0.8, range) * smoothstep(-0.25, 0.25, massif_noise) * land * far * off_lake;
        let peaks = if peak_mask > 0.0 {
            // Broad bodies (a slow noise) with ridged crests on them: a
            // sharp ridged noise alone made a forest of needles.
            let body = smoothstep(-0.15, 0.55, fbm2(q.x / 700.0, q.y / 700.0, 3, s + 153));
            let crest = ridged2(q.x / 380.0, q.y / 380.0, 4, s + 151);
            peak_mask * PEAK_HEIGHT * body * (0.55 + 0.45 * crest.powf(1.5))
        } else {
            0.0
        };
        let mountain = massif.max(local) + peaks;
        // Meadows: high grassy plateaus between the ranges, on a gentle
        // swell of their own; the land ramps up to them over a few hundred
        // units.
        // (Near the start, `far` is 0: skip the noises.)
        let meadow = if far > 0.0 { smoothstep(0.25, 0.5, fbm2(q.x / 3500.0, q.y / 3500.0, 2, s + 167)) * (1.0 - range) * land * far * off_lake } else { 0.0 };
        let base = if meadow > 0.0 {
            let plateau = MEADOW.0 + (MEADOW.1 - MEADOW.0) * (0.5 + 0.5 * fbm2(q.x / 900.0, q.y / 900.0, 2, s + 169)) + hills;
            lerp(base, base.max(plateau), meadow)
        } else {
            base
        };

        // Biomes (`docs/biomes.md`): deserts grow dunes, long ridges
        // across a prevailing wind, wobbled so they curve and break.
        let biome = self.climate(p).biome();
        let base = if biome.desert > 0.0 {
            let u = (q.x * 0.8 + q.y * 0.6) / 42.0 + 1.6 * fbm2(q.x / 260.0, q.y / 260.0, 2, s + 185);
            let crest = (0.5 + 0.5 * (u * std::f32::consts::TAU).sin()).powi(3);
            let tall = 3.0 + 6.0 * (0.5 + 0.5 * fbm2(q.x / 600.0, q.y / 600.0, 2, s + 187));
            base + biome.desert * land * smoothstep(SEA_LEVEL + 1.0, SEA_LEVEL + 6.0, base) * crest * tall
        } else {
            base
        };

        // Summits ease off above 600, so nothing reaches `WORLD_TOP`.
        let raised = base + mountain;
        let raised = if raised > 600.0 { 600.0 + 90.0 * ((raised - 600.0) / 90.0).tanh() } else { raised };
        let height = lerp(raised, SEA_LEVEL - 6.0, lakeness);
        // Kinds of mountain, by slow regions.
        let (frozen, stony) = if far > 0.0 {
            let frozen = far * smoothstep(0.15, 0.4, fbm2(q.x / 5000.0, q.y / 5000.0, 2, s + 171));
            (frozen, far * (1.0 - frozen) * smoothstep(0.2, 0.45, fbm2(q.x / 4500.0, q.y / 4500.0, 2, s + 173)))
        } else {
            (0.0, 0.0)
        };

        // Rock: terraces, and peaks above a ragged rock line.
        let rock_line = 70.0 + 25.0 * perlin2(q.x / 160.0, q.y / 160.0, s + 59);
        let rock = (mesa * smoothstep(0.5, 2.5, massif))
            .max(smoothstep(0.5, 2.5, local))
            .max(smoothstep(rock_line - 6.0, rock_line + 6.0, height) * smoothstep(2.0, 8.0, mountain));

        // Caves, kept out from under water.
        let cave = 0.11
            * smoothstep(0.15, 0.45, fbm2(q.x / 350.0, q.y / 350.0, 2, s + 61))
            * smoothstep(SEA_LEVEL + 4.0, SEA_LEVEL + 10.0, height)
            * (1.0 - lakeness);

        // Deep caves, entrances and ravines: away from the start only, and
        // for ravines on land.
        let deep = smoothstep(300.0, 450.0, from_window);
        let entrance = deep
            * smoothstep(0.42, 0.58, fbm2(q.x / 260.0, q.y / 260.0, 2, s + 141))
            * smoothstep(SEA_LEVEL + 10.0, SEA_LEVEL + 16.0, height);
        let ravine = {
            let line = perlin2(q.x / 800.0, q.y / 800.0, s + 131).abs() * 800.0 / 1.6;
            let mask = deep * land * smoothstep(0.15, 0.4, fbm2(q.x / 3000.0, q.y / 3000.0, 2, s + 137));
            let half = mask * (4.0 + 6.0 * (0.5 + 0.5 * perlin2(q.x / 300.0, q.y / 300.0, s + 139)));
            let depth = 30.0 + 50.0 * (0.5 + 0.5 * perlin2(q.x / 500.0, q.y / 500.0, s + 143));
            Vec3::new(line, half, depth)
        };
        let dry = 1.0 - lakeness;

        Shape { height, rock, cave, patch: fbm2(q.x / 25.0, q.y / 25.0, 2, s + 67), water: SEA_LEVEL, continent, deep, dry, entrance, ravine, frozen, stony, biome }
    }

    /// The climate at `p` (`docs/biomes.md`): heat and moisture from slow
    /// noises a few km across (on the same warped coordinates as the
    /// shape, so regions and biomes share their wobble), both 0.5 within
    /// 600 of the start and easing to their own values by 1500.
    pub fn climate(&self, p: Vec2) -> Climate {
        let s = self.seed;
        let warp = Vec2::new(fbm2(p.x / 420.0, p.y / 420.0, 3, s + 1), fbm2(p.x / 420.0 + 5.2, p.y / 420.0 + 1.3, 3, s + 2));
        let q = p + warp * 90.0;
        let near = smoothstep(1500.0, 600.0, (p - self.window_centre()).length());
        let heat = 0.5 + 0.75 * fbm2(q.x / 5200.0 + 31.0, q.y / 5200.0 - 17.0, 3, s + 181);
        let moist = 0.5 + 0.75 * fbm2(q.x / 3900.0 - 7.0, q.y / 3900.0 + 23.0, 3, s + 183);
        Climate { heat: lerp(heat.clamp(0.0, 1.0), 0.5, near), moist: lerp(moist.clamp(0.0, 1.0), 0.5, near) }
    }

    /// Terraces `raw` into flat ledges `step` apart with steep risers. The
    /// ledge edges are pushed around by noise, so they aren't contour rings,
    /// and the riser's share of each step varies.
    fn terrace(&self, raw: f32, step: f32, q: Vec2) -> f32 {
        let s = self.seed;
        let jitter = 0.4 * step * fbm2(q.x / 70.0, q.y / 70.0, 2, s + 47) * smoothstep(0.0, step, raw);
        let u = (raw + jitter).max(0.0) / step;
        let edge = 0.78 + 0.1 * perlin2(q.x / 200.0, q.y / 200.0, s + 53);
        let rise = ((u.fract() - edge) / (1.0 - edge)).max(0.0);
        (u.floor() + rise) * step
    }

    /// The columns of a block whose sample `(i, k)` sits at world
    /// `origin + (i, k) · step`.
    pub fn columns(&self, origin: IVec2, step: i32, n: [usize; 2]) -> Columns {
        // One extra column each side, for the slope.
        let (wx, wz) = (n[0] + 2, n[1] + 2);
        let at = |i: usize, k: usize| (origin + (IVec2::new(i as i32, k as i32) - 1) * step).as_vec2();
        let shapes: Vec<Shape> = (0..wx * wz)
            .map(|j| {
                let p = at(j % wx, j / wx);
                self.shape(p.x, p.y)
            })
            .collect();
        let h = |i: usize, k: usize| shapes[i + wx * k].height;
        let (mut min, mut max, mut any_caves, mut any_deep, mut ravine) = (f32::MAX, f32::MIN, false, false, 0.0f32);
        let mut columns = Vec::with_capacity(n[0] * n[1]);
        for k in 1..=n[1] {
            for i in 1..=n[0] {
                let shape = shapes[i + wx * k];
                let gx = (h(i + 1, k) - h(i - 1, k)) / (2 * step) as f32;
                let gz = (h(i, k + 1) - h(i, k - 1)) / (2 * step) as f32;
                let slope = (gx * gx + gz * gz).sqrt();
                // Facing the sun: the downhill direction is −∇h.
                let sunny = if slope > 0.05 { (-Vec2::new(gx, gz) / slope).dot(SUNWARD) * slope.min(1.0) } else { 0.0 };
                // Tundra: snow down to the shore; deserts and savanna none.
                let b = shape.biome;
                let snow_line = SNOW_LINE + SNOW_WAVER * shape.patch + 45.0 * sunny - 110.0 * shape.frozen + 1000.0 * shape.stony.powi(2)
                    - (SNOW_LINE - SEA_LEVEL) * smoothstep(0.35, 0.75, b.tundra + 0.15 * shape.patch)
                    + 300.0 * (b.desert + b.savanna).min(1.0);
                // High above the line snow lies on any ground: the shader
                // bares steep faces by the mesh's own normal (smooth, unlike
                // this per-sample slope, which speckles rugged peaks).
                let holds = SNOW_SLOPE + 0.45 * shape.frozen + 4.0 * smoothstep(snow_line, snow_line + 120.0, shape.height);
                let top = if shape.height > snow_line && slope < holds {
                    Material::Snow
                } else if shape.rock > 0.5 || slope > 1.25 {
                    Material::Stone
                } else if shape.height < shape.water - GRAVEL_DEPTH + 1.5 * shape.patch {
                    Material::Gravel
                } else if shape.height < shape.water + 1.2 + 0.8 * shape.patch {
                    Material::Sand
                } else if b.desert + 0.2 * shape.patch > 0.5 {
                    // The desert: sand, on slopes too.
                    Material::Sand
                } else if slope > 0.95 + 0.25 * shape.patch {
                    // Steep banks show earth.
                    Material::Dirt
                } else {
                    Material::Grass
                };
                min = min.min(shape.height);
                max = max.max(shape.height);
                any_caves |= shape.cave > 0.0;
                any_deep |= shape.deep > 0.0;
                ravine = ravine.max(if shape.ravine.y > 0.0 { shape.ravine.z } else { 0.0 });
                let low = (0..9).filter(|&j| j != 4).map(|j| h(i + j % 3 - 1, k + j / 3 - 1)).fold(f32::MAX, f32::min);
                columns.push(Column { shape, scale: 1.0 / (1.0 + slope * slope).sqrt(), top, low });
            }
        }
        Columns {
            origin,
            step,
            n,
            columns,
            min,
            max,
            any_caves: any_caves && step <= CAVE_MAX_STEP,
            any_deep: any_deep && step <= DEEP_MAX_STEP,
            ravine,
        }
    }

    /// A sample's signed distance at world `p` of a column (positive in
    /// rock), with the distance before caves and whether a formation
    /// (`add_formations`) made it rock.
    /// `forms`: the formations of the column's cell ([`Self::column_formations`]).
    fn distance_at(&self, column: &Column, p: IVec3, step: i32, forms: &[Formation]) -> (f32, f32, bool) {
        let s = self.seed;
        let shape = &column.shape;
        let depth = shape.height - p.y as f32;
        let margin = 2.0 * step as f32;
        let mut distance = depth * column.scale;
        let rock_amplitude = ROCK_AMPLITUDE * shape.rock * (4.0 / step as f32).min(1.0);
        if rock_amplitude > 0.0 && distance.abs() < rock_amplitude + margin {
            let q = p.as_vec3() * ROCK_NOISE;
            distance += rock_amplitude * perlin3(q.x, q.y, q.z, s + 71);
        }
        let base = distance;
        distance = self.carve(column, p, step, depth, distance, margin);
        let carved = distance;
        if distance < base {
            let v = p.as_vec3();
            for f in forms {
                distance = distance.max(f.inside(v));
            }
        }
        (distance, base, distance > carved)
    }

    /// The sample at world `p` of a column, from its [`distance_at`]
    /// (`Self::distance_at`) and those of the samples a step `above` and
    /// `below` it (asked only by a cave wall).
    fn sample(&self, column: &Column, p: IVec3, step: i32, (distance, base, formed): (f32, f32, bool), above: impl FnOnce() -> f32, below: impl FnOnce() -> f32) -> Sample {
        let shape = &column.shape;
        let depth = shape.height - p.y as f32;
        // Layers by depth below the surface, less the step: a coarse chunk's
        // solid sample next to the surface can be a whole step down, and must
        // still show the top layer, or the layers band along the contours.
        let layer = depth - (step - 1) as f32;
        let material = match column.top {
            Material::Grass if layer > 5.0 => Material::Stone,
            Material::Grass if layer > 1.5 => Material::Dirt,
            Material::Dirt if layer > 4.0 => Material::Stone,
            Material::Sand | Material::Gravel if layer > 3.0 => Material::Stone,
            Material::Snow if layer > 1.5 => Material::Stone,
            m => m,
        };
        let material = if formed { material } else { self.underground(p, step, depth, base, distance, material, above, below) };
        Sample::new(density_from_distance(distance / step as f32), material)
    }

    /// Caves of every kind carved into `distance` at `p` (`depth` below the
    /// column's surface).
    fn carve(&self, column: &Column, p: IVec3, step: i32, depth: f32, mut distance: f32, margin: f32) -> f32 {
        let s = self.seed;
        let shape = &column.shape;
        let y = p.y as f32;
        if shape.cave > 0.0 && step <= CAVE_MAX_STEP && depth > CAVE_DEPTH.0 && depth < CAVE_DEPTH.1 && y > CAVE_FLOOR && distance > -margin {
            // Narrowing to nothing at the band's ends and toward the floor.
            let band = smoothstep(CAVE_DEPTH.0, CAVE_DEPTH.0 + 5.0, depth)
                * smoothstep(CAVE_DEPTH.1, CAVE_DEPTH.1 - 8.0, depth)
                * smoothstep(CAVE_FLOOR, CAVE_FLOOR + 6.0, y);
            let radius = shape.cave * band;
            let q = p.as_vec3() / CAVE_SCALE;
            let a = perlin3(q.x, q.y * 1.6, q.z, s + 73).abs();
            // Cheap reject: the tunnel needs both noises near zero.
            if a < radius + margin / CAVE_DISTANCE {
                let b = perlin3(q.x + 31.7, q.y * 1.6, q.z - 11.3, s + 79).abs();
                distance = distance.min((a.max(b) - radius) * CAVE_DISTANCE);
            }
        }
        if shape.deep > 0.0 && distance > -margin {
            distance = self.carve_deep(column, p, step, depth, distance, margin);
        }
        distance
    }

    /// Caverns carved into `distance` at `v`, `depth` under the surface,
    /// where deep caves are `allow`ed: squashed blobs, more of them deeper,
    /// with pillars standing in them.
    fn cavern(&self, v: Vec3, depth: f32, allow: f32, margin: f32, mut distance: f32) -> f32 {
        let s = self.seed;
        let fade = allow * smoothstep(CAVERN_COVER, CAVERN_COVER + 18.0, depth);
        let threshold = 0.6 - 0.1 * smoothstep(30.0, 140.0, depth) + (1.0 - fade) * 0.8;
        let q = v / Vec3::new(CAVERN_SCALE.0, CAVERN_SCALE.1, CAVERN_SCALE.0);
        let c = perlin3(q.x, q.y, q.z, s + 101);
        // The second octave adds at most about 0.3.
        if c + 0.3 > threshold - margin / CAVERN_DISTANCE {
            let c = c + 0.35 * perlin3(q.x * 2.3 + 7.1, q.y * 2.3, q.z * 2.3 - 3.7, s + 103);
            let cavern = (threshold - c) * CAVERN_DISTANCE;
            if cavern < distance {
                let pillar = perlin3(v.x / PILLAR_SCALE.0, v.y / PILLAR_SCALE.1, v.z / PILLAR_SCALE.0, s + 107);
                distance = distance.min(cavern.max((pillar - 0.45) * PILLAR_DISTANCE));
            }
        }
        distance
    }

    /// The stalactites and stalagmites of a [`FORM_CELL`] cell: at most one
    /// per cavern the cell's centre column passes through (found by
    /// scanning the cavern field up it), hanging from its ceiling, rising
    /// from its floor, or both meeting as a column. A function of the cell
    /// alone, cached per thread. They only ever add rock, so where the scan
    /// differs from the full carve (tunnels, the sea band) one is at worst
    /// buried.
    pub fn formations(&self, cell: IVec2) -> std::sync::Arc<[Formation]> {
        if let Some(f) = FORMS.with(|f| f.borrow().get(&(self.seed, cell)).cloned()) {
            return f;
        }
        let f: std::sync::Arc<[Formation]> = self.place_formations(cell).into();
        FORMS.with(|m| {
            let mut m = m.borrow_mut();
            if m.len() > 1 << 16 {
                m.clear();
            }
            m.insert((self.seed, cell), f.clone());
        });
        f
    }

    fn place_formations(&self, cell: IVec2) -> Vec<Formation> {
        let roll = |k: u32| hash((cell.x as u32).wrapping_mul(0x8da6_b343) ^ (cell.y as u32).wrapping_mul(0xd816_3841) ^ self.seed.wrapping_mul(0xcb1a_b31f) ^ k.wrapping_mul(0x1656_67b1));
        let unit = |k: u32| (roll(k) >> 8) as f32 / (1u32 << 24) as f32;
        if roll(0) % 100 >= FORM_CHANCE {
            return Vec::new();
        }
        // Well inside the cell, so a cone never reaches the next one.
        let centre = (cell.as_vec2() + Vec2::new(0.3 + 0.4 * unit(1), 0.3 + 0.4 * unit(2))) * FORM_CELL;
        let shape = self.shape(centre.x, centre.y);
        if shape.deep <= 0.0 {
            return Vec::new();
        }
        let column = Column { shape, scale: 1.0, top: Material::Stone, low: shape.height };
        let top = (shape.height - CAVERN_COVER).floor() as i32;
        let mut out = Vec::new();
        let mut run: Option<i32> = None;
        for y in DEEP_FLOOR.ceil() as i32..=top + 1 {
            let open = y <= top && {
                let allow = Self::deep_allowed(&column, y as f32);
                allow > 0.0 && self.cavern(Vec3::new(centre.x, y as f32, centre.y), shape.height - y as f32, allow, 0.0, f32::INFINITY) < -0.5
            };
            match (open, run) {
                (true, None) => run = Some(y),
                (false, Some(lo)) => {
                    run = None;
                    let (lo, hi) = (lo as f32, y as f32);
                    let height = hi - lo;
                    if height < 6.0 || out.len() >= 2 {
                        continue;
                    }
                    let k = 10 * out.len() as u32;
                    let kind = roll(3 + k) % 10;
                    let len = height * (0.2 + 0.25 * unit(4 + k));
                    let radius = (0.7 + 0.14 * len).min(2.4);
                    if kind < 4 || kind == 9 && height < 16.0 {
                        out.push(Formation { centre, base: lo - 1.5, tip: lo + if kind == 9 { height * 0.6 } else { len }, radius });
                    }
                    if (4..8).contains(&kind) || kind == 9 && height < 16.0 {
                        out.push(Formation { centre, base: hi + 1.5, tip: hi - if kind == 9 { height * 0.6 } else { len }, radius: radius * 0.85 });
                    }
                }
                _ => {}
            }
        }
        out
    }

    /// The formations a column at world `xz` may meet: its cell's, where
    /// deep caves are carved at this step.
    fn column_formations(&self, column: &Column, xz: IVec2, step: i32) -> std::sync::Arc<[Formation]> {
        if step > DEEP_MAX_STEP || column.shape.deep <= 0.0 {
            return std::sync::Arc::new([]);
        }
        self.formations((xz.as_vec2() / FORM_CELL).floor().as_ivec2())
    }

    /// The material of a solid sample below the surface layers: deep stone
    /// low down; on a cave's floor (open `above`) gravel, or moss where it
    /// grows, on its walls too but not its ceilings (open `below`).
    /// `base`: the distance before caves; `distance`: after.
    #[allow(clippy::too_many_arguments)]
    fn underground(&self, p: IVec3, step: i32, depth: f32, base: f32, distance: f32, material: Material, above: impl FnOnce() -> f32, below: impl FnOnce() -> f32) -> Material {
        let y = p.y as f32;
        let mut material = material;
        if material == Material::Stone && y < DEEP_STONE_Y + DEEP_STONE_BLEND {
            // Dithered per sample: the vertex weights blend the band.
            let t = smoothstep(DEEP_STONE_Y + DEEP_STONE_BLEND, DEEP_STONE_Y - DEEP_STONE_BLEND, y);
            let h = (hash(p.x as u32 ^ (p.y as u32).wrapping_mul(0x9e37_79b9) ^ (p.z as u32).wrapping_mul(0x85eb_ca6b) ^ self.seed) >> 8) as f32 / (1u32 << 24) as f32;
            if h < t {
                material = Material::DeepStone;
            }
        }
        // Only a solid sample by a cave wall, well under the surface layers.
        let carved = distance < base - 1e-3;
        if !carved || distance <= 0.0 || distance > 2.0 * step as f32 || depth < 4.0 + step as f32 {
            return material;
        }
        let q = p.as_vec3() / MOSS_SCALE;
        let mossy = perlin3(q.x, q.y * 1.5, q.z, self.seed + 141) > MOSS;
        if above() <= 0.0 {
            return if mossy { Material::Moss } else { Material::Gravel };
        }
        if mossy && below() > 0.0 {
            return Material::Moss;
        }
        material
    }

    /// How much deep caves and ravines may carve at height `y` of a column,
    /// 0 to 1: never near water at its height (`docs/caves-and-mountains.md`).
    fn deep_allowed(column: &Column, y: f32) -> f32 {
        let shape = &column.shape;
        // Near a lake or river, only 30 under the ground: below any bed.
        let water = shape.dry.max(smoothstep(shape.height - 30.0, shape.height - 40.0, y));
        // The sea's band, where any column round is low enough to be sea.
        let band = smoothstep(SEA_LEVEL - SEA_BAND.0 - 10.0, SEA_LEVEL - SEA_BAND.0, y) * smoothstep(SEA_LEVEL + SEA_BAND.1 + 4.0, SEA_LEVEL + SEA_BAND.1, y);
        let sea = 1.0 - band * smoothstep(SEA_LEVEL + 8.0, SEA_LEVEL + 4.0, column.low);
        shape.deep * water * sea * smoothstep(DEEP_FLOOR, DEEP_FLOOR + 10.0, y)
    }

    /// Carves the deep caves and ravines into `distance` at `p` (`depth`
    /// below the column's surface).
    fn carve_deep(&self, column: &Column, p: IVec3, step: i32, depth: f32, mut distance: f32, margin: f32) -> f32 {
        let s = self.seed;
        let shape = &column.shape;
        let y = p.y as f32;
        let allow = Self::deep_allowed(column, y);
        if allow <= 0.0 {
            return distance;
        }
        let v = p.as_vec3();
        // Ravines: a slot along a line, narrowing to a V at its depth.
        let [off, half, deep] = shape.ravine.to_array();
        if half > 0.0 && depth < deep {
            let t = (depth / deep).max(0.0);
            let w = half * allow * (1.0 - t * t);
            distance = distance.min(off - w);
        }
        if step <= DEEP_MAX_STEP && depth > CAVERN_COVER {
            distance = self.cavern(v, depth, allow, margin, distance);
        }
        if step > DEEP_MAX_STEP {
            return distance;
        }
        // Tunnels and crawlways stay under the ground, but at entrances.
        let open = smoothstep(3.0, 8.0, depth).max(shape.entrance) * allow;
        if open <= 0.0 {
            return distance;
        }
        // How wide the tunnels run here: asked only once a tunnel's cheap
        // reject (at its widest) passes, as most rock samples never do.
        let mut wide = None;
        for (scale, (narrow, widen), seeds) in [(TUNNEL_SCALE, (0.05, 0.07), (109, 113)), (CRAWL_SCALE, (0.08, 0.04), (127, 131))] {
            let units = scale / 1.6;
            let q = v / scale;
            let a = perlin3(q.x, q.y * 1.4, q.z, s + seeds.0).abs();
            // `wide` is "about" 0..1: the bound leaves it room.
            if a >= (narrow + 1.5 * widen) * open + margin / units {
                continue;
            }
            let wide = *wide.get_or_insert_with(|| 0.5 + 0.5 * perlin3(v.x / 120.0, v.y / 120.0, v.z / 120.0, s + 117));
            let radius = (narrow + widen * wide) * open;
            if a < radius + margin / units {
                let b = perlin3(q.x + 17.3, q.y * 1.4, q.z + 29.1, s + seeds.1).abs();
                distance = distance.min((a.max(b) - radius) * units);
            }
        }
        distance
    }

    /// Whether a block of `ny` samples from `y0` at `step` over these columns
    /// is all one side of the surface: `Some(solid)` if so.
    pub fn uniform(columns: &Columns, y0: i32, ny: usize) -> Option<bool> {
        columns.bounds().uniform(y0, ny)
    }

    /// The samples over `columns`, `ny` of them up from `y0` at the
    /// columns' step, X-major (`x + nx · (y + ny · z)`).
    pub fn fill(&self, columns: &Columns, y0: i32, ny: usize) -> Vec<Sample> {
        let [nx, nz] = columns.n;
        let step = columns.step;
        let mut out = vec![Sample::AIR; nx * ny * nz];
        let mut distances = Vec::with_capacity(ny);
        for k in 0..nz {
            for i in 0..nx {
                let column = &columns.columns[i + nx * k];
                let x = columns.origin.x + i as i32 * step;
                let z = columns.origin.y + k as i32 * step;
                let at = |j: i32| IVec3::new(x, y0 + j * step, z);
                let forms = self.column_formations(column, IVec2::new(x, z), step);
                distances.clear();
                distances.extend((0..ny as i32).map(|j| self.distance_at(column, at(j), step, &forms)));
                for j in 0..ny {
                    // Past the block's ends, the neighbour is worked out
                    // alone: the same value a block holding it gets.
                    let above = || distances.get(j + 1).map_or_else(|| self.distance_at(column, at(j as i32 + 1), step, &forms).0, |d| d.0);
                    let below = || if j > 0 { distances[j - 1].0 } else { self.distance_at(column, at(-1), step, &forms).0 };
                    out[i + nx * (j + ny * k)] = self.sample(column, at(j as i32), step, distances[j], above, below);
                }
            }
        }
        out
    }

    /// Fills the dense window `terrain` with the world, at step 1 from its
    /// origin.
    pub fn generate(&self, terrain: &mut Terrain) {
        let [nx, ny, nz] = terrain.dims();
        let o = terrain.origin();
        // Slabs along z, one per thread: columns are a pure function of
        // position, so the slabs needn't know about each other.
        let threads = std::thread::available_parallelism().map_or(4, |n| n.get()).min(16);
        let slab = nz.div_ceil(threads);
        std::thread::scope(|scope| {
            for (k, out) in terrain.samples_mut().chunks_mut(nx * ny * slab).enumerate() {
                scope.spawn(move || {
                    let z0 = k * slab;
                    let depth = out.len() / (nx * ny);
                    let columns = self.columns(o.xz() + IVec2::new(0, z0 as i32), 1, [nx, depth]);
                    out.copy_from_slice(&self.fill(&columns, o.y, ny));
                });
            }
        });
    }

    /// The highest stone column inside the window (away from its edge and
    /// well under its top): where the spring goes. Returns the cell just
    /// above the surface.
    pub fn spring_cell(&self, terrain: &Terrain) -> UVec3 {
        let [nx, ny, nz] = terrain.dims();
        let ceiling = ny as f32 - 14.0;
        let mut best = (f32::MIN, UVec3::ZERO);
        let margin = 20;
        for z in (margin..nz - margin).step_by(2) {
            for x in (margin..nx - margin).step_by(2) {
                let c = self.shape(x as f32, z as f32);
                if c.rock > 0.5 && c.height < ceiling && c.height > best.0 {
                    best = (c.height, UVec3::new(x as u32, c.height.ceil() as u32 + 1, z as u32));
                }
            }
        }
        best.1
    }
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Nothing the generator makes reaches below `GROUND_FLOOR`: sampled
    /// over 80 km (oceans, ranges) and around the start (lakes, rivers), every surface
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
        // Far and wide, the shape before lakes and rivers (which carve only
        // down to their water, above the sea; tracing rivers everywhere
        // would take minutes); near the start, all of it.
        for _ in 0..40_000 {
            let (x, z) = (next(), next());
            lowest = lowest.min(g.raw_shape(x, z).height);
        }
        for z in (-300..300).step_by(7) {
            for x in (-300..300).step_by(7) {
                lowest = lowest.min(g.shape(x as f32, z as f32).height);
            }
        }
        assert!(lowest > GROUND_FLOOR + 1.0, "ground at {lowest}");
        const { assert!(CAVE_FLOOR > GROUND_FLOOR && DEEP_FLOOR > GROUND_FLOOR) };
        // Around the start (lake, river, caves): a block just under the floor
        // is all solid.
        let columns = g.columns(IVec2::new(-60, -60), 1, [64, 64]);
        assert!(columns.bounds().min > GROUND_FLOOR + 1.0);
        let block = g.fill(&columns, GROUND_FLOOR as i32 - 63, 64);
        assert!(block.iter().all(|s| s.is_solid()));
    }

    #[test]
    fn a_block_matches_the_window_where_they_overlap() {
        let gen = WorldGen::default();
        let mut terrain = Terrain::new(UVec3::new(1, 1, 1));
        gen.generate(&mut terrain);
        let [nx, ny, nz] = terrain.dims();
        // A block straddling the window's corner.
        let origin = IVec3::new(30, 0, 40);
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
            let y0 = (columns.min as i32 - 20 * step).max(-200);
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
            for y0 in (-400..600).step_by(40) {
                if let Some(solid) = WorldGen::uniform(&columns, y0, 16) {
                    let block = gen.fill(&columns, y0, 16);
                    assert!(block.iter().all(|s| s.is_solid() == solid), "{origin} step {step} y0 {y0}");
                }
            }
        }
    }

    #[test]
    fn the_window_is_inland_with_a_lake_and_a_spring() {
        let gen = WorldGen::default();
        let w = gen.window;
        // The border is dry land.
        for t in 0..100 {
            let f = t as f32 / 100.0;
            for p in [Vec2::new(f * w.x, 0.0), Vec2::new(f * w.x, w.y), Vec2::new(0.0, f * w.y), Vec2::new(w.x, f * w.y)] {
                let h = gen.shape(p.x, p.y).height;
                assert!(h > SEA_LEVEL + 2.0, "border at {p} is {h}");
            }
        }
        let (lake, _) = gen.lake();
        assert!(gen.shape(lake.x, lake.y).height < SEA_LEVEL - 3.0);
        let mut terrain = Terrain::new(WINDOW_CHUNKS);
        gen.generate(&mut terrain);
        let spring = gen.spring_cell(&terrain);
        assert!(spring.y > 30, "spring at {spring}");
    }

    #[test]
    fn coarse_chunks_show_the_top_layer() {
        // Grass at every step: the solid sample next to the surface takes the
        // top material, however far down the step puts it.
        let gen = WorldGen::default();
        for step in [1, 2, 4, 8] {
            let columns = gen.columns(IVec2::new(1000, -800), step, [16, 16]);
            let y0 = (columns.min as i32 / step - 4) * step;
            let block = gen.fill(&columns, y0, 12);
            for c in 0..16 * 16 {
                if columns.columns[c].top != Material::Grass {
                    continue;
                }
                let first_solid = (0..12).rev().map(|j| block[c % 16 + 16 * (j + 12 * (c / 16))]).find(|s| s.is_solid());
                if let Some(s) = first_solid {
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
            if col.scale < 0.8 || col.shape.cave > 0.0 {
                continue;
            }
            let crossings = (0..123)
                .filter(|&j| block[c % 60 + 60 * (j + 124 * (c / 60))].is_solid() != block[c % 60 + 60 * (j + 1 + 124 * (c / 60))].is_solid())
                .count();
            assert!(crossings <= 1, "column {c} crosses {crossings} times");
        }
    }

    /// Every lake in the 24 × 24 cells around the start: a bowl under
    /// its level, closed by a rim at least a sample above it, the ground
    /// continuous across the cut, and the water level the bowl's.
    /// A land column well away from the start, water and ravines, high
    /// enough for deep caves under it.
    fn far_land(gen: &WorldGen, from: Vec2) -> Vec2 {
        (0..400)
            .map(|i| from + Vec2::new((i % 20) as f32, (i / 20) as f32) * 97.0)
            .find(|p| {
                let s = gen.shape(p.x, p.y);
                s.deep == 1.0 && s.dry == 1.0 && s.height > SEA_LEVEL + 30.0 && s.height < 200.0 && s.ravine.y == 0.0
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
            let columns = gen.columns(p.as_ivec2() - n as i32 / 2, 1, [n, n]);
            let (y0, ny) = (DEEP_FLOOR as i32, (columns.min - DEEP_FLOOR) as usize);
            let block = gen.fill(&columns, y0, ny);
            for k in 0..n {
                for i in 0..n {
                    let c = &columns.columns[i + n * k];
                    let mut run = 0;
                    for j in 0..ny {
                        let y = (y0 + j as i32) as f32;
                        if y > c.shape.height - 15.0 {
                            break;
                        }
                        total += 1;
                        if !block[i + n * (j + ny * k)].is_solid() {
                            open += 1;
                            run += 1;
                            // Twenty open in a column: a cavern.
                            if run == 20 {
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

    /// No open sample below the ground beside water, from 6 under its bed
    /// to its level: a cave or ravine there would drain it.
    fn assert_dry_beside_water(gen: &WorldGen, origin: IVec2, n: usize) -> usize {
        let columns = gen.columns(origin, 1, [n, n]);
        let wet: Vec<bool> = columns.columns.iter().map(|c| c.shape.water > c.shape.height).collect();
        let lo = columns.columns.iter().filter(|c| c.shape.water > c.shape.height).map(|c| c.shape.height).fold(f32::MAX, f32::min);
        let hi = columns.columns.iter().filter(|c| c.shape.water > c.shape.height).map(|c| c.shape.water).fold(f32::MIN, f32::max);
        if lo > hi {
            return 0;
        }
        let y0 = (lo - 8.0).floor() as i32;
        let ny = (hi + 2.0 - y0 as f32).ceil() as usize;
        let block = gen.fill(&columns, y0, ny);
        let mut checked = 0;
        for k in 2..n - 2 {
            for i in 2..n - 2 {
                if !wet[i + n * k] {
                    continue;
                }
                let (bed, water) = (columns.columns[i + n * k].shape.height, columns.columns[i + n * k].shape.water);
                for dk in -2i32..=2 {
                    for di in -2i32..=2 {
                        let (a, b) = ((i as i32 + di) as usize, (k as i32 + dk) as usize);
                        let c = &columns.columns[a + n * b];
                        for j in 0..ny {
                            let y = (y0 + j as i32) as f32;
                            if y < bed - 6.0 || y > water + 1.0 || y > c.shape.height - 4.0 {
                                continue;
                            }
                            checked += 1;
                            assert!(block[a + n * (j + ny * b)].is_solid(), "open at {} y {y} beside water at {water}", origin + IVec2::new(a as i32, b as i32));
                        }
                    }
                }
            }
        }
        checked
    }

    #[test]
    fn caves_keep_away_from_water() {
        let gen = WorldGen::default();
        // Highland lakes (and their rivers) far from the start.
        let mut checked = 0;
        let mut lakes = 0;
        'lakes: for cz in -8..8 {
            for cx in -8..8 {
                let Some(lake) = gen.lake_at(IVec2::new(cx, cz)) else { continue };
                if gen.shape(lake.centre.x, lake.centre.y).deep < 1.0 {
                    continue;
                }
                let n = (lake.reach() * 2.0).min(200.0) as usize;
                checked += assert_dry_beside_water(&gen, lake.centre.as_ivec2() - n as i32 / 2, n);
                lakes += 1;
                if lakes == 3 {
                    break 'lakes;
                }
            }
        }
        // A coast: walk out from the start until the sea.
        let coast = (0..4000)
            .map(|i| Vec2::new(122.0, 122.0) + Vec2::new(1.0, 0.6) * (i as f32 * 8.0))
            .find(|p| {
                let s = gen.shape(p.x, p.y);
                s.deep == 1.0 && s.height < SEA_LEVEL - 2.0
            })
            .expect("no sea");
        checked += assert_dry_beside_water(&gen, coast.as_ivec2() - 60, 120);
        println!("{lakes} lakes and a coast at {coast}: {checked} samples beside water");
        assert!(lakes >= 2 && checked > 10_000);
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
                let columns = gen.columns(IVec2::new(x, z), 1, [1, 1]);
                let y = (s.height - 6.0).floor() as i32;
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

    #[test]
    fn lakes_hold_their_water() {
        let gen = WorldGen::default();
        let mut lakes = Vec::new();
        for cz in -12..12 {
            for cx in -12..12 {
                lakes.extend(gen.lake_at(IVec2::new(cx, cz)));
            }
        }
        assert!(lakes.len() >= 10, "only {} lakes", lakes.len());
        for (i, lake) in lakes.iter().enumerate() {
            assert!(lake.level > SEA_LEVEL + 3.0);
            assert!(gen.shape(lake.centre.x, lake.centre.y).height < lake.level - 3.0, "{lake:?} has no bowl");
            // Reaches never overlap.
            for other in &lakes[i + 1..] {
                assert!((other.centre - lake.centre).length() > lake.reach() + other.reach());
            }
            let n = (lake.reach() / 2.0) as i32;
            let mut wet = 0;
            for k in -n..=n {
                for j in -n..=n {
                    let p = lake.centre + Vec2::new(j as f32, k as f32) * 2.0;
                    let (s, d) = (gen.shape(p.x, p.y), lake.distance(p, gen.seed));
                    assert_eq!(gen.water_level(p.x, p.y), s.water);
                    // The outlet (or a river ending here) cuts the rim.
                    if gen.river_carve(p, Some(lake)).is_some_and(|c| c.through < lake.level + 1.0) {
                        continue;
                    }
                    if d < LAKE_RIM {
                        assert_eq!(s.water, lake.level);
                    }
                    if (LAKE_SHORE..LAKE_RIM).contains(&d) {
                        assert!(s.height >= lake.level + 1.0 - 1e-3, "rim at {p} is {} under {lake:?}", s.height);
                    }
                    if s.height < lake.level && d < LAKE_RIM {
                        assert!(d < LAKE_SHORE, "water at {p} (d {d}) outside the shore");
                        wet += 1;
                    }
                    // Continuous: no steeper a quarter step on than the
                    // ground before the lake (whose terraces have risers) or a
                    // cirque wall (the cone, up to 10 per sample).
                    let q = gen.shape(p.x + 0.25, p.y).height;
                    let raw = (gen.raw_shape(p.x + 0.25, p.y).height - gen.raw_shape(p.x, p.y).height).abs();
                    assert!((q - s.height).abs() < raw + 2.5, "a step from {} to {q} at {p}", s.height);
                }
            }
            assert!(wet > 200, "{lake:?} holds only {wet} wet points");
        }
    }

    /// Rivers near the start: levels never rise; the channel holds water
    /// between banks over it; the ground stays continuous; most reach the
    /// sea or a lake; the index holds what tracing gives.
    #[test]
    fn rivers_run_down_between_their_banks() {
        let gen = WorldGen::default();
        let rivers = gen.rivers_over(Vec2::splat(-1500.0), Vec2::splat(1700.0), 0.0);
        assert!(rivers.len() >= 4, "only {} rivers", rivers.len());
        let mut ended = 0;
        for river in &rivers {
            let c = (river.head / LAKE_CELL).floor().as_ivec2();
            assert_eq!(gen.river_from(c).as_deref(), Some(&**river));
            let pts = &river.points;
            for w in pts.windows(2) {
                assert!(w[1].level <= w[0].level, "a river rises: {:?} -> {:?}", w[0], w[1]);
                assert!(w[1].level >= SEA_LEVEL);
            }
            let last = pts.last().unwrap();
            let into_lake = gen.lake_near(last.p).is_some_and(|(l, d)| d < LAKE_RIM && l.centre != river.head);
            if last.level <= SEA_LEVEL + 0.01 || into_lake {
                ended += 1;
            }
            // Across the channel at every 5th point, away from other water.
            for (k, q) in pts.iter().enumerate().step_by(5) {
                let next = pts[(k + 1).min(pts.len() - 1)].p - pts[k.saturating_sub(1)].p;
                let side = next.normalize_or_zero().perp();
                let alone = |p: Vec2| {
                    gen.river_hits(p).iter().flatten().filter(|h| h.distance < h.width + 12.0).count() == 1
                        && gen.lake_near(p).is_none_or(|(_, d)| d > LAKE_RIM + 0.3)
                        && gen.shape(p.x, p.y).height > SEA_LEVEL + 1.0
                };
                if !alone(q.p) || !alone(q.p + side * q.width * 1.3) || !alone(q.p - side * q.width * 1.3) {
                    continue;
                }
                let mid = gen.shape(q.p.x, q.p.y);
                assert!(mid.height < q.level - 0.3, "no water at {:?}: ground {}", q, mid.height);
                assert_eq!(Some(mid.water), gen.river_carve(q.p, None).and_then(|c| c.water).map(|w| w.1));
                for bank in [q.p + side * q.width * 1.3, q.p - side * q.width * 1.3] {
                    let h = gen.shape(bank.x, bank.y).height;
                    let hit = gen.river_hits(bank)[0].unwrap();
                    // In a bend, the bank can be another stretch's channel,
                    // or another (lower) stretch's cut: a shortcut.
                    let carve = gen.river_carve(bank, None).unwrap();
                    if hit.distance < hit.width * 1.2 || carve.cap < hit.cap() - 1e-3 {
                        continue;
                    }
                    assert!(h >= hit.level - 1e-3, "bank at {bank} ({h}) under the river's {}", hit.level);
                }
                // Continuous across it, no steeper than the raw ground's
                // own risers or the cut's walls.
                for t in -40..40 {
                    let p = q.p + side * t as f32;
                    let a = gen.shape(p.x, p.y).height;
                    let b = gen.shape(p.x + 0.25, p.y).height;
                    let raw = (gen.raw_shape(p.x + 0.25, p.y).height - gen.raw_shape(p.x, p.y).height).abs();
                    assert!((a - b).abs() < raw + 3.0, "a step from {a} to {b} at {p}");
                }
            }
        }
        assert!(ended * 2 >= rivers.len(), "only {ended} of {} rivers reach the sea or a lake", rivers.len());
    }
}

#[cfg(test)]
mod material_tests {
    use super::*;

    /// `docs/cave-lod.md`: a block [`Bounds::buried`] says lies under the
    /// surface is rock before caves at every sample (its rock noise
    /// included), so only a cave or a ravine opens there, and the cave walk
    /// can find it. Over hills, a ravine country, mountains and the sea.
    #[test]
    fn a_buried_block_is_rock_but_for_caves() {
        let gen = WorldGen::default();
        let mut checked = 0;
        for at in [IVec2::new(-60, -60), IVec2::new(840, 900), IVec2::new(1500, 1200), IVec2::new(-9600, -13800), IVec2::new(3000, -2500)] {
            let columns = gen.columns(at, 1, [64, 64]);
            let bounds = columns.bounds();
            // The highest block it calls buried, and one lower.
            let top = (bounds.min - 20.0) as i32;
            let mut y0 = top - 63;
            while bounds.buried((y0 + 63 + 1) as f32) {
                y0 += 1;
            }
            assert!(bounds.buried((y0 + 63) as f32));
            for y0 in [y0, y0 - 40] {
                for (n, column) in columns.columns.iter().enumerate() {
                    let xz = at + IVec2::new((n % 64) as i32, (n / 64) as i32);
                    let forms = gen.column_formations(column, xz, 1);
                    for j in 0..64 {
                        let (_, base, _) = gen.distance_at(column, IVec3::new(xz.x, y0 + j, xz.y), 1, &forms);
                        assert!(base > 0.0, "open before caves at {xz} y {} (ground {})", y0 + j, column.shape.height);
                    }
                }
                checked += 1;
            }
        }
        assert_eq!(checked, 10);
    }

    /// A deep block under far land: 64 × 64 columns from `DEEP_FLOOR` up.
    fn deep_block(gen: &WorldGen, at: IVec2) -> (Vec<Sample>, i32, usize) {
        let columns = gen.columns(at, 1, [64, 64]);
        let (y0, ny) = (DEEP_FLOOR as i32, 100usize);
        (gen.fill(&columns, y0, ny), y0, ny)
    }

    #[test]
    fn caves_have_gravel_floors_moss_and_deep_stone() {
        let gen = WorldGen::default();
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
                        assert!((y as f32) < DEEP_STONE_Y + DEEP_STONE_BLEND, "deep stone at {y}");
                    }
                    // Gravel lies on floors: open above it.
                    if m == Material::Gravel && j + 1 < ny {
                        assert!(!at(i, j + 1, k).is_solid(), "gravel under rock at {i} {y} {k}");
                    }
                }
            }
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
                    let xz = f.centre.round();
                    let y = (f.base + (f.tip - f.base) / 3.0).round();
                    let along = (y - f.tip) / (f.base - f.tip);
                    if f.radius * along * 0.85 < xz.distance(f.centre) + 0.1 {
                        continue;
                    }
                    let mid = IVec3::new(xz.x as i32, y as i32, xz.y as i32);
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
    use crate::voxel_terrain::world::lod::WORLD_TOP;

    #[test]
    fn great_peaks_rise_high_but_under_the_world_top() {
        let gen = WorldGen::default();
        let (mut top, mut over_450, mut meadows, mut n) = (f32::MIN, 0, 0, 0);
        let mut highest = Vec2::ZERO;
        for k in -100..100 {
            for i in -100..100 {
                let p = Vec2::new(i as f32 * 200.0 + 37.0, k as f32 * 200.0 - 11.0);
                let s = gen.raw_shape(p.x, p.y);
                n += 1;
                if s.height > top {
                    (top, highest) = (s.height, p);
                }
                over_450 += (s.height > 450.0) as u32;
                meadows += (s.height > MEADOW.0 && s.height < MEADOW.1 + 40.0 && s.rock < 0.5) as u32;
            }
        }
        // The crest near the highest sample, finely.
        for k in -60..=60 {
            for i in -60..=60 {
                top = top.max(gen.raw_shape(highest.x + i as f32 * 4.0, highest.y + k as f32 * 4.0).height);
            }
        }
        eprintln!("top {top} near {highest}, over 450: {over_450}, meadow-high soil {meadows} of {n}");
        assert!(top < WORLD_TOP as f32 - 20.0, "peak at {top}");
        assert!(top > 520.0, "highest peak only {top}");
        assert!(over_450 > 20, "{over_450} columns over 450");
        assert!(meadows > 200, "{meadows} high grassy columns");
    }
}
