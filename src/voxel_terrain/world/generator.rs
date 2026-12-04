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
//!   Caves are tunnels where two 3D noises are both near zero.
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

/// Chunks in the dense, editable, simulated window.
pub const WINDOW_CHUNKS: UVec3 = UVec3::new(4, 2, 4);

/// Amplitude of the 3D noise on rock, in samples. With the noise's
/// frequency (`ROCK_NOISE`), its vertical slope stays below 1, so on gentle
/// ground the surface stays a heightfield; only cliffs overhang. Broad and
/// gentle: rock leans and hollows in big shapes, its faces stay clean planes.
const ROCK_AMPLITUDE: f32 = 3.0;
const ROCK_NOISE: f32 = 1.0 / 22.0;

/// Caves lie between these depths below the column's surface.
const CAVE_DEPTH: (f32, f32) = (3.0, 42.0);
/// No cave reaches below this height, so nothing but solid rock lies under
/// the world's lowest chunk layer.
const CAVE_FLOOR: f32 = 6.0;
/// Cave noise wavelength, and its distance per noise unit (wavelength over
/// the noise's typical slope).
const CAVE_SCALE: f32 = 45.0;
const CAVE_DISTANCE: f32 = CAVE_SCALE / 1.6;
/// Caves are left out of chunks sampled coarser than this: they're
/// underground, and their tunnels would alias.
const CAVE_MAX_STEP: i32 = 2;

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
}

/// One column, ready to fill.
#[derive(Clone, Copy, Debug)]
struct Column {
    shape: Shape,
    /// `1 / √(1 + |∇h|²)`: turns a height difference into a distance.
    scale: f32,
    top: Material,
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
}

impl Bounds {
    /// Whether `ny` samples up from `y0` are all one side of the surface:
    /// `Some(solid)` if so.
    pub fn uniform(self, y0: i32, ny: usize) -> Option<bool> {
        let step = self.step as f32;
        let top = y0 as f32 + (ny as f32 - 1.0) * step;
        let margin = ROCK_AMPLITUDE + 2.0 * step + 1.0;
        let caves = if self.caves { CAVE_DEPTH.1 } else { 0.0 };
        if y0 as f32 > self.max + margin {
            Some(false)
        } else if top < self.min - margin - caves {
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
}

impl Columns {
    pub fn bounds(&self) -> Bounds {
        Bounds { min: self.min, max: self.max, step: self.step, caves: self.any_caves }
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
            shape.cave *= smoothstep(LAKE_RIM + 0.2, LAKE_RIM + 0.8, d);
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
        shape.cave *= smoothstep(6.0, 20.0, carve.edge);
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
    pub fn water_levels(&self, min: IVec2, max: IVec2) -> WaterLevels {
        let size = (max - min).max(IVec2::ZERO);
        let mut levels = Vec::with_capacity((size.x * size.y) as usize);
        let mut flowing = Vec::with_capacity(levels.capacity());
        for z in 0..size.y {
            for x in 0..size.x {
                let c = (min + IVec2::new(x, z)).as_vec2();
                let level = self.water_level(c.x, c.y);
                levels.push(level);
                flowing.push(level != SEA_LEVEL);
            }
        }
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
        let mountain = massif.max(local);

        let height = lerp(base + mountain, SEA_LEVEL - 6.0, lakeness);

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

        Shape { height, rock, cave, patch: fbm2(q.x / 25.0, q.y / 25.0, 2, s + 67), water: SEA_LEVEL, continent }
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
        let (mut min, mut max, mut any_caves) = (f32::MAX, f32::MIN, false);
        let mut columns = Vec::with_capacity(n[0] * n[1]);
        for k in 1..=n[1] {
            for i in 1..=n[0] {
                let shape = shapes[i + wx * k];
                let gx = (h(i + 1, k) - h(i - 1, k)) / (2 * step) as f32;
                let gz = (h(i, k + 1) - h(i, k - 1)) / (2 * step) as f32;
                let slope = (gx * gx + gz * gz).sqrt();
                let top = if shape.rock > 0.5 || slope > 1.25 {
                    Material::Stone
                } else if shape.height < shape.water + 1.2 + 0.8 * shape.patch {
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
                columns.push(Column { shape, scale: 1.0 / (1.0 + slope * slope).sqrt(), top });
            }
        }
        Columns { origin, step, n, columns, min, max, any_caves: any_caves && step <= CAVE_MAX_STEP }
    }

    /// The sample at world `p` of a column: density and material.
    fn sample(&self, column: &Column, p: IVec3, step: i32) -> Sample {
        let s = self.seed;
        let shape = &column.shape;
        let y = p.y as f32;
        let depth = shape.height - y;
        let margin = 2.0 * step as f32;
        let mut distance = depth * column.scale;
        let rock_amplitude = ROCK_AMPLITUDE * shape.rock * (4.0 / step as f32).min(1.0);
        if rock_amplitude > 0.0 && distance.abs() < rock_amplitude + margin {
            let q = p.as_vec3() * ROCK_NOISE;
            distance += rock_amplitude * perlin3(q.x, q.y, q.z, s + 71);
        }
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
        // Layers by depth below the surface, less the step: a coarse chunk's
        // solid sample next to the surface can be a whole step down, and must
        // still show the top layer, or the layers band along the contours.
        let depth = depth - (step - 1) as f32;
        let material = match column.top {
            Material::Grass if depth > 5.0 => Material::Stone,
            Material::Grass if depth > 1.5 => Material::Dirt,
            Material::Dirt if depth > 4.0 => Material::Stone,
            Material::Sand if depth > 3.0 => Material::Stone,
            m => m,
        };
        Sample::new(density_from_distance(distance / step as f32), material)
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
        for k in 0..nz {
            for i in 0..nx {
                let column = &columns.columns[i + nx * k];
                let x = columns.origin.x + i as i32 * step;
                let z = columns.origin.y + k as i32 * step;
                for j in 0..ny {
                    let p = IVec3::new(x, y0 + j as i32 * step, z);
                    out[i + nx * (j + ny * k)] = self.sample(column, p, step);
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
