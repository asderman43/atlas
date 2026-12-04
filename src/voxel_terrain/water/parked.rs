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
//! Water the window drains ([`Drained`]) isn't lost either. Over a side it
//! is *outflow*, at the column just outside, until [`run_off`] finds where
//! it ends up: downhill over the generator's ground, into the sea or a lake
//! (which take it) or a hollow, where it waits as *loose* water at a world cell.
//! Through the floor (a window above the lowest band) it falls straight
//! down: loose water just below the band. A window that covers loose water
//! or outflow takes it in ([`ParkedWater::release`]).

use bevy::{platform::collections::HashMap, prelude::*};

use super::sim::{Drained, WaterSim, FULL, MIN_VISIBLE};
use crate::voxel_terrain::world::generator::{WaterLevels, WorldGen};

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
    /// Water drained over the window's side, still to run off: units per
    /// world column (y 0) just outside the window where it left.
    outflow: HashMap<IVec3, u64>,
}

impl ParkedWater {
    /// Parks every column of `sim`, a window whose cell 0 is world sample
    /// `origin`, whose water isn't what flooding to its world level in
    /// `levels` gives; the others leave the store. A lake's or river's
    /// column counts as flooded within a cell of it: a river flows, and a
    /// lake feeding one sits a little off its level, and storing every
    /// such column would make memory follow travel along rivers.
    pub fn park(&mut self, sim: &WaterSim, origin: IVec3, levels: &WaterLevels) {
        let d = sim.dims();
        for z in 0..d.z {
            for x in 0..d.x {
                let (c, i) = (key(origin, x, z), sim.column_index(x, z));
                let rooms = sim.column_water(i);
                let flood = sim.flood_state(i, level(levels, origin, x, z));
                let near = |a: &[ParkedRoom], b: &[ParkedRoom]| {
                    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a.0 == b.0 && a.1.abs_diff(b.1) <= FULL)
                };
                if rooms == flood || (levels.flowing(c.xz()) && near(&rooms, &flood)) {
                    self.columns.remove(&c);
                } else {
                    self.columns.insert(c, rooms);
                }
            }
        }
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
        let mut changed = Vec::new();
        for z in 0..d.z {
            for x in 0..d.x {
                let i = sim.column_index(x, z);
                let rooms = match self.columns.remove(&key(origin, x, z)) {
                    Some(rooms) => rooms,
                    None => sim.flood_state(i, level(levels, origin, x, z)),
                };
                if sim.column_water(i) != rooms {
                    sim.set_column_water(i, &rooms);
                    changed.push(i as u32);
                }
            }
        }
        changed
    }

    /// The water parked, in units: in columns, loose, and still running
    /// off.
    pub fn total(&self) -> u64 {
        self.columns.values().flatten().map(|r| r.1 as u64).sum::<u64>() + self.loose.values().sum::<u64>() + self.outflow.values().sum::<u64>()
    }

    /// Takes what `sim` (cell 0 at world sample `origin`) drained: over a
    /// side, outflow at the column just outside; through the floor, loose
    /// water in the cell below.
    pub fn drain(&mut self, drained: &[Drained], sim: &WaterSim, origin: IVec3) {
        let d = sim.dims();
        for w in drained {
            let c = sim.column_xz(w.column as usize).as_ivec2();
            if w.floor {
                *self.loose.entry(origin + IVec3::new(c.x, -1, c.y)).or_default() += w.units;
                continue;
            }
            // Out over the nearest side.
            let out = if c.x == 0 {
                IVec2::new(-1, c.y)
            } else if c.x + 1 == d.x as i32 {
                IVec2::new(c.x + 1, c.y)
            } else if c.y == 0 {
                IVec2::new(c.x, -1)
            } else {
                IVec2::new(c.x, c.y + 1)
            };
            *self.outflow.entry(IVec3::new(origin.x + out.x, 0, origin.z + out.y)).or_default() += w.units;
        }
    }

    /// The outflow still to run off: world columns (y 0) and units.
    pub fn outflow(&self) -> Vec<(IVec3, u64)> {
        let mut out: Vec<_> = self.outflow.iter().map(|(k, v)| (*k, *v)).collect();
        out.sort_unstable_by_key(|(k, _)| k.to_array());
        out
    }

    /// Settles column `start`'s outflow where it ran off to: loose water at
    /// `to`, or into the sea (`None`).
    pub fn settle(&mut self, start: IVec3, to: Option<IVec3>) {
        let Some(units) = self.outflow.remove(&start) else { return };
        if let Some(to) = to {
            *self.loose.entry(to).or_default() += units;
        }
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
        self.outflow.retain(|&c, units| {
            let c = IVec3::new(c.x, origin.y, c.z);
            if inside(c) {
                let l = (c - origin).as_uvec3();
                let floor = sim.column(l.x, l.z).rooms.last().map_or(0, |r| r.lo / FULL);
                put(sim, UVec3::new(l.x, floor.min(d.y as u32 - 1), l.z), units);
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
    /// world surface height. Sorted, so a mesh of them is deterministic.
    pub fn surfaces(&self) -> Vec<(IVec2, f32)> {
        let mut out: Vec<(IVec2, f32)> = self
            .columns
            .iter()
            .flat_map(|(c, rooms)| {
                rooms
                    .iter()
                    .filter(|(_, w, _)| *w >= MIN_VISIBLE)
                    .map(move |(lo, w, _)| (c.xz(), c.y as f32 + (lo + w) as f32 / FULL as f32))
            })
            .collect();
        out.sort_unstable_by(|a, b| (a.0.y, a.0.x).cmp(&(b.0.y, b.0.x)).then(a.1.total_cmp(&b.1)));
        out
    }

    /// Puts back a column read from a save.
    pub fn insert(&mut self, column: IVec3, rooms: Vec<ParkedRoom>) {
        self.columns.insert(column, rooms);
    }
}

/// Where water leaving the window at world column `start` ends up: it runs
/// down the generator's ground (steepest descent, looking further out
/// across flat ledges) until it reaches the sea or a highland lake (`None`:
/// they take it, as standing water outside the window never changes) or a
/// hollow, never into the window's columns `window.0..window.1`.
/// Returns the world cell above the hollow's ground.
pub fn run_off(gen: &WorldGen, start: IVec2, window: (IVec2, IVec2)) -> Option<IVec3> {
    let outside = |p: IVec2| p.cmplt(window.0).any() || p.cmpge(window.1).any();
    let height = |p: IVec2| gen.shape(p.x as f32, p.y as f32).height;
    let (mut p, mut h) = (start, height(start));
    let under_water = |p: IVec2, h: f32| h < gen.water_level(p.x as f32, p.y as f32);
    const DIRS: [IVec2; 8] = [
        IVec2::new(1, 0),
        IVec2::new(-1, 0),
        IVec2::new(0, 1),
        IVec2::new(0, -1),
        IVec2::new(1, 1),
        IVec2::new(1, -1),
        IVec2::new(-1, 1),
        IVec2::new(-1, -1),
    ];
    for _ in 0..512 {
        if under_water(p, h) {
            return None;
        }
        let mut next = None;
        for reach in [2, 6, 16] {
            for d in DIRS {
                let q = p + d * reach;
                if !outside(q) {
                    continue;
                }
                let hq = height(q);
                if hq < next.map_or(h, |(_, best)| best) {
                    next = Some((q, hq));
                }
            }
            if next.is_some() {
                break;
            }
        }
        match next {
            Some((q, hq)) => (p, h) = (q, hq),
            None => break,
        }
    }
    Some(IVec3::new(p.x, h.floor() as i32 + 1, p.y))
}

/// The water levels over `sim`, a window whose cell 0 is world `origin`.
pub fn window_levels(gen: &WorldGen, sim: &WaterSim, origin: IVec3) -> WaterLevels {
    let d = sim.dims().as_ivec3();
    gen.water_levels(origin.xz(), origin.xz() + IVec2::new(d.x, d.z))
}

/// Column `(x, z)`'s water level, in the window's own heights.
fn level(levels: &WaterLevels, origin: IVec3, x: u32, z: u32) -> f32 {
    levels.at(origin.xz() + IVec2::new(x as i32, z as i32)) - origin.y as f32
}

/// The key of a window's column `(x, z)`: window cell 0 at world `origin`.
fn key(origin: IVec3, x: u32, z: u32) -> IVec3 {
    origin + IVec3::new(x as i32, 0, z as i32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::voxel_terrain::{
        water::sim::WaterParams,
        world::{
            generator::WorldGen,
            terrain::{Terrain, STRIDE},
        },
    };

    fn sim_at(gen: &WorldGen, origin_chunk: IVec3) -> (Terrain, WaterSim) {
        let mut t = Terrain::new_at(UVec3::new(1, 1, 1), origin_chunk);
        gen.generate(&mut t);
        let mut sim = WaterSim::for_terrain(&t);
        sim.params = WaterParams { drain_edges: false, edge_level: 0, drain_floor: false, evaporate_at: 0 };
        (t, sim)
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

    /// Water drained over a window's side runs off outside, and comes back
    /// into a window that covers where it went: none is made or lost.
    #[test]
    fn drained_water_runs_off_and_comes_back() {
        let gen = WorldGen::default();
        let (t, mut a) = sim_at(&gen, IVec3::ZERO);
        let o = t.origin();
        a.params = WaterParams { drain_edges: true, edge_level: 0, drain_floor: false, evaporate_at: 0 };
        // A pond poured by the window's -x side.
        a.add(UVec3::new(1, 60, 30), 400 * FULL);
        let total = a.total();
        let mut parked = ParkedWater::default();
        for _ in 0..400 {
            a.step();
            let drained = a.take_drained();
            parked.drain(&drained, &a, o);
        }
        assert!(parked.total() > 0, "nothing drained");
        assert_eq!(a.total() + parked.total(), total);
        // All of it left over the -x side.
        assert!(parked.outflow().iter().all(|(c, _)| c.x == o.x - 1), "{:?}", parked.outflow());
        // Run off, then a window over where each went takes it back
        // (whatever went into the sea is the sea's).
        let window = (o.xz(), o.xz() + IVec2::new(a.dims().x as i32, a.dims().z as i32));
        let mut sea = 0;
        for (start, units) in parked.outflow() {
            let to = run_off(&gen, start.xz(), window);
            if to.is_none() {
                sea += units;
            }
            parked.settle(start, to);
        }
        assert_eq!(a.total() + parked.total() + sea, total);
        // A window around each loose cell takes all of it in its box.
        loop {
            let Some(cell) = parked.loose().map(|(c, _)| c).next() else { break };
            let (t2, mut b) = sim_at(&gen, (cell - 2).div_euclid(IVec3::splat(60)));
            let before = parked.total();
            parked.release(&mut b, t2.origin());
            assert_eq!(b.total(), before - parked.total());
            assert!(parked.loose().all(|(c, _)| c != cell), "loose water at {cell} not taken");
        }
    }

    /// Running off only goes down, never into the window, and ends in the
    /// sea or at a cell above the ground.
    #[test]
    fn run_off_goes_downhill_outside_the_window() {
        let gen = WorldGen::default();
        let window = (IVec2::new(2, 2), IVec2::new(242, 242));
        let mut seas = 0;
        for start in [IVec2::new(-1, 100), IVec2::new(242, 60), IVec2::new(120, -1), IVec2::new(-400, 900), IVec2::new(700, -300)] {
            let h0 = gen.shape(start.x as f32, start.y as f32).height;
            match run_off(&gen, start, window) {
                Some(to) => {
                    let h = gen.shape(to.x as f32, to.z as f32).height;
                    assert!(h <= h0 && h >= gen.water_level(to.x as f32, to.z as f32), "{start} ({h0}) ran to {to} ({h})");
                    assert_eq!(to.y, h.floor() as i32 + 1);
                    assert!(to.xz().cmplt(window.0).any() || to.xz().cmpge(window.1).any(), "into the window: {to}");
                }
                None => seas += 1,
            }
        }
        assert!(seas < 5, "everything ran into the sea");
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
            sim.params = WaterParams { drain_edges: false, edge_level: 0, drain_floor: false, evaporate_at: 0 };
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
        let lake = (-6..6)
            .flat_map(|z| (-6..6).map(move |x| IVec2::new(x, z)))
            .find_map(|c| gen.lake_at(c))
            .expect("a lake near the start");
        // Window edge 30 short of the centre, the lake inside it.
        let chunk = |v: f32| (v / STRIDE as f32).floor() as i32;
        let origin_chunk = IVec3::new(chunk(lake.centre.x - 30.0), chunk(lake.level - 20.0), chunk(lake.centre.y) - 1);
        let mut t = Terrain::new_at(UVec3::new(2, 1, 2), origin_chunk);
        gen.generate(&mut t);
        let o = t.origin();
        let mut sim = WaterSim::for_terrain(&t);
        sim.params = WaterParams { drain_edges: true, edge_level: 0, drain_floor: false, evaporate_at: 2 };
        let levels = window_levels(&gen, &sim, o);
        assert!((0..sim.dims().x as i32).any(|x| levels.at(o.xz() + IVec2::new(x, 0)) == lake.level));
        sim.set_edge_levels(|x, z| ((levels.at(o.xz() + IVec2::new(x as i32, z as i32)) - o.y as f32).max(0.0) * FULL as f32) as u32);
        let mut parked = ParkedWater::default();
        assert_eq!(parked.unpark(&mut sim, o, &levels), 0);
        let total = sim.total();
        let edge_wet = (0..sim.dims().z).filter(|&z| sim.column_water(sim.column_index(0, z)).iter().any(|r| r.1 > 0)).count();
        assert!(total > 1000 * FULL as u64 && edge_wet > 10, "{total} units, {edge_wet} wet edge columns");
        for _ in 0..200 {
            sim.step();
        }
        let drained: u64 = sim.take_drained().iter().map(|d| d.units).sum();
        assert!(drained * 1000 < total, "{drained} of {total} drained");
        parked.park(&sim, o, &levels);
        assert_eq!(parked.column_count(), 0, "the lake moved");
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
        // A stretch well along it, a window round it.
        let q = river.points[river.points.len() * 3 / 4];
        let chunk = |v: f32| (v / STRIDE as f32).floor() as i32;
        let origin_chunk = IVec3::new(chunk(q.p.x) - 1, chunk(q.level - 20.0).max(0), chunk(q.p.y) - 1);
        let mut t = Terrain::new_at(UVec3::new(2, 1, 2), origin_chunk);
        gen.generate(&mut t);
        let o = t.origin();
        let mut sim = WaterSim::for_terrain(&t);
        sim.params = WaterParams { drain_edges: true, edge_level: 0, drain_floor: false, evaporate_at: 2 };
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
}
