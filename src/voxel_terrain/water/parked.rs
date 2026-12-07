//! Water outside the window, parked per world column.
//!
//! Only the window is simulated. When it moves, the columns it leaves park
//! their rooms' water here, keyed by world column; when it comes back, the
//! columns it enters take theirs back.
//!
//! A column that isn't here holds what flooding it to its water level
//! ([`WaterLevels`]) gives: the sea and the lakes the generator made, or
//! nothing above them. So
//! only columns whose water differs from that are kept (a pond poured on a
//! hill, a drained bay as an empty list), and the store grows with the
//! water the player changed, not with the ground the window covered.
//!
//! Windows move between height bands that never overlap
//! ([`Window::follow`](crate::voxel_terrain::world::lod::Window::follow)), so
//! a column is parked per band: the key is the column and the band's world
//! y, and room floors are relative to the band, as the sim has them.
//!
//! Water that moves outside the window runs on in the coarse far sim
//! ([`FarWater`], in [`ParkedWater::far`]): what the window drains over a
//! side ([`Drained`]), what is poured out there, and parked columns that
//! were still flowing when the window left them ([`ParkedWater::park_moving`]).
//! Water parked at rest stays exact here until the far water reaches it.
//! Through the floor (a window above the lowest band) drained water falls
//! straight down: *loose* water just below the band, which waits for a
//! window. Water the far sim hands to the window, and far water a window
//! comes to cover, is *outflow*: per world column, put onto its top room's
//! floor when a window covers it ([`ParkedWater::release`]).

use bevy::{
    platform::collections::{HashMap, HashSet},
    prelude::*,
    tasks::{ComputeTaskPool, ParallelSlice, TaskPool},
};

use super::{
    far::{self, FarWater, Ground},
    sim::{Drained, WaterSim, FULL, SHEET_MIN},
};
use crate::voxel_terrain::world::{
    edits::EditStore,
    generator::{WaterLevels, WorldGen, DRY_MARGIN, LAKE_RIM, SEA_LEVEL, WINDOW_CHUNKS},
    terrain::STRIDE,
};

/// One room's water: floor, water, outflow per side (as
/// [`WaterSim::water_state`]).
pub type ParkedRoom = (u32, u32, [f32; 4]);

#[derive(Resource, Clone, Debug, Default, PartialEq)]
pub struct ParkedWater {
    /// Keyed by world column x, the band's world y, world column z.
    columns: HashMap<IVec3, Vec<ParkedRoom>>,
    /// Water at rest outside any window, not in a room: units per world
    /// cell (the cell above the ground it ran down to).
    loose: HashMap<IVec3, u64>,
    /// Water for a window to take in, onto the column's top room: units
    /// per world column (y 0).
    outflow: HashMap<IVec3, u64>,
    /// The coarse sim of water moving outside the window.
    pub far: FarWater,
}

/// A parked room moving faster than this (units a tick over a side) is
/// still flowing: [`ParkedWater::park_moving`] hands it to the far sim.
const MOVING: f32 = 2.0;

impl ParkedWater {
    /// Parks every column of `sim`, a window whose cell 0 is world sample
    /// `origin`, whose water isn't what flooding to its world level in
    /// `levels` gives; the others leave the store. A lake's or river's
    /// column counts as flooded within a cell of it: a river flows, and a
    /// lake feeding one sits a little off its level, and storing every
    /// such column would make memory follow travel along rivers.
    pub fn park(&mut self, sim: &WaterSim, origin: IVec3, levels: &WaterLevels) {
        let d = sim.dims();
        // A walk over every column (a window move waits on it): by rows
        // over the compute threads, collecting the columns that differ.
        let rows: Vec<u32> = (0..d.z).collect();
        let pool = ComputeTaskPool::get_or_init(TaskPool::default);
        let differ = rows.par_chunk_map(pool, 16, |_, rows| {
            let mut out = Vec::new();
            for &z in rows {
                for x in 0..d.x {
                    let (c, i) = (key(origin, x, z), sim.column_index(x, z));
                    let flood = sim.flood_room(i, level(levels, origin, x, z));
                    // Most columns are as flooding leaves them: no allocation.
                    if sim.column_water_is(i, flood.as_slice()) {
                        continue;
                    }
                    let rooms = sim.column_water(i);
                    let near = |a: &[ParkedRoom], b: &[ParkedRoom]| {
                        a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a.0 == b.0 && a.1.abs_diff(b.1) <= FULL)
                    };
                    if !(levels.flowing(c.xz()) && near(&rooms, flood.as_slice())) {
                        out.push((c, rooms));
                    }
                }
            }
            out
        });
        self.columns.retain(|&k, _| !in_window(k, origin, d));
        self.columns.extend(differ.into_iter().flatten());
    }

    /// Fills `sim` (fresh, dry, cell 0 at world sample `origin`) from the
    /// store: parked columns get their water back and leave the store;
    /// columns never parked are flooded below their level in `levels`.
    /// Returns the water that found no room (the terrain changed under it).
    pub fn unpark(&mut self, sim: &mut WaterSim, origin: IVec3, levels: &WaterLevels) -> u64 {
        let d = sim.dims();
        let mut state = Vec::new();
        for z in 0..d.z {
            for x in 0..d.x {
                match self.columns.remove(&key(origin, x, z)) {
                    Some(rooms) => {
                        let i = sim.column_index(x, z) as u32;
                        state.extend(rooms.into_iter().map(|(lo, w, f)| (i, lo, w, f)));
                    }
                    // Not stored: what flooding gives.
                    None => sim.flood_below(level(levels, origin, x, z), UVec3::new(x, 0, z), UVec3::new(x, 0, z)),
                }
            }
        }
        sim.restore_water(&state)
    }

    /// A copy of the columns in the `size` columns from world column
    /// `origin`: what a window there needs, for building it elsewhere.
    pub fn extract(&self, origin: IVec3, size: UVec2) -> ParkedWater {
        let mut out = ParkedWater::default();
        for z in 0..size.y {
            for x in 0..size.x {
                let c = key(origin, x, z);
                if let Some(rooms) = self.columns.get(&c) {
                    out.columns.insert(c, rooms.clone());
                }
            }
        }
        out
    }

    /// Brings `sim`, a window built from an earlier copy of the store
    /// ([`extract`](Self::extract), then [`unpark`](Self::unpark)), up to
    /// the store as it is now: takes the window's columns out, and where
    /// their water differs from the sim's, the sim takes the store's (a
    /// column not stored: flooded to its level). Returns those columns'
    /// indices.
    pub fn catch_up(&mut self, sim: &mut WaterSim, origin: IVec3, levels: &WaterLevels) -> Vec<u32> {
        let d = sim.dims();
        // Compared by rows over the compute threads (a window move waits
        // on it); the few that differ are set after.
        let rows: Vec<u32> = (0..d.z).collect();
        let pool = ComputeTaskPool::get_or_init(TaskPool::default);
        let (store, view) = (&self.columns, &*sim);
        let differ = rows.par_chunk_map(pool, 16, |_, rows| {
            let mut out = Vec::new();
            for &z in rows {
                for x in 0..d.x {
                    let i = view.column_index(x, z);
                    let stored = if store.is_empty() { None } else { store.get(&key(origin, x, z)) };
                    let flood;
                    let rooms = match stored {
                        Some(rooms) => rooms.as_slice(),
                        None => {
                            flood = view.flood_room(i, level(levels, origin, x, z));
                            flood.as_slice()
                        }
                    };
                    if !view.column_water_is(i, rooms) {
                        out.push((i, rooms.to_vec()));
                    }
                }
            }
            out
        });
        self.columns.retain(|&k, _| !in_window(k, origin, d));
        let mut changed = Vec::new();
        for (i, rooms) in differ.into_iter().flatten() {
            sim.set_column_water(i, &rooms);
            changed.push(i as u32);
        }
        changed
    }

    /// The water parked, in units: in columns, loose, and waiting to enter
    /// a window (the far sim's is [`FarWater::excess`]).
    pub fn total(&self) -> u64 {
        self.columns.values().flatten().map(|r| r.1 as u64).sum::<u64>() + self.loose.values().sum::<u64>() + self.outflow.values().sum::<u64>()
    }

    /// Takes what `sim` (cell 0 at world sample `origin`) drained: over a
    /// side, into the far sim at the column just outside; through the
    /// floor, loose water in the cell below.
    pub fn drain(&mut self, drained: &[Drained], sim: &WaterSim, origin: IVec3, ground: &impl Fn(IVec2) -> Ground) {
        let d = sim.dims();
        for w in drained {
            let c = sim.column_xz(w.column as usize).as_ivec2();
            if w.floor {
                // Open air down to the surface: it falls there and runs on
                // in the far sim. Into a cave below, it waits as loose
                // water for a window over that band.
                let below = origin + IVec3::new(c.x, -1, c.y);
                let k = far::coarse(below.xz());
                let surface = match ground(k) {
                    Ground::Open { floor, .. } => floor,
                    Ground::Sink { level } => level,
                };
                if surface < below.y as f32 {
                    self.far.add(k, w.units, ground);
                } else {
                    *self.loose.entry(below).or_default() += w.units;
                }
                continue;
            }
            // Out over the nearest side, into a coarse column that isn't
            // the window's.
            let side = if c.x == 0 {
                IVec2::NEG_X
            } else if c.x + 1 == d.x as i32 {
                IVec2::X
            } else if c.y == 0 {
                IVec2::NEG_Y
            } else {
                IVec2::Y
            };
            let size = IVec2::new(d.x as i32, d.z as i32);
            let k = far::outside(origin.xz() + c + side, side, origin.xz(), origin.xz() + size);
            self.far.add(k, w.units, ground);
        }
    }

    /// Hands the far sim the columns of `sim` (cell 0 at world `origin`)
    /// that were parked still flowing: what they hold over their flood
    /// goes on in the far sim, and they go back to the flood rule. Columns
    /// at rest stay exact. Columns the next window (at `next`, same size)
    /// covers stay parked: it catches them up exactly, rooms and flux, so
    /// a stream across the overlap isn't flattened to its flood and a
    /// puddle on every move.
    pub fn park_moving(&mut self, sim: &WaterSim, origin: IVec3, next: Option<IVec3>, levels: &WaterLevels, ground: &impl Fn(IVec2) -> Ground) {
        let d = sim.dims();
        // The stored columns, not every column: few are. In the order a
        // walk over the window would meet them, so the far sim's adds
        // don't depend on the map's.
        let mut moving: Vec<IVec3> = self
            .columns
            .iter()
            .filter(|&(&c, rooms)| in_window(c, origin, d) && !next.is_some_and(|n| in_window(c, n, d)) && rooms.iter().any(|(_, _, f)| f.iter().any(|f| *f > MOVING)))
            .map(|(&c, _)| c)
            .collect();
        moving.sort_unstable_by_key(|c| (c.z, c.x));
        for c in moving {
            let (x, z) = ((c.x - origin.x) as u32, (c.z - origin.z) as u32);
            let flood: u64 = sim.flood_state(sim.column_index(x, z), level(levels, origin, x, z)).iter().map(|r| r.1 as u64).sum();
            let water: u64 = self.columns.remove(&c).unwrap().iter().map(|r| r.1 as u64).sum();
            let k = far::coarse(c.xz());
            if water >= flood {
                self.far.add(k, water - flood, ground);
            } else {
                self.far.absorbed -= (flood - water) as i64;
                self.far.wake(k);
            }
        }
    }

    /// Takes the far water a window (`dims` cells from world sample
    /// `origin`) now covers into outflow, spread over each coarse column's
    /// world columns, for [`release`](Self::release).
    pub fn take_far(&mut self, origin: IVec3, dims: UVec3, ground: &impl Fn(IVec2) -> Ground) {
        let covers = window_covers(origin, dims, ground);
        let size = IVec2::new(dims.x as i32, dims.z as i32);
        for (k, units) in self.far.take(&covers) {
            self.give(k, units, origin.xz(), size);
        }
    }

    /// Spreads `units` over coarse column `k`'s world columns, as outflow
    /// for the window of `size` columns from world column `origin`. A coarse
    /// column counts as the window's when its centre is, so one can reach
    /// past the window's last column (its width isn't a multiple of
    /// [`far::STEP`]): that share goes to the last column inside.
    pub fn give(&mut self, k: IVec2, units: u64, origin: IVec2, size: IVec2) {
        let n = (far::STEP * far::STEP) as u64;
        let mut i = 0;
        for z in 0..far::STEP {
            for x in 0..far::STEP {
                let share = units / n + u64::from(i < units % n);
                i += 1;
                if share > 0 {
                    let c = (k * far::STEP + IVec2::new(x, z)).clamp(origin, origin + size - 1);
                    *self.outflow.entry(IVec3::new(c.x, 0, c.y)).or_default() += share;
                }
            }
        }
    }

    /// The outflow still to enter a window: world columns (y 0) and units.
    pub fn outflow(&self) -> Vec<(IVec3, u64)> {
        let mut out: Vec<_> = self.outflow.iter().map(|(k, v)| (*k, *v)).collect();
        out.sort_unstable_by_key(|(k, _)| k.to_array());
        out
    }

    /// Loose water, by world cell.
    pub fn loose(&self) -> impl Iterator<Item = (IVec3, u64)> + '_ {
        self.loose.iter().map(|(k, v)| (*k, *v))
    }

    /// Puts back loose water or outflow read from a save.
    pub fn insert_loose(&mut self, cell: IVec3, units: u64) {
        *self.loose.entry(cell).or_default() += units;
    }

    pub fn insert_outflow(&mut self, column: IVec3, units: u64) {
        *self.outflow.entry(column).or_default() += units;
    }

    /// Gives `sim` (cell 0 at world sample `origin`) the loose water in its
    /// box and the outflow in its columns: each into the room at or below
    /// its cell (outflow: onto the top room's floor), up to the room's
    /// ceiling; what doesn't fit stays. Returns the columns that changed.
    pub fn release(&mut self, sim: &mut WaterSim, origin: IVec3) -> Vec<u32> {
        let d = sim.dims().as_ivec3();
        let inside = |c: IVec3| (c - origin).cmpge(IVec3::ZERO).all() && (c - origin).cmplt(d).all();
        let mut changed = Vec::new();
        let mut put = |sim: &mut WaterSim, cell: UVec3, units: &mut u64| {
            while *units > 0 {
                let added = sim.add(cell, (*units).min(u32::MAX as u64) as u32);
                if added == 0 {
                    break;
                }
                *units -= added as u64;
            }
            changed.push(sim.column_index(cell.x, cell.z) as u32);
        };
        self.loose.retain(|&c, units| {
            if inside(c) {
                put(sim, (c - origin).as_uvec3(), units);
            }
            *units > 0
        });
        // Onto the top room's floor; a column with no room (solid to the
        // window's top) passes it to the nearest one within a few columns
        // that has one, or it would wait there for ever.
        let top_room = |sim: &WaterSim, l: IVec2| -> Option<UVec3> {
            let inside = l.cmpge(IVec2::ZERO).all() && l.cmplt(d.xz()).all();
            if !inside {
                return None;
            }
            let r = sim.column(l.x as u32, l.y as u32).rooms.last()?;
            // The first cell whose centre is in the room: `add` looks
            // for the room at or below the centre.
            (r.capacity() > r.water).then(|| UVec3::new(l.x as u32, ((r.lo + FULL / 2 - 1) / FULL).min(d.y as u32 - 1), l.y as u32))
        };
        self.outflow.retain(|&c, units| {
            let c = IVec3::new(c.x, origin.y, c.z);
            if inside(c) {
                let l = (c - origin).xz();
                let mut target = None;
                'search: for r in 0..=4i32 {
                    for dz in -r..=r {
                        for dx in -r..=r {
                            if dx.abs().max(dz.abs()) != r {
                                continue;
                            }
                            if let Some(cell) = top_room(sim, l + IVec2::new(dx, dz)) {
                                target = Some(cell);
                                break 'search;
                            }
                        }
                    }
                }
                if let Some(cell) = target {
                    put(sim, cell, units);
                }
            }
            *units > 0
        });
        changed.sort_unstable();
        changed.dedup();
        changed
    }

    /// The water parked, in cells.
    pub fn cells(&self) -> f64 {
        self.total() as f64 / FULL as f64
    }

    pub fn column_count(&self) -> usize {
        self.columns.len()
    }

    /// Every parked column, for a save: its key (world column x, band's
    /// world y, z) and rooms.
    pub fn columns(&self) -> impl Iterator<Item = (IVec3, &[ParkedRoom])> {
        self.columns.iter().map(|(c, r)| (*c, r.as_slice()))
    }

    /// The surfaces of the parked water, to draw it while no window
    /// simulates it: per room with visible water, its world column and
    /// world surface height (rooms at least [`SHEET_MIN`] deep). Sorted, so a
    /// mesh of them is deterministic.
    pub fn surfaces(&self) -> Vec<(IVec2, f32)> {
        let mut out: Vec<(IVec2, f32)> = self
            .columns
            .iter()
            .flat_map(|(c, rooms)| {
                rooms
                    .iter()
                    .filter(|(_, w, _)| *w >= SHEET_MIN)
                    .map(move |(lo, w, _)| (c.xz(), c.y as f32 + (lo + w) as f32 / FULL as f32))
            })
            .collect();
        out.sort_unstable_by(|a, b| (a.0.y, a.0.x).cmp(&(b.0.y, b.0.x)).then(a.1.total_cmp(&b.1)));
        out
    }

    /// Parked lake columns whose water is below their lake's level (a rim
    /// dug through while the window was there), as coarse columns: the
    /// lake's sheet leaves them out, and their own water is drawn as
    /// parked. A column counts in the band holding its lake's level, by its
    /// room with the highest floor under that level.
    pub fn drained_lakes(&self, gen: &WorldGen) -> HashSet<IVec2> {
        let band = (WINDOW_CHUNKS.y as usize * STRIDE) as i32;
        let mut out = HashSet::new();
        for (c, rooms) in &self.columns {
            let Some((lake, d)) = gen.lake_near(c.xz().as_vec2() + 0.5) else { continue };
            let level = lake.level.floor() as i32;
            if d >= LAKE_RIM || level < c.y || level >= c.y + band {
                continue;
            }
            let at = |units: u32| c.y as f32 + units as f32 / FULL as f32;
            let surface = rooms
                .iter()
                .filter(|(lo, _, _)| at(*lo) < lake.level)
                .max_by_key(|(lo, _, _)| *lo)
                .map_or(f32::MIN, |(lo, w, _)| at(lo + w));
            if surface < lake.level - far::DRAWN_DOWN as f32 / far::CELL as f32 {
                out.insert(far::coarse(c.xz()));
            }
        }
        out
    }

    /// Puts back a column read from a save.
    pub fn insert(&mut self, column: IVec3, rooms: Vec<ParkedRoom>) {
        self.columns.insert(column, rooms);
    }
}

/// The far sim's ground at coarse column `k`: the generator's surface at
/// its middle with the edits over it (the top solid sample within 24 of
/// the generator's height), and its water there: the sea and rivers are
/// sinks, held at their level; a lake floods to its level; elsewhere it is
/// Whether coarse column `k` is a window's (`dims` cells from world sample
/// `origin`) to the far sim: its centre is inside the window's columns and
/// its surface (ground, or a sink's level) inside its height. A far column
/// under a high window, or over a deep one, stays the far sim's: handed
/// to the window, its water would drain back out through the floor.
pub fn window_covers<'a>(origin: IVec3, dims: UVec3, ground: &'a impl Fn(IVec2) -> Ground) -> impl Fn(IVec2) -> bool + 'a {
    let (lo, hi) = (origin, origin + dims.as_ivec3());
    move |k: IVec2| {
        let c = far::centre(k);
        if c.cmplt(lo.xz()).any() || c.cmpge(hi.xz()).any() {
            return false;
        }
        let surface = match ground(k) {
            Ground::Open { floor, .. } => floor,
            Ground::Sink { level } => level,
        };
        surface >= lo.y as f32 && surface < hi.y as f32
    }
}

/// dry.
pub fn world_ground(gen: &WorldGen, edits: &EditStore, k: IVec2) -> Ground {
    let c = far::centre(k);
    let (x, z) = (c.x as f32, c.y as f32);
    let h = gen.shape(x, z).height;
    let top = h.ceil() as i32 + 24;
    let mut floor = h;
    for y in (h.floor() as i32 - 24..=top).rev() {
        let solid = match edits.get(IVec3::new(c.x, y, c.y)) {
            Some(s) => s.is_solid(),
            None => y as f32 <= h,
        };
        if solid {
            floor = if y as f32 <= h && edits.get(IVec3::new(c.x, y + 1, c.y)).is_none() { h } else { y as f32 + 0.5 };
            break;
        }
    }
    let level = gen.water_level(x, z);
    if floor >= level {
        // A river through the column's quarters, if not its middle: water
        // reaching it joins the river. Judged by the middle alone, a channel
        // narrower than the column often missed it, and water parked off a
        // river lay on its banks as flat blocks the ground showed through.
        if let Some(river) = river_through(gen, k, edits) {
            return Ground::Sink { level: river };
        }
        return Ground::Open { floor, level };
    }
    // Dug below the water on ground the generator left dry: a dry hole,
    // not the sea or a lake.
    if h >= level + DRY_MARGIN {
        return Ground::Open { floor, level: floor };
    }
    let lake = gen.lake_near(Vec2::new(x, z)).is_some_and(|(_, d)| d < LAKE_RIM);
    if level != SEA_LEVEL && lake {
        Ground::Open { floor, level }
    } else {
        Ground::Sink { level }
    }
}

/// The lowest river level over the quarters of coarse column `k` where the
/// channel holds water (its generated ground under the level, not built
/// over), if any.
fn river_through(gen: &WorldGen, k: IVec2, edits: &EditStore) -> Option<f32> {
    let base = (k * far::STEP).as_vec2();
    let q = far::STEP as f32 / 4.0;
    let mut out: Option<f32> = None;
    for o in [Vec2::new(q, q), Vec2::new(3.0 * q, q), Vec2::new(q, 3.0 * q), Vec2::new(3.0 * q, 3.0 * q)] {
        let p = base + o;
        let Some((_, level)) = gen.river_carve(p, None).and_then(|c| c.water) else { continue };
        let h = gen.shape(p.x, p.y).height;
        let cell = p.floor().as_ivec2();
        let built = edits.get(IVec3::new(cell.x, level.floor() as i32, cell.y)).is_some_and(|s| s.is_solid());
        if h < level && !built {
            out = Some(out.map_or(level, |l: f32| l.min(level)));
        }
    }
    out
}

/// The water levels over `sim`, a window whose cell 0 is world `origin`.
pub fn window_levels(gen: &WorldGen, sim: &WaterSim, origin: IVec3) -> WaterLevels {
    let d = sim.dims().as_ivec3();
    gen.water_levels(origin.xz(), origin.xz() + IVec2::new(d.x, d.z))
}

/// The rivers' channels in `sim`, a window whose cell 0 is world `origin`,
/// for [`WaterSim::rivers`]: columns whose level is a river's (not a
/// lake's: dug open, a lake drains) within the window's height, sorted.
pub fn river_columns(gen: &WorldGen, sim: &WaterSim, origin: IVec3, levels: &WaterLevels) -> Vec<(u32, u32)> {
    let d = sim.dims();
    let mut out = Vec::new();
    for z in 0..d.z {
        for x in 0..d.x {
            let c = origin.xz() + IVec2::new(x as i32, z as i32);
            if !levels.flowing(c) {
                continue;
            }
            let at = levels.at(c);
            let in_lake = gen.lake_near(c.as_vec2() + 0.5).is_some_and(|(lake, d)| d < LAKE_RIM && (at - lake.level).abs() < 0.01);
            let h = at - origin.y as f32;
            if !in_lake && h > 0.0 && h < d.y as f32 {
                out.push((sim.column_index(x, z) as u32, (h * FULL as f32) as u32));
            }
        }
    }
    out.sort_unstable_by_key(|r| r.0);
    out
}

/// Column `(x, z)`'s water level, in the window's own heights.
fn level(levels: &WaterLevels, origin: IVec3, x: u32, z: u32) -> f32 {
    levels.at(origin.xz() + IVec2::new(x as i32, z as i32)) - origin.y as f32
}

/// Whether stored column `k` is one of the window's (cell 0 at world
/// `origin`, `d` cells).
fn in_window(k: IVec3, origin: IVec3, d: UVec3) -> bool {
    let l = k - origin;
    l.y == 0 && l.x >= 0 && l.z >= 0 && l.x < d.x as i32 && l.z < d.z as i32
}

/// The key of a window's column `(x, z)`: window cell 0 at world `origin`.
fn key(origin: IVec3, x: u32, z: u32) -> IVec3 {
    origin + IVec3::new(x as i32, 0, z as i32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::voxel_terrain::{
        isosurface::Sample,
        water::sim::WaterParams,
        world::{
            edits::EditStore,
            generator::{WorldGen, NO_WATER},
            terrain::{Terrain, STRIDE},
        },
    };

    fn sim_at(gen: &WorldGen, origin_chunk: IVec3) -> (Terrain, WaterSim) {
        let mut t = Terrain::new_at(UVec3::new(1, 1, 1), origin_chunk);
        gen.generate(&mut t);
        let mut sim = WaterSim::for_terrain(&t);
        sim.params = WaterParams { drain_edges: false, edge_level: 0, drain_floor: false, evaporate_at: 0, source_water: false };
        (t, sim)
    }

    /// Water falling through a high window's floor over open ground goes on
    /// in the far sim; under a window in a cave band, below the surface, it
    /// waits as loose water. Far water under a high window isn't the
    /// window's: ticked there, none of it is handed in.
    #[test]
    fn water_through_a_floor_falls_to_the_surface_and_stays_outside_a_high_window() {
        let gen = WorldGen::default();
        let edits = EditStore::default();
        let ground = |k: IVec2| world_ground(&gen, &edits, k);
        let (high, sim) = sim_at(&gen, IVec3::new(0, 3, 0));
        let o = high.origin();
        let column = sim.column_index(20, 20) as u32;
        let k = far::coarse(o.xz() + IVec2::new(20, 20));
        let Ground::Open { floor, .. } = ground(k) else { panic!("open ground expected at the start") };
        assert!(floor < o.y as f32, "the window is above the ground");
        let mut parked = ParkedWater::default();
        parked.drain(&[Drained { column, units: 5 * FULL as u64, floor: true }], &sim, o, &ground);
        assert_eq!(parked.loose().count(), 0);
        assert_eq!(parked.far.excess(), 5 * FULL as i64, "into the far sim");
        // Under the window but not its: nothing goes in.
        let covers = window_covers(o, sim.dims(), &ground);
        assert!(!covers(k));
        let border = HashMap::new();
        for _ in 0..200 {
            assert!(parked.far.tick(&ground, &covers, &border).to_window.is_empty());
        }
        assert_eq!(parked.far.excess(), 5 * FULL as i64);
        // A window in a band below the surface keeps it loose.
        let (deep, sim) = sim_at(&gen, IVec3::new(0, -2, 0));
        let mut parked = ParkedWater::default();
        parked.drain(&[Drained { column, units: 5 * FULL as u64, floor: true }], &sim, deep.origin(), &ground);
        assert_eq!(parked.loose().map(|(_, u)| u).sum::<u64>(), 5 * FULL as u64);
        assert_eq!(parked.far.excess(), 0);
        // A window at the ground covers it.
        let (low, sim) = sim_at(&gen, IVec3::new(0, (floor as i32).div_euclid(STRIDE as i32), 0));
        assert!(window_covers(low.origin(), sim.dims(), &ground)(k));
    }

    /// Outflow handed to any column of a dry window enters it, whatever
    /// height its floor has within a cell (a floor above its cell's centre
    /// once kept it out for ever).
    #[test]
    fn outflow_enters_every_column_of_a_window() {
        let gen = WorldGen::default();
        let (t, mut a) = sim_at(&gen, IVec3::ZERO);
        let o = t.origin();
        let d = a.dims();
        let size = IVec2::new(d.x as i32, d.z as i32);
        let mut parked = ParkedWater::default();
        for kz in 0..(d.z as i32 + far::STEP - 1) / far::STEP {
            for kx in 0..(d.x as i32 + far::STEP - 1) / far::STEP {
                parked.give(far::coarse(o.xz()) + IVec2::new(kx, kz), 16 * FULL as u64, o.xz(), size);
            }
        }
        let given = parked.total();
        let before = a.total();
        parked.release(&mut a, o);
        assert_eq!(parked.total(), 0, "outflow left waiting: {:?}", &parked.outflow()[..parked.outflow().len().min(4)]);
        assert_eq!(a.total() - before, given);
    }

    /// Water parked by one window comes back in an overlapping one, in the
    /// same world columns, and none is made or lost on the way.
    #[test]
    fn parked_water_comes_back_where_it_was() {
        let gen = WorldGen::default();
        let (t, mut a) = sim_at(&gen, IVec3::ZERO);
        let o = t.origin();
        // Some water on the ground, and none flooded (sea far below).
        a.add(UVec3::new(40, 60, 30), 50 * FULL);
        a.add(UVec3::new(10, 60, 50), 7 * FULL);
        a.settle(2000);
        let total = a.total();
        assert!(total > 0);
        let mut parked = ParkedWater::default();
        parked.park(&a, o, &WaterLevels::flat(-1.0));
        // Drawn where it rests: every visible room, at its surface.
        let surfaces = parked.surfaces();
        assert!(!surfaces.is_empty());
        for (c, top) in &surfaces {
            let rooms = a.column_water(a.column_index((c.x - o.x) as u32, (c.y - o.z) as u32));
            assert!(rooms.iter().any(|(lo, w, _)| (o.y as f32 + (lo + w) as f32 / FULL as f32 - top).abs() < 1e-4));
        }
        assert_eq!(parked.total(), total);

        // A window one chunk over, then back.
        let (t2, mut b) = sim_at(&gen, IVec3::new(1, 0, 0));
        assert_eq!(parked.unpark(&mut b, t2.origin(), &WaterLevels::flat(-1.0)), 0);
        parked.park(&b, t2.origin(), &WaterLevels::flat(-1.0));
        let (t3, mut c) = sim_at(&gen, IVec3::ZERO);
        assert_eq!(parked.unpark(&mut c, t3.origin(), &WaterLevels::flat(-1.0)), 0);
        assert_eq!(c.total() + parked.total(), total);
        assert_eq!(c.water_state(), a.water_state());
    }

    /// Columns never visited are flooded to the level; visited dry ones
    /// stay dry.
    #[test]
    fn only_new_columns_flood() {
        let gen = WorldGen::default();
        let (t, mut a) = sim_at(&gen, IVec3::ZERO);
        let mut parked = ParkedWater::default();
        parked.unpark(&mut a, t.origin(), &WaterLevels::flat(300.0));
        let full = a.total();
        assert!(full > 0);
        let fresh = WaterSim::for_terrain(&t);
        parked.park(&fresh, t.origin(), &WaterLevels::flat(300.0));
        let (t2, mut b) = sim_at(&gen, IVec3::ZERO);
        parked.unpark(&mut b, t2.origin(), &WaterLevels::flat(300.0));
        assert_eq!(b.total(), 0);
    }

    /// A hole dug below the sea on dry land stays dry when a window is
    /// built over it, in the window and in the far sim: only water the
    /// generator put there floods.
    #[test]
    fn a_hole_dug_below_the_sea_on_dry_land_stays_dry() {
        let gen = WorldGen::default();
        let (mut t, _) = sim_at(&gen, IVec3::ZERO);
        let o = t.origin();
        let [nx, ny, nz] = t.dims();
        // Dry ground a little above the sea at a far column's centre, and
        // the window reaching below it.
        let (x, z) = (4..nx - 4)
            .flat_map(|x| (4..nz - 4).map(move |z| (x, z)))
            .find(|&(x, z)| {
                let w = o.xz() + IVec2::new(x as i32, z as i32);
                let h = gen.shape(w.x as f32 + 0.5, w.y as f32 + 0.5).height.min(gen.shape(w.x as f32, w.y as f32).height);
                far::centre(far::coarse(w)) == w && (SEA_LEVEL + 2.0..o.y as f32 + ny as f32 - 4.0).contains(&h)
            })
            .expect("dry ground just above the sea in the start window");
        let bottom = (SEA_LEVEL - 6.0 - o.y as f32) as usize;
        assert!(bottom > 1 && bottom < ny);
        let mut edits = EditStore::default();
        for y in bottom..ny {
            for dz in 0..3 {
                for dx in 0..3 {
                    t.set(x + dx - 1, y, z + dz - 1, Sample::AIR);
                }
            }
        }
        edits.record(&t, IVec3::new(x as i32 - 1, bottom as i32, z as i32 - 1), IVec3::new(x as i32 + 1, ny as i32 - 1, z as i32 + 1));
        let mut sim = WaterSim::for_terrain(&t);
        let levels = window_levels(&gen, &sim, o);
        assert_eq!(levels.at(o.xz() + IVec2::new(x as i32, z as i32)), NO_WATER);
        ParkedWater::default().unpark(&mut sim, o, &levels);
        let i = sim.column_index(x as u32, z as u32);
        assert!(sim.column_water(i).is_empty(), "the dug hole flooded: {:?}", sim.column_water(i));
        // The far sim's ground there is a dry hole, not a sink.
        let k = far::coarse(o.xz() + IVec2::new(x as i32, z as i32));
        let g = world_ground(&gen, &edits, k);
        assert!(matches!(g, Ground::Open { .. }) && g.flood() == 0, "far ground {g:?}");
    }

    /// A coarse column a river crosses off its middle is the river's: far
    /// water reaching it joins the river (counted), never lies on the bank.
    #[test]
    fn far_water_by_a_river_joins_it() {
        let gen = WorldGen::default();
        let edits = EditStore::default();
        let ground = |k: IVec2| world_ground(&gen, &edits, k);
        // Points across rivers' channels, any whose coarse middle is dry.
        let mut found = None;
        'scan: for river in gen.rivers_over(Vec2::splat(-1500.0), Vec2::splat(1700.0), 0.0) {
            let pts = &river.points;
            for i in 1..pts.len().saturating_sub(1) {
                let side = (pts[i + 1].p - pts[i - 1].p).normalize_or_zero().perp();
                for f in [-0.7, -0.35, 0.0, 0.35, 0.7] {
                    let p = pts[i].p + side * pts[i].width * f;
                    let Some((_, level)) = gen.river_carve(p, None).and_then(|c| c.water) else { continue };
                    if gen.shape(p.x, p.y).height >= level || level <= SEA_LEVEL + 1.0 {
                        continue;
                    }
                    let k = far::coarse(p.floor().as_ivec2());
                    let c = far::centre(k);
                    if gen.water_level(c.x as f32, c.y as f32) <= gen.shape(c.x as f32, c.y as f32).height {
                        found = Some(k);
                        break 'scan;
                    }
                }
            }
        }
        let k = found.expect("no river beside a coarse middle near the start");
        assert!(matches!(ground(k), Ground::Sink { .. }), "{k}: {:?}", ground(k));
        let mut far = FarWater::default();
        far.add(k + IVec2::X, 2000, &ground);
        let total = far.excess();
        for _ in 0..300 {
            far.tick(&ground, &|_| false, &HashMap::new());
        }
        assert_eq!(far.excess(), total, "water made or lost");
        assert!(far.columns().all(|(c, _)| c != k), "water stored on the river's column");
    }

    /// Water drained over a window's side goes on in the far sim, which
    /// runs it downhill; whatever it doesn't hand back to the window or let
    /// the sea take is still there: none is made or lost.
    #[test]
    fn drained_water_runs_on_outside_and_comes_back() {
        let gen = WorldGen::default();
        let edits = EditStore::default();
        let ground = |k: IVec2| world_ground(&gen, &edits, k);
        let (t, mut a) = sim_at(&gen, IVec3::ZERO);
        let o = t.origin();
        a.params = WaterParams { drain_edges: true, edge_level: 0, drain_floor: false, evaporate_at: 0, source_water: false };
        // A pond poured by the window's -x side.
        a.add(UVec3::new(1, 60, 30), 400 * FULL);
        let total = a.total() as i64;
        let mut parked = ParkedWater::default();
        for _ in 0..400 {
            a.step();
            let drained = a.take_drained();
            parked.drain(&drained, &a, o, &ground);
        }
        assert!(parked.far.excess() > 0, "nothing drained");
        assert_eq!(a.total() as i64 + parked.far.excess(), total);
        // All of it left over the -x side.
        assert!(parked.far.columns().all(|(k, _)| k.x * far::STEP < o.x), "into the window");
        // The far sim runs it on; what it hands to the window is outflow.
        let size = IVec2::new(a.dims().x as i32, a.dims().z as i32);
        let window = |k: IVec2| {
            let c = far::centre(k);
            c.cmpge(o.xz()).all() && c.cmplt(o.xz() + size).all()
        };
        let border = HashMap::new();
        for _ in 0..500 {
            for (k, units) in parked.far.tick(&ground, &window, &border).to_window {
                parked.give(k, units, o.xz(), size);
            }
        }
        assert_eq!(a.total() as i64 + parked.far.excess() + parked.total() as i64, total);
        // A window over the far water takes it all back in.
        let held = parked.far.held();
        let first = parked.far.columns().next().map(|(k, _)| k);
        if let Some(k) = first {
            let at = far::centre(k);
            let (t2, mut b) = sim_at(&gen, IVec3::new(at.x, 0, at.y).div_euclid(IVec3::splat(60)));
            let o2 = t2.origin();
            parked.take_far(o2, b.dims(), &ground);
            assert!(parked.far.held() < held, "nothing taken");
            let before = parked.total();
            parked.release(&mut b, o2);
            assert_eq!(b.total(), before - parked.total());
        }
    }

    /// A parked column still flowing goes to the far sim with what it held
    /// over its flood; one at rest stays exact.
    #[test]
    fn moving_water_goes_to_the_far_sim_and_still_water_stays() {
        let gen = WorldGen::default();
        let edits = EditStore::default();
        let ground = |k: IVec2| world_ground(&gen, &edits, k);
        let (t, mut a) = sim_at(&gen, IVec3::ZERO);
        let o = t.origin();
        a.add(UVec3::new(40, 60, 30), 50 * FULL);
        a.settle(2000);
        let still = a.total();
        a.add(UVec3::new(10, 60, 50), 30 * FULL);
        for _ in 0..3 {
            a.step();
        }
        let total = a.total() as i64;
        let levels = WaterLevels::flat(-1.0);
        let mut parked = ParkedWater::default();
        parked.park(&a, o, &levels);
        parked.park_moving(&a, o, None, &levels, &ground);
        assert!(parked.far.excess() > 0, "nothing was moving");
        assert_eq!(parked.total() as i64 + parked.far.excess(), total);
        assert!(parked.total() >= still / 2, "the still pond went too");
    }

    /// A window built in the background from a copy of the store, while
    /// the old window kept flowing, ends up as if built at the swap.
    #[test]
    fn a_window_built_from_a_copy_catches_up() {
        let gen = WorldGen::default();
        let chunks = UVec3::new(2, 1, 1);
        let window = |at: IVec3| {
            let mut t = Terrain::new_at(chunks, at);
            gen.generate(&mut t);
            let mut sim = WaterSim::for_terrain(&t);
            sim.params = WaterParams { drain_edges: false, edge_level: 0, drain_floor: false, evaporate_at: 0, source_water: false };
            (t.origin(), sim)
        };
        let (oa, mut a) = window(IVec3::ZERO);
        a.add(UVec3::new(70, 60, 30), 80 * FULL);
        for _ in 0..30 {
            a.step();
        }
        let mut store = ParkedWater::default();
        // The move starts: a copy for the new window, one chunk over.
        let (ob, mut b) = window(IVec3::new(1, 0, 0));
        let mut part = store.extract(ob, UVec2::new(b.dims().x, b.dims().z));
        part.park(&a, oa, &WaterLevels::flat(-1.0));
        part.unpark(&mut b, ob, &WaterLevels::flat(-1.0));
        // Meanwhile the old window flows on, and gets more water.
        for _ in 0..30 {
            a.step();
        }
        a.add(UVec3::new(90, 60, 20), 9 * FULL);
        a.step();
        // The swap.
        store.park(&a, oa, &WaterLevels::flat(-1.0));
        let mut direct = store.clone();
        let changed = store.catch_up(&mut b, ob, &WaterLevels::flat(-1.0));
        assert!(!changed.is_empty());
        let (_, mut c) = window(IVec3::new(1, 0, 0));
        direct.unpark(&mut c, ob, &WaterLevels::flat(-1.0));
        assert_eq!(b.water_state(), c.water_state());
        assert_eq!(store, direct);
    }

    /// A window across a highland lake's shore: never-parked columns
    /// flood to the lake's level, its edge keeps the lake (only water
    /// above it would leave), so after ticking nothing drains and
    /// parking stores nothing: the lake is what the generator says.
    #[test]
    fn a_window_across_a_lake_keeps_it() {
        let gen = WorldGen::default();
        // The first lake near the start with a window across its shore
        // (reaching 30 past its centre from one side) that holds no river:
        // a river leaving a lake drains downstream, as it should, and is
        // tested on its own.
        let chunk = |v: f32| (v / STRIDE as f32).floor() as i32;
        let (_lake, t, mut sim, levels) = (-6..6)
            .flat_map(|z| (-6..6).map(move |x| IVec2::new(x, z)))
            .filter_map(|c| gen.lake_at(c))
            .flat_map(|lake| {
                // Windows reaching 30 past the centre from each side.
                let c = lake.centre;
                [(c.x - 30.0, c.y - 60.0), (c.x - 210.0, c.y - 60.0), (c.x - 60.0, c.y - 30.0), (c.x - 60.0, c.y - 210.0)].map(move |at| (lake, at))
            })
            .find_map(|(lake, (x, z))| {
                let origin_chunk = IVec3::new(chunk(x), chunk(lake.level - 20.0), chunk(z));
                let mut t = Terrain::new_at(UVec3::new(2, 1, 2), origin_chunk);
                gen.generate(&mut t);
                let o = t.origin();
                let mut sim = WaterSim::for_terrain(&t);
                sim.params = WaterParams { drain_edges: true, edge_level: 0, drain_floor: false, evaporate_at: 2, source_water: false };
                let levels = window_levels(&gen, &sim, o);
                let d = sim.dims();
                let columns = || (0..d.z as i32).flat_map(move |z| (0..d.x as i32).map(move |x| o.xz() + IVec2::new(x, z)));
                let holds = columns().any(|c| levels.at(c) == lake.level);
                // (`flowing` is a lake's water too.)
                let river = columns().any(|c| levels.flowing(c) && levels.at(c) != lake.level);
                (holds && !river).then_some((lake, t, sim, levels))
            })
            .expect("a lake near the start, without a river through its window");
        let o = t.origin();
        sim.set_edge_levels(|x, z| ((levels.at(o.xz() + IVec2::new(x as i32, z as i32)) - o.y as f32).max(0.0) * FULL as f32) as u32);
        let mut parked = ParkedWater::default();
        assert_eq!(parked.unpark(&mut sim, o, &levels), 0);
        let total = sim.total();
        // Wet columns on the edges (the side cutting the lake).
        let dims = sim.dims();
        let edge_wet = (0..dims.z)
            .flat_map(|z| (0..dims.x).map(move |x| (x, z)))
            .filter(|&(x, z)| x == 0 || z == 0 || x + 1 == dims.x || z + 1 == dims.z)
            .filter(|&(x, z)| sim.column_water(sim.column_index(x, z)).iter().any(|r| r.1 > 0))
            .count();
        assert!(total > 1000 * FULL as u64 && edge_wet > 10, "{total} units, {edge_wet} wet edge columns");
        for _ in 0..200 {
            sim.step();
        }
        let drained: u64 = sim.take_drained().iter().map(|d| d.units).sum();
        assert!(drained * 1000 < total, "{drained} of {total} drained");
        parked.park(&sim, o, &levels);
        assert_eq!(parked.column_count(), 0, "the lake moved");
    }

    /// A parked lake column counts as drained when its water is below the
    /// lake's level, in the band holding that level only.
    #[test]
    fn a_parked_lake_column_below_its_level_is_drained() {
        let gen = WorldGen::default();
        let lake = (-6..6).flat_map(|z| (-6..6).map(move |x| IVec2::new(x, z))).find_map(|c| gen.lake_at(c)).unwrap();
        let c = lake.centre.floor().as_ivec2();
        let band_height = (WINDOW_CHUNKS.y as usize * STRIDE) as i32;
        let band = (lake.level.floor() as i32).div_euclid(band_height) * band_height;
        let lo = ((lake.level - 3.0 - band as f32) * FULL as f32) as u32;
        let mut parked = ParkedWater::default();
        parked.insert(IVec3::new(c.x, band, c.y), vec![(lo, 3 * FULL, [0.0; 4])]);
        assert!(parked.drained_lakes(&gen).is_empty(), "full to its level");
        parked.insert(IVec3::new(c.x, band, c.y), vec![(lo, FULL, [0.0; 4])]);
        parked.insert(IVec3::new(c.x, band - band_height, c.y), vec![(0, 0, [0.0; 4])]);
        let drained: Vec<IVec2> = parked.drained_lakes(&gen).into_iter().collect();
        assert_eq!(drained, vec![far::coarse(c)]);
    }

    /// A window on a river: fed where the river enters, it flows through
    /// and out over the downstream side (drained, so run off), keeps water
    /// in its channel, and parking it stores little: a river's columns
    /// count as flooded within a cell.
    #[test]
    fn a_window_on_a_river_keeps_it_flowing() {
        use crate::voxel_terrain::water::sim::Source;
        let gen = WorldGen::default();
        let river = gen.rivers_over(Vec2::splat(-1500.0), Vec2::splat(1700.0), 0.0).into_iter().max_by_key(|r| r.points.len()).unwrap();
        // A stretch well along it (above the sea: a river can run its last
        // stretch at sea level across a plain), a window round it.
        let above: Vec<_> = river.points.iter().filter(|q| q.level > crate::voxel_terrain::world::generator::SEA_LEVEL + 3.0).collect();
        let q = *above[above.len() * 3 / 4];
        let chunk = |v: f32| (v / STRIDE as f32).floor() as i32;
        let origin_chunk = IVec3::new(chunk(q.p.x) - 1, chunk(q.level - 20.0).max(0), chunk(q.p.y) - 1);
        let mut t = Terrain::new_at(UVec3::new(2, 1, 2), origin_chunk);
        gen.generate(&mut t);
        let o = t.origin();
        let mut sim = WaterSim::for_terrain(&t);
        sim.params = WaterParams { drain_edges: true, edge_level: 0, drain_floor: false, evaporate_at: 2, source_water: false };
        let levels = window_levels(&gen, &sim, o);
        sim.set_edge_levels(|x, z| ((levels.at(o.xz() + IVec2::new(x as i32, z as i32)) - o.y as f32).max(0.0) * FULL as f32) as u32);
        let d = sim.dims().as_ivec3();
        sim.inflows = gen.river_inflows(o, o + d).into_iter().map(|c| Source { cell: (c - o).as_uvec3(), rate: FULL }).collect();
        assert!(!sim.inflows.is_empty(), "nothing feeds the river");
        let mut parked = ParkedWater::default();
        parked.unpark(&mut sim, o, &levels);
        let river_columns = (0..d.z).flat_map(|z| (0..d.x).map(move |x| IVec2::new(x, z))).filter(|&c| levels.flowing(o.xz() + c)).count();
        assert!(river_columns > 100);
        let mut drained = 0;
        for _ in 0..400 {
            sim.step();
            drained += sim.take_drained().iter().map(|d| d.units).sum::<u64>();
        }
        assert!(drained > 50 * FULL as u64, "only {drained} units left downstream");
        // Water in the channel where the river is.
        let local = (q.p - o.xz().as_vec2()).as_uvec2();
        let rooms = sim.column_water(sim.column_index(local.x, local.y));
        assert!(rooms.iter().any(|r| r.1 > FULL / 2), "a dry channel at {}: {rooms:?}", q.p);
        parked.park(&sim, o, &levels);
        assert!(parked.column_count() * 5 < river_columns, "{} of {river_columns} river columns parked", parked.column_count());
    }

    /// With source water a river's channel holds its level: fed only where
    /// it enters, the reach drained to a film, which parking then kept (and
    /// drew as patches on a dry bed). Its columns stay full, and none heap
    /// over the level enough to spill.
    #[test]
    fn a_river_holds_its_level_with_source_water() {
        use crate::voxel_terrain::water::sim::{Source, RIVER_TOPUP};
        let gen = WorldGen::default();
        let river = gen.rivers_over(Vec2::splat(-1500.0), Vec2::splat(1700.0), 0.0).into_iter().max_by_key(|r| r.points.len()).unwrap();
        let above: Vec<_> = river.points.iter().filter(|q| q.level > crate::voxel_terrain::world::generator::SEA_LEVEL + 3.0).collect();
        let q = *above[above.len() * 3 / 4];
        let chunk = |v: f32| (v / STRIDE as f32).floor() as i32;
        let origin_chunk = IVec3::new(chunk(q.p.x) - 1, chunk(q.level - 20.0).max(0), chunk(q.p.y) - 1);
        let mut t = Terrain::new_at(UVec3::new(2, 1, 2), origin_chunk);
        gen.generate(&mut t);
        let o = t.origin();
        let mut sim = WaterSim::for_terrain(&t);
        sim.params = WaterParams { drain_edges: true, edge_level: 0, drain_floor: false, evaporate_at: 2, source_water: true };
        let levels = window_levels(&gen, &sim, o);
        sim.set_edge_levels(|x, z| ((levels.at(o.xz() + IVec2::new(x as i32, z as i32)) - o.y as f32).max(0.0) * FULL as f32) as u32);
        let d = sim.dims().as_ivec3();
        sim.inflows = gen.river_inflows(o, o + d).into_iter().map(|c| Source { cell: (c - o).as_uvec3(), rate: FULL }).collect();
        sim.rivers = river_columns(&gen, &sim, o, &levels);
        assert!(sim.rivers.len() > 100, "{} river columns", sim.rivers.len());
        let mut parked = ParkedWater::default();
        parked.unpark(&mut sim, o, &levels);
        for _ in 0..600 {
            sim.step();
            sim.take_drained();
        }
        let (mut low, mut high) = (0, 0);
        for &(i, level) in &sim.rivers {
            let rooms = sim.column_water(i as usize);
            let Some(r) = rooms.iter().find(|r| r.0 < level) else { continue };
            let surface = r.0 + r.1;
            low += usize::from(surface + FULL < level);
            high += usize::from(surface > level + RIVER_TOPUP);
        }
        assert!(low * 20 < sim.rivers.len(), "{low} of {} river columns drained", sim.rivers.len());
        assert_eq!(high, 0, "river columns heaped over their level");
        parked.park(&sim, o, &levels);
        assert!(parked.column_count() * 10 < sim.rivers.len(), "{} of {} river columns parked", parked.column_count(), sim.rivers.len());
    }
}
