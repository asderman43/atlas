//! The world generator: a pure function of world position.
//!
//! Nothing here depends on the world's size or on neighbouring samples in an
//! array, so a chunk generated on demand anywhere, at any LOD step, matches
//! the dense window bit for bit where the two meet (`docs/world-and-lod.md`).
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
//!   with entrances and ravines (`docs/caves-and-mountains.md`).
//! - **Density** is `density_from_distance(distance / step)`: at every LOD
//!   step the ramp spans about two samples, so coarse chunks stay smooth.

use std::{
    cell::RefCell,
    sync::{Arc, Mutex, OnceLock},
};

use bevy_math::prelude::*;
use bevy_platform::collections::HashMap;

use super::{
    noise::{fbm2, hash, perlin2, perlin3, ridged2, PERLIN3_SLOPE},
    terrain::{Terrain, STRIDE},
};
use atlas_voxel::{density_from_distance, APRON, Material, Sample};

/// The lowlands' height, in samples: the continent's low ground bottoms
/// out 11 under it, inland ground starts 7 over it.
pub const BASE_LEVEL: f32 = 17.3;
/// No generated surface lies below this: the lowlands bottom out at
/// `BASE_LEVEL - 11` (hills only raise land above it), and the deepest
/// caves stop at [`DEEP_FLOOR`]. Below it the
/// generator is solid rock (`lod::below_ground` skips such nodes unbuilt).
pub const GROUND_FLOOR: f32 = -124.0;
/// The deep caves (caverns, tunnels, crawlways) close above this.
pub const DEEP_FLOOR: f32 = -116.0;

/// Chunks in the dense, editable window.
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

thread_local! {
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

/// What a column's last worked-out sample showed of one cave noise: its
/// value `v` (NaN: none yet) at height `y`, and how far rounding may have
/// put it off. Up a column a noise moves at most its slope per unit
/// ([`PERLIN3_SLOPE`] times its y scale: x and z don't change), so a
/// sample near enough is proved past the noise's cheap reject without
/// working the noise out: the exact code would have rejected it too, so
/// the samples are the same bit for bit. Most rock is far from every cave.
#[derive(Clone, Copy)]
struct Last {
    y: f32,
    v: f32,
    err: f32,
}

impl Last {
    const NONE: Last = Last { y: 0.0, v: f32::NAN, err: 0.0 };

    /// The noise was `v` at `p`. The error allowed is the noise's rounding
    /// (its inputs round by about 1e-7 of the coordinates, a noise unit
    /// being 15 or more samples; its sums by a few 1e-7) with room to
    /// spare, at both samples.
    fn at(p: Vec3, v: f32) -> Last {
        let w = p.abs();
        Last { y: p.y, v, err: 1e-4 + 1e-6 * (w.x + w.y + w.z + 256.0) }
    }

    /// Whether the noise (or its absolute value, if that is what `v` is)
    /// at height `y` is surely at least `t`, given `slope` per unit.
    fn above(self, y: f32, t: f32, slope: f32) -> bool {
        self.v - slope * (y - self.y).abs() - self.err >= t
    }

    /// Whether the noise at height `y` is surely at most `t`.
    fn below(self, y: f32, t: f32, slope: f32) -> bool {
        self.v + slope * (y - self.y).abs() + self.err <= t
    }
}

/// [`Last`] of each cave noise whose cheap reject it can prove, for one
/// column filled bottom up.
#[derive(Clone, Copy)]
struct Proof {
    cave: Last,
    cavern: Last,
    tunnels: [Last; 2],
}

impl Default for Proof {
    fn default() -> Self {
        Proof { cave: Last::NONE, cavern: Last::NONE, tunnels: [Last::NONE; 2] }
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

/// Recent [`WorldGen::columns`], shared: the nodes stacked over one
/// footprint (same level, x and z index, any y) ask for the same columns,
/// about 4 ms a 64² block. The least recently asked go first once over
/// [`Self::LIMIT`] columns; a block being worked out is waited for, not
/// worked out twice. Thread-safe; clones share the cache.
#[derive(Clone, Default)]
pub struct ColumnCache(Arc<Mutex<ColumnMap>>);

/// Seed, window (its bits: the shape depends on its centre), origin, step
/// and size.
type ColumnKey = (u32, [u32; 2], IVec2, i32, [usize; 2]);

#[derive(Default)]
struct ColumnMap {
    blocks: HashMap<ColumnKey, (Arc<OnceLock<Arc<Columns>>>, u64)>,
    /// Columns held, and the clock for least recently used.
    held: usize,
    clock: u64,
}

impl ColumnCache {
    /// Columns kept: 256 blocks of 64², about 41 MB (`Column` is 40 bytes).
    pub const LIMIT: usize = 256 * 64 * 64;

    /// `gen.columns(origin, step, n)`, from the cache if there.
    pub fn columns(&self, gen: &WorldGen, origin: IVec2, step: i32, n: [usize; 2]) -> Arc<Columns> {
        let key = (gen.seed, gen.window.to_array().map(f32::to_bits), origin, step, n);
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
                    map.held -= oldest.4[0] * oldest.4[1];
                }
                let slot = Arc::new(OnceLock::new());
                map.blocks.insert(key, (slot.clone(), clock));
                map.held += size;
                slot
            }
        };
        slot.get_or_init(|| Arc::new(gen.columns(origin, step, n))).clone()
    }
}

impl WorldGen {
    /// The window's centre in x and z.
    pub fn window_centre(&self) -> Vec2 {
        self.window * 0.5
    }

    /// The shape of column `(x, z)`, in world samples.
    pub fn shape(&self, x: f32, z: f32) -> Shape {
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

        // Land, 0 on the lowlands to 1 inland; the window is always inland.
        // Continents tens of km across, with ragged edges.
        let continent = fbm2(q.x / 9000.0, q.y / 9000.0, 6, s + 3) + 0.1;
        let land = smoothstep(-0.12, 0.18, continent.max(0.6 * near));
        let calm = 0.45 + 0.55 * smoothstep(140.0, 420.0, from_window);
        let roughness = lerp(lerp(0.45, 1.7, wild), 1.0, near);
        let hills = calm * (8.0 * roughness * fbm2(q.x / 190.0, q.y / 190.0, 3, s + 4) + 2.5 * fbm2(q.x / 45.0, q.y / 45.0, 2, s + 5));
        let base = lerp(BASE_LEVEL - 11.0, BASE_LEVEL + 7.0, land) + land * hills;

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
        let massif = lerp(massif, self.terrace(massif, step, q), mesa * smoothstep(4.0, 14.0, massif));
        let local = around * smoothstep(0.05, 0.3, fbm2(x / 110.0 + 13.0, z / 110.0 - 7.0, 3, s + 31));
        let local = local * 34.0 * (0.3 + 0.8 * ridged2(x / 38.0, z / 38.0, 3, s + 37));
        let local = self.terrace(local, 5.0, q);
        // Great peaks: knife-edged crests of a sharper ridged noise, raised
        // where a range runs high and the massif noise agrees, far from the
        // start only. Added after the terraces: peaks aren't mesas.
        let far = smoothstep(1200.0, 2400.0, from_window);
        let peak_mask = smoothstep(0.3, 0.8, range) * smoothstep(-0.25, 0.25, massif_noise) * land * far;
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
        let meadow = if far > 0.0 { smoothstep(0.25, 0.5, fbm2(q.x / 3500.0, q.y / 3500.0, 2, s + 167)) * (1.0 - range) * land * far } else { 0.0 };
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
            base + biome.desert * land * smoothstep(BASE_LEVEL + 1.0, BASE_LEVEL + 6.0, base) * crest * tall
        } else {
            base
        };

        // Summits ease off above 600, so nothing reaches `WORLD_TOP`.
        let raised = base + mountain;
        let raised = if raised > 600.0 { 600.0 + 90.0 * ((raised - 600.0) / 90.0).tanh() } else { raised };
        let height = raised;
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

        // Caves.
        let cave = 0.11 * smoothstep(0.15, 0.45, fbm2(q.x / 350.0, q.y / 350.0, 2, s + 61)) * smoothstep(BASE_LEVEL + 4.0, BASE_LEVEL + 10.0, height);

        // Deep caves, entrances and ravines: away from the start only, and
        // for ravines on land.
        let deep = smoothstep(300.0, 450.0, from_window);
        let entrance = deep
            * smoothstep(0.42, 0.58, fbm2(q.x / 260.0, q.y / 260.0, 2, s + 141))
            * smoothstep(BASE_LEVEL + 10.0, BASE_LEVEL + 16.0, height);
        let ravine = {
            let line = perlin2(q.x / 800.0, q.y / 800.0, s + 131).abs() * 800.0 / 1.6;
            let mask = deep * land * smoothstep(0.15, 0.4, fbm2(q.x / 3000.0, q.y / 3000.0, 2, s + 137));
            let half = mask * (4.0 + 6.0 * (0.5 + 0.5 * perlin2(q.x / 300.0, q.y / 300.0, s + 139)));
            let depth = 30.0 + 50.0 * (0.5 + 0.5 * perlin2(q.x / 500.0, q.y / 500.0, s + 143));
            Vec3::new(line, half, depth)
        };

        Shape { height, rock, cave, patch: fbm2(q.x / 25.0, q.y / 25.0, 2, s + 67), deep, entrance, ravine, frozen, stony, biome }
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
                // Tundra: snow down to the lowlands; deserts and savanna none.
                let b = shape.biome;
                let snow_line = SNOW_LINE + SNOW_WAVER * shape.patch + 45.0 * sunny - 110.0 * shape.frozen + 1000.0 * shape.stony.powi(2)
                    - (SNOW_LINE - BASE_LEVEL) * smoothstep(0.35, 0.75, b.tundra + 0.15 * shape.patch)
                    + 300.0 * (b.desert + b.savanna).min(1.0);
                // High above the line snow lies on any ground: the shader
                // bares steep faces by the mesh's own normal (smooth, unlike
                // this per-sample slope, which speckles rugged peaks).
                let holds = SNOW_SLOPE + 0.45 * shape.frozen + 4.0 * smoothstep(snow_line, snow_line + 120.0, shape.height);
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
                min = min.min(shape.height);
                max = max.max(shape.height);
                any_caves |= shape.cave > 0.0;
                any_deep |= shape.deep > 0.0;
                ravine = ravine.max(if shape.ravine.y > 0.0 { shape.ravine.z } else { 0.0 });
                columns.push(Column::new(&shape, 1.0 / (1.0 + slope * slope).sqrt(), top));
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
    /// `proof`: what the column's samples so far showed of its caves.
    fn distance_at(&self, column: &Column, p: IVec3, step: i32, forms: &[Formation], proof: &mut Proof) -> (f32, f32, bool) {
        let s = self.seed;
        let shape = column;
        let depth = shape.height - p.y as f32;
        let margin = 2.0 * step as f32;
        let mut distance = depth * column.scale;
        let rock_amplitude = ROCK_AMPLITUDE * shape.rock * (4.0 / step as f32).min(1.0);
        if rock_amplitude > 0.0 && distance.abs() < rock_amplitude + margin {
            let q = p.as_vec3() * ROCK_NOISE;
            distance += rock_amplitude * perlin3(q.x, q.y, q.z, s + 71);
        }
        let base = distance;
        distance = self.carve(column, p, step, depth, distance, margin, proof);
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
    /// `moss`: the moss noise's [`Last`] up the column.
    #[allow(clippy::too_many_arguments)]
    fn sample(&self, column: &Column, p: IVec3, step: i32, (distance, base, formed): (f32, f32, bool), above: impl FnOnce() -> f32, below: impl FnOnce() -> f32, moss: &mut Last) -> Sample {
        let shape = column;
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
        let material = if formed { material } else { self.underground(p, step, depth, base, distance, material, above, below, moss) };
        Sample::new(density_from_distance(distance / step as f32), material)
    }

    /// Caves of every kind carved into `distance` at `p` (`depth` below the
    /// column's surface).
    #[allow(clippy::too_many_arguments)]
    fn carve(&self, column: &Column, p: IVec3, step: i32, depth: f32, mut distance: f32, margin: f32, proof: &mut Proof) -> f32 {
        let s = self.seed;
        let shape = column;
        let y = p.y as f32;
        if shape.cave > 0.0 && step <= CAVE_MAX_STEP && depth > CAVE_DEPTH.0 && depth < CAVE_DEPTH.1 && y > CAVE_FLOOR && distance > -margin {
            // Narrowing to nothing at the band's ends and toward the floor.
            let band = smoothstep(CAVE_DEPTH.0, CAVE_DEPTH.0 + 5.0, depth)
                * smoothstep(CAVE_DEPTH.1, CAVE_DEPTH.1 - 8.0, depth)
                * smoothstep(CAVE_FLOOR, CAVE_FLOOR + 6.0, y);
            let radius = shape.cave * band;
            // Cheap reject: the tunnel needs both noises near zero.
            let reject = radius + margin / CAVE_DISTANCE;
            if !proof.cave.above(y, reject, PERLIN3_SLOPE * 1.6 / CAVE_SCALE) {
                let q = p.as_vec3() / CAVE_SCALE;
                let a = perlin3(q.x, q.y * 1.6, q.z, s + 73).abs();
                proof.cave = Last::at(p.as_vec3(), a);
                if a < reject {
                    let b = perlin3(q.x + 31.7, q.y * 1.6, q.z - 11.3, s + 79).abs();
                    distance = distance.min((a.max(b) - radius) * CAVE_DISTANCE);
                }
            }
        }
        if shape.deep > 0.0 && distance > -margin {
            distance = self.carve_deep(column, p, step, depth, distance, margin, proof);
        }
        distance
    }

    /// Caverns carved into `distance` at `v`, `depth` under the surface,
    /// where deep caves are `allow`ed: squashed blobs, more of them deeper,
    /// with pillars standing in them.
    /// `last`: the cavern noise's [`Last`] up this column.
    fn cavern(&self, v: Vec3, depth: f32, allow: f32, margin: f32, mut distance: f32, last: &mut Last) -> f32 {
        let s = self.seed;
        let fade = allow * smoothstep(CAVERN_COVER, CAVERN_COVER + 18.0, depth);
        let threshold = 0.6 - 0.1 * smoothstep(30.0, 140.0, depth) + (1.0 - fade) * 0.8;
        // The second octave adds at most about 0.3.
        let reject = threshold - margin / CAVERN_DISTANCE;
        if last.below(v.y, reject - 0.3, PERLIN3_SLOPE / CAVERN_SCALE.1) {
            return distance;
        }
        let q = v / Vec3::new(CAVERN_SCALE.0, CAVERN_SCALE.1, CAVERN_SCALE.0);
        let c = perlin3(q.x, q.y, q.z, s + 101);
        *last = Last::at(v, c);
        if c + 0.3 > reject {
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
    /// differs from the full carve (tunnels) one is at worst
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
        let column = Column::new(&shape, 1.0, Material::Stone);
        let top = (shape.height - CAVERN_COVER).floor() as i32;
        let mut out = Vec::new();
        let mut run: Option<i32> = None;
        let mut last = Last::NONE;
        for y in DEEP_FLOOR.ceil() as i32..=top + 1 {
            let open = y <= top && {
                let allow = Self::deep_allowed(&column, y as f32);
                allow > 0.0 && self.cavern(Vec3::new(centre.x, y as f32, centre.y), shape.height - y as f32, allow, 0.0, f32::INFINITY, &mut last) < -0.5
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
        if step > DEEP_MAX_STEP || column.deep <= 0.0 {
            return std::sync::Arc::new([]);
        }
        self.formations((xz.as_vec2() / FORM_CELL).floor().as_ivec2())
    }

    /// The material of a solid sample below the surface layers: deep stone
    /// low down; on a cave's floor (open `above`) gravel, or moss where it
    /// grows, on its walls too but not its ceilings (open `below`).
    /// `base`: the distance before caves; `distance`: after.
    #[allow(clippy::too_many_arguments)]
    fn underground(&self, p: IVec3, step: i32, depth: f32, base: f32, distance: f32, material: Material, above: impl FnOnce() -> f32, below: impl FnOnce() -> f32, moss: &mut Last) -> Material {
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
        // Proved either way from the column's last cave wall, if near.
        let slope = PERLIN3_SLOPE * 1.5 / MOSS_SCALE;
        let mossy = if moss.above(y, MOSS + f32::EPSILON, slope) {
            true
        } else if moss.below(y, MOSS, slope) {
            false
        } else {
            let q = p.as_vec3() / MOSS_SCALE;
            let n = perlin3(q.x, q.y * 1.5, q.z, self.seed + 141);
            *moss = Last::at(p.as_vec3(), n);
            n > MOSS
        };
        if above() <= 0.0 {
            return if mossy { Material::Moss } else { Material::Gravel };
        }
        if mossy && below() > 0.0 {
            return Material::Moss;
        }
        material
    }

    /// How much deep caves and ravines may carve at height `y` of a column,
    /// 0 to 1 (`docs/caves-and-mountains.md`).
    fn deep_allowed(column: &Column, y: f32) -> f32 {
        column.deep * smoothstep(DEEP_FLOOR, DEEP_FLOOR + 10.0, y)
    }

    /// Carves the deep caves and ravines into `distance` at `p` (`depth`
    /// below the column's surface).
    #[allow(clippy::too_many_arguments)]
    fn carve_deep(&self, column: &Column, p: IVec3, step: i32, depth: f32, mut distance: f32, margin: f32, proof: &mut Proof) -> f32 {
        let s = self.seed;
        let shape = column;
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
            distance = self.cavern(v, depth, allow, margin, distance, &mut proof.cavern);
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
        for ((scale, (narrow, widen), seeds), last) in [(TUNNEL_SCALE, (0.05, 0.07), (109, 113)), (CRAWL_SCALE, (0.08, 0.04), (127, 131))].into_iter().zip(&mut proof.tunnels) {
            let units = scale / 1.6;
            // `wide` is "about" 0..1: the bound leaves it room.
            let reject = (narrow + 1.5 * widen) * open + margin / units;
            if last.above(y, reject, PERLIN3_SLOPE * 1.4 / scale) {
                continue;
            }
            let q = v / scale;
            let a = perlin3(q.x, q.y * 1.4, q.z, s + seeds.0).abs();
            *last = Last::at(v, a);
            if a >= reject {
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
        self.fill_proving(columns, y0, ny, true)
    }

    /// [`Self::fill`], with the caves' cheap rejects proved up each column
    /// ([`Last`]) or, without `prove`, every sample worked out alone: the
    /// same samples (`proofs_change_no_sample`).
    fn fill_proving(&self, columns: &Columns, y0: i32, ny: usize, prove: bool) -> Vec<Sample> {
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
                let mut proof = Proof::default();
                distances.extend((0..ny as i32).map(|j| {
                    if !prove {
                        proof = Proof::default();
                    }
                    self.distance_at(column, at(j), step, &forms, &mut proof)
                }));
                let mut moss = Last::NONE;
                for j in 0..ny {
                    if !prove {
                        moss = Last::NONE;
                    }
                    // Past the block's ends, the neighbour is worked out
                    // alone: the same value a block holding it gets.
                    let alone = |j: i32| self.distance_at(column, at(j), step, &forms, &mut Proof::default()).0;
                    let above = || distances.get(j + 1).map_or_else(|| alone(j as i32 + 1), |d| d.0);
                    let below = || if j > 0 { distances[j - 1].0 } else { alone(-1) };
                    out[i + nx * (j + ny * k)] = self.sample(column, at(j as i32), step, distances[j], above, below, &mut moss);
                }
            }
        }
        out
    }

    /// Fills the dense window `terrain` with the world, at step 1 from its
    /// origin, on every core.
    pub fn generate(&self, terrain: &mut Terrain) {
        self.generate_on(terrain, std::thread::available_parallelism().map_or(4, |n| n.get()).min(16));
    }

    /// [`generate`](Self::generate) on `threads` threads of its own. While
    /// playing, a window move uses a few: on every core it crowded out the
    /// frame's threads, a frame over 16 ms at every move
    /// (`docs/frame-pacing.md`).
    pub fn generate_on(&self, terrain: &mut Terrain, threads: usize) {
        let [nx, ny, nz] = terrain.dims();
        let o = terrain.origin();
        // Slabs along z, one per thread: columns are a pure function of
        // position, so the slabs needn't know about each other.
        let threads = threads.max(1);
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
    fn the_window_is_inland() {
        let gen = WorldGen::default();
        let w = gen.window;
        // The border is dry land.
        for t in 0..100 {
            let f = t as f32 / 100.0;
            for p in [Vec2::new(f * w.x, 0.0), Vec2::new(f * w.x, w.y), Vec2::new(0.0, f * w.y), Vec2::new(w.x, f * w.y)] {
                let h = gen.shape(p.x, p.y).height;
                assert!(h > BASE_LEVEL + 2.0, "border at {p} is {h}");
            }
        }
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
                s.deep == 1.0 && s.height > BASE_LEVEL + 30.0 && s.height < 200.0 && s.ravine.y == 0.0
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
                        if y > c.height - 15.0 {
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

}

#[cfg(test)]
mod material_tests {
    use super::*;

    /// `docs/cave-lod.md`: a block [`Bounds::buried`] says lies under the
    /// surface is rock before caves at every sample (its rock noise
    /// included), so only a cave or a ravine opens there, and the cave walk
    /// can find it. Over hills, a ravine country and mountains.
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
                        let (_, base, _) = gen.distance_at(column, IVec3::new(xz.x, y0 + j, xz.y), 1, &forms, &mut Proof::default());
                        assert!(base > 0.0, "open before caves at {xz} y {} (ground {})", y0 + j, column.height);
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
                meadows += (s.height > MEADOW.0 && s.height < MEADOW.1 + 40.0 && s.rock < 0.5) as u32;
            }
        }
        // The crest near the highest sample, finely.
        for k in -60..=60 {
            for i in -60..=60 {
                top = top.max(gen.shape(highest.x + i as f32 * 4.0, highest.y + k as f32 * 4.0).height);
            }
        }
        eprintln!("top {top} near {highest}, over 450: {over_450}, meadow-high soil {meadows} of {n}");
        assert!(top < WORLD_TOP as f32 - 20.0, "peak at {top}");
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
        assert!(carved > 10_000, "{carved}");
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
