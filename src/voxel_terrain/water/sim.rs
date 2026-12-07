//! Dynamic water: stacked water columns, after Enshrouded.
//!
//! Keen Games' talk "Water Simulation & Rendering in Enshrouded" (Graphics
//! Programming Conference 2025) describes their simulation as **columns**:
//! per (x, z), a stack of blocker sections (terrain, buildings) with a fluid
//! section resting on each, "stackable" so caves and overhangs hold their own
//! water. Water transfers between neighbouring columns, and water going over
//! an edge becomes a **waterfall** section in the column it falls into. This
//! module is that model, with our own details where the talk gives none.
//!
//! # Columns and rooms
//!
//! Heights are in integer units, [`FULL`] per cell. A column's open space,
//! read from the terrain cell by cell through [`cell_room`] (the mesher's own
//! crossing), splits into **rooms**: maximal open intervals `lo..hi`. Each
//! room holds one body of water resting on its floor, so its **surface** is
//! `lo + water`. A room filled past its top is confined: the excess is
//! **overpressure**, worth [`STIFFNESS`] units of head per unit, so U-tubes
//! push water up the other side.
//!
//! # A tick
//!
//! Each room has a pipe per side whose flow persists between ticks (the
//! virtual pipe model of O'Brien & Hodgins 1995 and Mei et al. 2007, which
//! gives the water momentum). From the state at the start of the tick:
//!
//! 1. **Pick the neighbour room** on each side: of the rooms next door that
//!    overlap this one, the one with the lowest head. Water crosses above the
//!    **sill**, the higher of the two floors.
//! 2. **Accelerate**: damp the flow by [`DAMPING`], add [`GAIN`] × the head
//!    difference (the neighbour's head no lower than the sill).
//! 3. **Limit**: no side moves more than levels the two or than is above its
//!    sill; all sides together no more than the room holds.
//! 4. **Move**, integer and conservative. Water that lands more than
//!    [`FALL_MIN`] below its sill feeds a waterfall in the receiving column,
//!    from the sill down to that room's surface.
//!
//! Waterfalls carry no water of their own (it arrives in the same tick);
//! they record a smoothed flow rate for the renderer. Sources add water up to
//! their own height, never above. Edges drain, thin stuck films evaporate,
//! and a column sleeps once its pipes are still.

use bevy::{
    platform::collections::{HashMap, HashSet},
    prelude::*,
};

use crate::voxel_terrain::{
    isosurface::{dual::crossing_t, ISO},
    world::{generator::WaterLevels, terrain::Terrain},
};

/// Units of water in one full cell height.
pub const FULL: u32 = 1024;

/// Head per unit of water forced into a full, closed room.
pub const STIFFNESS: u32 = 16;

/// Each pipe keeps this fraction of its flow per tick.
pub const DAMPING: f32 = 0.9;

/// Each pipe gains this fraction of the head difference per tick.
pub const GAIN: f32 = 0.12;

/// Head differences below this many units don't push water, so a pool can
/// come to rest.
pub const MIN_HEAD: u32 = 3;

/// A drop of more than this below the sill is a waterfall.
pub const FALL_MIN: u32 = FULL / 2;

/// Below this many units a room is drawn dry.
pub const MIN_VISIBLE: u32 = 16;

/// Water outside the window (parked rooms, far columns) is drawn as flat
/// opaque sheets at its surface, so a film there would show as a blue
/// patch lying on the ground where the window's trace shows nothing: such
/// sheets are drawn only from this depth, a sixth of a sample.
pub const SHEET_MIN: u32 = FULL / 6;

/// Source water (`docs/source-water.md`, with [`WaterParams::source_water`]):
/// a room moving less than this (outflow, units per tick, and change) is
/// still.
pub const MOVING: f32 = 4.0;
/// Most a river's column is topped up a tick ([`WaterSim::rivers`]): half
/// a cell, so a pit dug into a channel fills, but not at once.
pub const RIVER_TOPUP: u32 = FULL / 2;

/// Ticks a room must stay still to settle into a source.
pub const SETTLE_TICKS: u16 = 60;
/// Water a room must hold to settle (thin films never do: a spread stream
/// goes when its spring does).
pub const SETTLE_DEPTH: u32 = FULL / 2;
/// Units an unfed room thinner than [`SETTLE_DEPTH`] loses per tick.
pub const DRAIN: u32 = FULL / 8;

/// Simulation settings.
#[derive(Clone, Debug)]
pub struct WaterParams {
    /// Water in a column on the world's side faces drains out of the
    /// world: everything above [`edge_level`](Self::edge_level).
    pub drain_edges: bool,
    /// Height, in units, up to which edge columns keep their water: the sea
    /// outside meets the sea inside, and only water above it (a river, an
    /// overflowing lake) leaves. 0 drains the edges dry.
    pub edge_level: u32,
    /// Rooms open at the world's floor (floor 0) drain: a window above the
    /// ground's lowest band, where open air goes on below it.
    pub drain_floor: bool,
    /// Amounts at or below this in a room that moved nothing are removed.
    /// Keep it under [`MIN_HEAD`]: flooding leaves at least that, and must
    /// leave water the tick keeps.
    pub evaporate_at: u32,
    /// Minecraft-like water (`docs/source-water.md`): rooms are sources
    /// (generated, parked or settled water: stays) or flowing (poured, a
    /// spring's or a river's, and what they spread into: lasts only while
    /// fed). Unfed flowing water thinner than [`SETTLE_DEPTH`] drains
    /// [`DRAIN`] a tick (counted in [`WaterSim::vanished`]); still water at
    /// least that deep settles after [`SETTLE_TICKS`], as does still flowing water between
    /// two sources at its level. Off: water is conserved (the tests' sim).
    pub source_water: bool,
}

impl Default for WaterParams {
    fn default() -> Self {
        WaterParams { drain_edges: true, edge_level: 0, drain_floor: false, evaporate_at: MIN_HEAD - 1, source_water: false }
    }
}

/// Water drained out of the window by a tick, per column: over its side
/// faces (above [`WaterParams::edge_level`]) or through its floor
/// ([`WaterParams::drain_floor`]). Not lost: the world outside takes it
/// ([`ParkedWater::drain`](super::parked::ParkedWater::drain)).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Drained {
    pub column: u32,
    pub units: u64,
    /// Through the floor, not a side.
    pub floor: bool,
}

/// A water source: tops up the room holding `cell` by `rate` units per tick,
/// never above the cell's top. Water appearing above the surface falls as a
/// waterfall.
#[derive(Clone, Copy, Debug)]
pub struct Source {
    pub cell: UVec3,
    pub rate: u32,
}

/// One open interval of a column, and the water resting in it.
#[derive(Clone, Debug, PartialEq)]
pub struct Room {
    /// Floor and ceiling, in units above the world's bottom.
    pub lo: u32,
    pub hi: u32,
    /// Water in the room; more than `hi - lo` is overpressure.
    pub water: u32,
    /// Outflow per side ([`SIDES`]), units per tick.
    pub(super) flux: [f32; 4],
    /// This tick's net change.
    pub(super) delta: i64,
    /// Source water: stays ([`WaterParams::source_water`]).
    pub source: bool,
    /// Ticks this flowing room has been still.
    pub(super) still: u16,
    /// Flowing water joined to a source: hops to the nearest source room
    /// beside it at or over its surface, through joined rooms; 0 = none.
    /// Joined water is fed by the source without moving a whole unit a
    /// tick, so it doesn't drain. Taken from the neighbours each tick, so
    /// with the source gone it counts up to [`MAX_REACH`] and lets go.
    pub(super) reach: u8,
}

/// Hops from a source past which water no longer counts as joined to it
/// ([`Room::reach`]).
const MAX_REACH: u8 = 64;

impl Room {
    fn new(lo: u32, hi: u32) -> Self {
        Room { lo, hi, water: 0, flux: [0.0; 4], delta: 0, source: false, still: 0, reach: 0 }
    }

    pub fn capacity(&self) -> u32 {
        self.hi - self.lo
    }

    /// The top of the water, at most the ceiling.
    pub fn surface(&self) -> u32 {
        self.lo + self.water.min(self.capacity())
    }

    /// The surface, plus the overpressure of a confined room.
    pub fn head(&self) -> i64 {
        let excess = self.water.saturating_sub(self.capacity()) as i64;
        self.surface() as i64 + excess * STIFFNESS as i64
    }
}

/// Water falling through a column, from `top` down to `bottom`.
#[derive(Clone, Debug, PartialEq)]
pub struct Waterfall {
    pub top: u32,
    pub bottom: u32,
    /// Units per tick, smoothed over ticks.
    pub rate: f32,
    pub(super) fed: u32,
}

/// One (x, z) column.
#[derive(Clone, Debug, Default)]
pub struct Column {
    /// Bottom to top.
    pub rooms: Vec<Room>,
    pub falls: Vec<Waterfall>,
}

impl Column {
    /// The room whose `lo..hi` contains height `h`, if any.
    pub fn room_at(&self, h: u32) -> Option<usize> {
        self.rooms.iter().position(|r| r.lo <= h && h < r.hi)
    }

    /// Moves what doesn't fit in a room up the column; the top room, open
    /// to the sky, takes the rest.
    fn spill_up(&mut self) {
        for r in 0..self.rooms.len().saturating_sub(1) {
            let cap = self.rooms[r].capacity();
            let excess = self.rooms[r].water.saturating_sub(cap);
            if excess > 0 {
                self.rooms[r].water = cap;
                self.rooms[r + 1].water += excess;
                self.rooms[r + 1].source |= self.rooms[r].source;
            }
        }
    }

    /// The room `h` is in, or the nearest one below it.
    pub(super) fn room_at_or_below(&self, h: u32) -> Option<usize> {
        self.rooms.iter().rposition(|r| r.lo <= h)
    }
}

/// Side directions: +x, -x, +z, -z.
pub const SIDES: [IVec2; 4] = [IVec2::new(1, 0), IVec2::new(-1, 0), IVec2::new(0, 1), IVec2::new(0, -1)];

/// The water of a world: one [`Column`] per terrain cell column.
#[derive(Resource, Clone, Debug)]
pub struct WaterSim {
    /// Cells per axis; the column grid is `x × z`.
    dims: UVec3,
    pub(super) columns: Vec<Column>,
    pub(super) active: Vec<u32>,
    pub(super) is_active: Vec<bool>,
    pub sources: Vec<Source>,
    /// The world's own sources: rivers' heads and where rivers enter the
    /// window (`WorldGen::river_inflows`). Ticked as `sources` are.
    pub inflows: Vec<Source>,
    /// Rivers' channels as generated, with [`WaterParams::source_water`]:
    /// per column (index) the river's level in units. Each tick tops the
    /// room under it back up toward that level (at most [`RIVER_TOPUP`]),
    /// as a Minecraft river is source blocks: water flowing down a reach
    /// is replaced, so the window's river stays as full as the generator
    /// made it instead of draining to a film (fed only where it enters,
    /// it did, and parking then kept the film). Water heaped more than
    /// [`RIVER_TOPUP`] over the level goes (into `vanished`). Sorted by
    /// column.
    pub rivers: Vec<(u32, u32)>,
    pub params: WaterParams,
    /// Bumped by every edit from outside the tick (adding water, terrain,
    /// rooms), so the GPU sim knows to re-upload.
    pub(super) revision: u64,
    /// What ticks drained since [`take_drained`](Self::take_drained), per
    /// column and side or floor.
    pub(super) drained: HashMap<(u32, bool), u64>,
    /// Per column, the edge level ([`WaterParams::edge_level`]) where a
    /// lake outside meets the window's side; empty: the param everywhere.
    pub(super) edge_levels: Vec<u32>,
    /// The world's water level over the window's columns (world heights),
    /// built with it in the background: what parking and flooding compare
    /// against (`ParkedWater`), so the swap needn't ask the generator.
    pub levels: WaterLevels,
    /// Rooms poured into ([`Self::add`]) since the last tick: fed.
    pub(super) poured: Vec<(usize, usize)>,
    /// Flowing water drained away for want of a source, in all
    /// ([`WaterParams::source_water`]).
    pub vanished: u64,
}

impl WaterSim {
    /// A world of `dims` cells, all open.
    pub fn new(dims: UVec3) -> Self {
        let n = (dims.x * dims.z) as usize;
        let column = Column { rooms: vec![Room::new(0, dims.y * FULL)], falls: Vec::new() };
        WaterSim {
            dims,
            columns: vec![column; n],
            active: Vec::new(),
            is_active: vec![false; n],
            sources: Vec::new(),
            inflows: Vec::new(),
            rivers: Vec::new(),
            params: WaterParams::default(),
            revision: 0,
            drained: HashMap::default(),
            edge_levels: Vec::new(),
            levels: WaterLevels::flat(f32::MIN),
            poured: Vec::new(),
            vanished: 0,
        }
    }

    /// Columns matching `terrain`'s cells, with rooms read from it.
    pub fn for_terrain(terrain: &Terrain) -> Self {
        let d = terrain.dims();
        let dims = UVec3::new(d[0] as u32 - 1, d[1] as u32 - 1, d[2] as u32 - 1);
        let mut sim = WaterSim::new(dims);
        sim.update_terrain(terrain, UVec3::ZERO, dims - UVec3::ONE);
        sim
    }

    /// Takes over from `old`, a sim this one replaces (the window moved):
    /// its revision moves past `old`'s, so the GPU tick re-uploads.
    /// Sets the edge level ([`WaterParams::edge_level`]) of each edge
    /// column `(x, z)` to `level(x, z)`, in units: the water level outside
    /// there (a lake, the sea).
    pub fn set_edge_levels(&mut self, level: impl Fn(u32, u32) -> u32) {
        let d = self.dims;
        self.edge_levels = vec![0; (d.x * d.z) as usize];
        for z in 0..d.z {
            for x in 0..d.x {
                if x == 0 || z == 0 || x + 1 == d.x || z + 1 == d.z {
                    self.edge_levels[(x + d.x * z) as usize] = level(x, z);
                }
            }
        }
        self.revision += 1;
    }

    /// Column `i`'s edge level (meaningful on the window's edge only).
    pub fn edge_level(&self, i: usize) -> u32 {
        self.edge_levels.get(i).copied().unwrap_or(self.params.edge_level)
    }

    pub fn succeed(&mut self, old: &WaterSim) {
        self.revision += old.revision + 1;
    }

    /// Cells per axis.
    pub fn dims(&self) -> UVec3 {
        self.dims
    }

    pub fn column_index(&self, x: u32, z: u32) -> usize {
        (x + self.dims.x * z) as usize
    }

    pub fn column(&self, x: u32, z: u32) -> &Column {
        &self.columns[self.column_index(x, z)]
    }

    pub fn column_xz(&self, i: usize) -> UVec2 {
        UVec2::new(i as u32 % self.dims.x, i as u32 / self.dims.x)
    }

    fn neighbour(&self, i: usize, d: IVec2) -> Option<usize> {
        let p = self.column_xz(i).as_ivec2() + d;
        (p.cmpge(IVec2::ZERO).all() && p.x < self.dims.x as i32 && p.y < self.dims.z as i32)
            .then(|| self.column_index(p.x as u32, p.y as u32))
    }

    /// Total water, in units.
    pub fn total(&self) -> u64 {
        self.columns.iter().flat_map(|c| &c.rooms).map(|r| r.water as u64).sum()
    }

    /// The water at rest in every wet room: `(column, room floor, water,
    /// outflow per side)`. With the terrain, that is the whole sim's state:
    /// rooms are rebuilt from the terrain and waterfalls from the flow.
    pub fn water_state(&self) -> Vec<(u32, u32, u32, [f32; 4])> {
        let mut out = Vec::new();
        for (i, c) in self.columns.iter().enumerate() {
            for r in &c.rooms {
                if r.water > 0 || r.flux.iter().any(|f| *f != 0.0) {
                    out.push((i as u32, r.lo, r.water, r.flux));
                }
            }
        }
        out
    }

    /// Puts back what [`water_state`](Self::water_state) took, into the room
    /// with the same floor (the nearest, if the terrain moved), and wakes
    /// every column it touches. Returns the water that found no room.
    pub fn restore_water(&mut self, state: &[(u32, u32, u32, [f32; 4])]) -> u64 {
        self.revision += 1;
        let mut lost = 0;
        for &(i, lo, water, flux) in state {
            let Some(col) = self.columns.get_mut(i as usize) else {
                lost += water as u64;
                continue;
            };
            let Some(room) = col.rooms.iter_mut().min_by_key(|r| r.lo.abs_diff(lo)) else {
                lost += water as u64;
                continue;
            };
            room.water += water;
            // Water put back (parked, flooded, saved) was at rest: source.
            room.source = true;
            room.flux = flux;
            // Ground changed since (a build over a parked pond): what no
            // longer fits goes up the column, not into overpressure.
            col.spill_up();
            self.wake(i as usize);
        }
        lost
    }

    /// Column `i`'s wet rooms, as [`water_state`](Self::water_state) has
    /// them: `(floor, water, outflow)`.
    pub fn column_water(&self, i: usize) -> Vec<(u32, u32, [f32; 4])> {
        self.columns[i]
            .rooms
            .iter()
            .filter(|r| r.water > 0 || r.flux.iter().any(|f| *f != 0.0))
            .map(|r| (r.lo, r.water, r.flux))
            .collect()
    }

    /// Whether a column's room reaches the window's top: open upward, so
    /// water levels outside apply to it. Only such rooms flood: in a window
    /// under the sea or a lake (deep down), a column's top room can be a
    /// sealed cave.
    fn open_above(&self, room: &Room) -> bool {
        room.hi >= self.dims.y * FULL
    }

    /// What [`flood_below`](Self::flood_below) to `level` would make of
    /// column `i` if it were dry, as [`column_water`](Self::column_water)
    /// has it.
    pub fn flood_state(&self, i: usize, level: f32) -> Vec<(u32, u32, [f32; 4])> {
        self.flood_room(i, level).into_iter().collect()
    }

    /// [`flood_state`](Self::flood_state) without allocating: at most one
    /// room holds water.
    pub fn flood_room(&self, i: usize, level: f32) -> Option<(u32, u32, [f32; 4])> {
        let top = (level * FULL as f32) as u32;
        match self.columns[i].rooms.last() {
            Some(room) if room.lo + MIN_HEAD <= top && self.open_above(room) => Some((room.lo, (top - room.lo).min(room.capacity()), [0.0; 4])),
            _ => None,
        }
    }

    /// Whether column `i`'s water is `rooms`, as
    /// [`column_water`](Self::column_water) would list it, without
    /// allocating.
    pub fn column_water_is(&self, i: usize, rooms: &[(u32, u32, [f32; 4])]) -> bool {
        let mut want = rooms.iter();
        for r in self.columns[i].rooms.iter().filter(|r| r.water > 0 || r.flux.iter().any(|f| *f != 0.0)) {
            if want.next() != Some(&(r.lo, r.water, r.flux)) {
                return false;
            }
        }
        want.next().is_none()
    }

    /// Replaces column `i`'s water with `rooms` (placed as
    /// [`restore_water`](Self::restore_water) does). Returns the water that
    /// found no room.
    pub fn set_column_water(&mut self, i: usize, rooms: &[(u32, u32, [f32; 4])]) -> u64 {
        for r in &mut self.columns[i].rooms {
            r.water = 0;
            r.flux = [0.0; 4];
        }
        let state: Vec<_> = rooms.iter().map(|&(lo, w, f)| (i as u32, lo, w, f)).collect();
        self.wake(i);
        self.restore_water(&state)
    }

    /// What the ticks drained out of the window since the last call.
    pub fn take_drained(&mut self) -> Vec<Drained> {
        let mut out: Vec<Drained> = self.drained.drain().map(|((column, floor), units)| Drained { column, units, floor }).collect();
        out.sort_unstable_by_key(|d| (d.column, d.floor));
        out
    }

    /// Notes `units` drained from column `i` (through the floor if `floor`).
    pub(super) fn record_drain(&mut self, i: usize, units: u64, floor: bool) {
        if units > 0 {
            *self.drained.entry((i as u32, floor)).or_default() += units;
        }
    }

    pub fn active_count(&self) -> usize {
        self.active.len()
    }

    /// Lets every column sleep but those a tick would change: what one tick
    /// of a copy moved, and what it left awake. A new sim wakes every
    /// column, and its first tick over all of them finds most still; this
    /// takes that tick's cost off the frame (on a copy, in the background)
    /// without moving any water. The next tick then steps only these, and
    /// comes out as a full tick would: a column that didn't move in the
    /// copy's tick doesn't move in its own (changes made meanwhile wake
    /// what they touch).
    pub fn sleep_still(&mut self) {
        let mut copy = self.clone();
        let changed = copy.step();
        for i in std::mem::take(&mut self.active) {
            self.is_active[i as usize] = false;
        }
        for i in changed.into_iter().chain(copy.active.iter().copied()) {
            self.wake(i as usize);
        }
    }

    fn wake(&mut self, i: usize) {
        if !self.is_active[i] {
            self.is_active[i] = true;
            self.active.push(i as u32);
        }
    }

    /// The water in the room holding `cell`'s centre, in units (0 in rock).
    pub fn water_at(&self, cell: UVec3) -> u32 {
        let col = self.column(cell.x, cell.z);
        col.room_at(cell.y * FULL + FULL / 2).map_or(0, |r| col.rooms[r].water)
    }

    /// The surface of the room holding `cell`'s centre, in cells, if wet.
    pub fn surface_at(&self, cell: UVec3) -> Option<f32> {
        let col = self.column(cell.x, cell.z);
        let r = &col.rooms[col.room_at(cell.y * FULL + FULL / 2)?];
        (r.water >= MIN_VISIBLE).then(|| r.surface() as f32 / FULL as f32)
    }

    /// Adds water to the room holding `cell` (or the nearest below), up to
    /// its ceiling. Water arriving above the surface falls: a waterfall from
    /// the cell to the surface. Returns what was added.
    pub fn add(&mut self, cell: UVec3, units: u32) -> u32 {
        self.revision += 1;
        let i = self.column_index(cell.x, cell.z);
        let h = cell.y * FULL + FULL / 2;
        let col = &mut self.columns[i];
        let Some(r) = col.room_at_or_below(h) else { return 0 };
        let room = &mut col.rooms[r];
        let added = units.min(room.capacity().saturating_sub(room.water));
        room.water += added;
        let (surface, hi) = (room.surface(), room.hi);
        if added > 0 && h > surface + FALL_MIN {
            feed_fall(col, h.min(hi), surface, added);
        }
        self.poured.push((i, r));
        self.wake(i);
        added
    }

    /// Fills the sky-open room of every column in the box `min..=max`
    /// (cells) up to world height `level` (cells).
    pub fn flood_below(&mut self, level: f32, min: UVec3, max: UVec3) {
        self.revision += 1;
        let top = (level * FULL as f32) as u32;
        for z in min.z..=max.z {
            for x in min.x..=max.x {
                let i = self.column_index(x, z);
                let open = self.columns[i].rooms.last().is_some_and(|r| self.open_above(r));
                let col = &mut self.columns[i];
                let Some(room) = col.rooms.last_mut().filter(|_| open) else { continue };
                // Floors less than `MIN_HEAD` under the level stay dry: no
                // film the tick would evaporate, and nothing a flooded
                // neighbour would push into (see `WaterParams::evaporate_at`).
                if room.lo + MIN_HEAD <= top {
                    room.water = room.water.max((top - room.lo).min(room.capacity()));
                    room.source = true;
                    self.wake(i);
                }
            }
        }
    }

    /// Re-reads the rooms of the columns over the cell box `min..=max` from
    /// `terrain`, moves each body of water into the new room around where it
    /// rested, pushes displaced water up the column, and wakes the region.
    pub fn update_terrain(&mut self, terrain: &Terrain, min: UVec3, max: UVec3) {
        self.revision += 1;
        let max = max.min(self.dims - UVec3::ONE);
        for z in min.z..=max.z {
            for x in min.x..=max.x {
                let i = self.column_index(x, z);
                let rooms = read_rooms(terrain, x, z, self.dims.y);
                let old = std::mem::replace(&mut self.columns[i].rooms, rooms);
                let col = &mut self.columns[i];
                if col.rooms.is_empty() {
                    // Solid to the sky: nowhere to keep water. Rare; drop
                    // it, counted.
                    self.vanished += old.iter().map(|o| o.water as u64).sum::<u64>();
                    continue;
                }
                // Each old body goes to the first new room that reaches above
                // its floor (ground that rose under it lifts it).
                for o in old {
                    if o.water == 0 {
                        continue;
                    }
                    let t = col.rooms.iter().position(|r| r.hi > o.lo).unwrap_or(col.rooms.len() - 1);
                    col.rooms[t].water += o.water;
                    col.rooms[t].source |= o.source;
                }
                col.spill_up();
                col.falls.clear();
            }
        }
        let lo = min.saturating_sub(UVec3::ONE);
        let hi = (max + UVec3::ONE).min(self.dims - UVec3::ONE);
        for z in lo.z..=hi.z {
            for x in lo.x..=hi.x {
                let i = self.column_index(x, z);
                self.wake(i);
            }
        }
    }

    /// Replaces a column's rooms directly (heights in units). For hand-built
    /// worlds; terrain-backed ones use [`Self::update_terrain`]. The column's
    /// water moves to its first new room.
    pub fn set_rooms(&mut self, x: u32, z: u32, rooms: &[(u32, u32)]) {
        self.revision += 1;
        let i = self.column_index(x, z);
        let water: u32 = self.columns[i].rooms.iter().map(|r| r.water).sum();
        self.columns[i].rooms = rooms.iter().map(|&(lo, hi)| Room::new(lo, hi)).collect();
        if let Some(r) = self.columns[i].rooms.first_mut() {
            r.water = water;
        }
        self.wake(i);
    }

    /// Runs until no column is active, or `max` ticks. Returns the ticks run.
    pub fn settle(&mut self, max: usize) -> usize {
        for t in 0..max {
            if self.active.is_empty() && self.sources.is_empty() && self.inflows.is_empty() {
                return t;
            }
            self.step();
        }
        max
    }

    /// Of the rooms of column `n` that overlap `lo..hi`, the one with the
    /// lowest head: where water from `lo..hi` goes.
    fn target_room(&self, n: usize, lo: u32, hi: u32) -> Option<usize> {
        let col = &self.columns[n];
        let mut best: Option<(usize, i64)> = None;
        for (k, r) in col.rooms.iter().enumerate() {
            if r.lo < hi && lo < r.hi {
                let h = r.head();
                if best.is_none_or(|(_, b)| h < b) {
                    best = Some((k, h));
                }
            }
        }
        best.map(|(k, _)| k)
    }

    /// Advances one tick. Returns the columns whose water or waterfalls
    /// changed.
    pub fn step(&mut self) -> Vec<u32> {
        // Fed this tick: poured into, topped up by a source, and (below)
        // everything those flow into.
        let mut fed: HashSet<(usize, usize)> = std::mem::take(&mut self.poured).into_iter().collect();
        // Sources: their water lands with this tick's flows.
        for s in self.sources.iter().chain(&self.inflows).copied().collect::<Vec<_>>() {
            let i = self.column_index(s.cell.x, s.cell.z);
            let h = (s.cell.y + 1) * FULL;
            let col = &mut self.columns[i];
            let Some(r) = col.room_at_or_below(h - 1) else { continue };
            fed.insert((i, r));
            let room = &mut col.rooms[r];
            let limit = h.min(room.hi);
            let added = s.rate.min(limit.saturating_sub(room.surface()));
            if added > 0 {
                room.delta += added as i64;
                let surface = room.surface();
                if limit > surface + FALL_MIN {
                    feed_fall(col, limit, surface, added);
                }
            }
            self.wake(i);
        }
        // Rivers' channels: topped back up to their level.
        if self.params.source_water {
            for k in 0..self.rivers.len() {
                let (i, level) = self.rivers[k];
                let i = i as usize;
                let col = &mut self.columns[i];
                // Only the room holding the level: with rock there (a bank,
                // a built-over bed), the nearest room below is a cave, which
                // would be topped up without end.
                let Some(r) = col.room_at(level.saturating_sub(1)) else { continue };
                let room = &mut col.rooms[r];
                fed.insert((i, r));
                let have = (room.lo + room.water) as i64 + room.delta.max(0);
                let added = (level.min(room.hi) as i64 - have).clamp(0, RIVER_TOPUP as i64);
                if added > 0 {
                    room.delta += added;
                    room.source = true;
                    self.wake(i);
                }
            }
        }

        let mut active = std::mem::take(&mut self.active);
        active.sort_unstable();
        for &i in &active {
            self.is_active[i as usize] = false;
        }

        // Flows, from the state at the start of the tick.
        struct Move {
            from: (usize, usize),
            to: (usize, usize),
            units: u32,
            fall: Option<(u32, u32)>,
        }
        let mut moves: Vec<Move> = Vec::new();
        for &i in &active {
            let i = i as usize;
            for r in 0..self.columns[i].rooms.len() {
                let room = &self.columns[i].rooms[r];
                if room.water == 0 {
                    continue;
                }
                let head = room.head();
                let surface = room.surface();
                let excess = room.water.saturating_sub(room.capacity());
                let mut out = [0f32; 4];
                let mut target = [None; 4];
                for (d, &dir) in SIDES.iter().enumerate() {
                    let Some(n) = self.neighbour(i, dir) else { continue };
                    let Some(b) = self.target_room(n, room.lo, room.hi) else { continue };
                    let other = &self.columns[n].rooms[b];
                    let sill = room.lo.max(other.lo);
                    // Confined water also pushes through an opening at the top.
                    let above_sill = surface.saturating_sub(sill) + excess;
                    if above_sill == 0 {
                        continue;
                    }
                    let diff = head - other.head().max(sill as i64);
                    let push = if diff >= MIN_HEAD as i64 { diff as f32 * GAIN } else { 0.0 };
                    let f = (room.flux[d] * DAMPING + push).max(0.0);
                    out[d] = f.min(diff.max(0) as f32 * 0.5 + 1.0).min(above_sill as f32);
                    let other_surface = other.surface();
                    let fall = (sill > other_surface + FALL_MIN).then_some((sill, other_surface));
                    target[d] = Some(((n, b), fall));
                }
                let total: f32 = out.iter().sum();
                if total > room.water as f32 {
                    let k = room.water as f32 / total;
                    for f in &mut out {
                        *f *= k;
                    }
                }
                for d in 0..4 {
                    let Some((to, fall)) = target[d] else { continue };
                    let units = out[d].floor() as u32;
                    if units > 0 {
                        moves.push(Move { from: (i, r), to, units, fall });
                    }
                }
                self.columns[i].rooms[r].flux = out;
            }
        }

        // Fed: from source rooms and the above, along this tick's flows.
        let sources = self.params.source_water;
        if sources {
            let mut out: HashMap<(usize, usize), Vec<(usize, usize)>> = HashMap::default();
            for m in &moves {
                out.entry(m.from).or_default().push(m.to);
                if self.columns[m.from.0].rooms[m.from.1].source {
                    fed.insert(m.from);
                }
            }
            let mut stack: Vec<(usize, usize)> = fed.iter().copied().collect();
            while let Some(k) = stack.pop() {
                for &t in out.get(&k).into_iter().flatten() {
                    if fed.insert(t) {
                        stack.push(t);
                    }
                }
            }
        }

        // Apply.
        let mut moved: Vec<(usize, usize)> = moves.iter().map(|m| m.from).collect();
        moved.sort_unstable();
        moved.dedup();
        for m in &moves {
            self.columns[m.from.0].rooms[m.from.1].delta -= m.units as i64;
            self.columns[m.to.0].rooms[m.to.1].delta += m.units as i64;
            if let Some((top, bottom)) = m.fall {
                feed_fall(&mut self.columns[m.to.0], top, bottom, m.units);
            }
        }

        let mut touched: Vec<usize> = active.iter().map(|&i| i as usize).collect();
        touched.extend(moves.iter().map(|m| m.to.0));
        touched.sort_unstable();
        touched.dedup();
        let mut changed: Vec<u32> = Vec::new();
        let mut drains: Vec<(usize, u64, bool)> = Vec::new();
        for &i in &touched {
            let xz = self.column_xz(i);
            let edge = xz.x == 0 || xz.y == 0 || xz.x + 1 == self.dims.x || xz.y + 1 == self.dims.z;
            let drain = self.params.drain_edges && edge;
            let edge_level = self.edge_level(i);
            let evaporate_at = self.params.evaporate_at;
            // Source rooms beside each of this column's rooms, at their
            // level (Minecraft's two-source rule), read before it changes.
            // And whether one beside stands at or over its surface: water
            // joined to a source is fed by it, even once the flux from it
            // has decayed under a unit a tick and no longer counts as a
            // move. Without, a shallow bay or ditch off a lake drained a
            // little, refilled from it, drained again, for ever (flicker,
            // and the lake leaked into `vanished`).
            let beside: Vec<(u32, u8)> = if sources {
                (0..self.columns[i].rooms.len())
                    .map(|r| {
                        let room = &self.columns[i].rooms[r];
                        if room.source || room.water == 0 {
                            return (0, 0);
                        }
                        let s = room.surface();
                        let (mut level, mut reach) = (0, u8::MAX);
                        for n in SIDES.iter().filter_map(|&d| self.neighbour(i, d)) {
                            let mut at_level = false;
                            for o in &self.columns[n].rooms {
                                if !(o.water > 0 && o.lo < room.hi && room.lo < o.hi) {
                                    continue;
                                }
                                // Its water stands into this room, at or
                                // over this room's surface.
                                let joins = o.surface() + MIN_HEAD >= s && o.surface() > o.lo.max(room.lo);
                                if o.source {
                                    at_level |= o.surface().abs_diff(s) <= MIN_HEAD;
                                    if joins {
                                        reach = 1;
                                    }
                                } else if joins && o.reach > 0 {
                                    reach = reach.min(o.reach.saturating_add(1));
                                }
                            }
                            level += at_level as u32;
                        }
                        (level, if reach > MAX_REACH { 0 } else { reach })
                    })
                    .collect()
            } else {
                Vec::new()
            };
            let mut vanished = 0u64;
            let river = self.rivers.binary_search_by_key(&(i as u32), |r| r.0).ok().map(|k| self.rivers[k].1);
            let col = &mut self.columns[i];
            let mut any = false;
            let mut busy = false;
            for (r, room) in col.rooms.iter_mut().enumerate() {
                let before = room.water;
                let delta = std::mem::take(&mut room.delta);
                let mut w = (room.water as i64 + delta).max(0) as u32;
                let stuck = delta == 0 && moved.binary_search(&(i, r)).is_err();
                if sources && !room.source && w > 0 {
                    let outflow: f32 = room.flux.iter().sum();
                    let moving = outflow >= MOVING || delta.unsigned_abs() as f32 >= MOVING;
                    // Unfed and thin (a film, a stream): it goes. Deep
                    // water waits to come to rest, and settles.
                    let (level, reach) = beside[r];
                    room.reach = reach;
                    let joined = reach > 0;
                    if !fed.contains(&(i, r)) && !joined && w < SETTLE_DEPTH {
                        let gone = w.min(DRAIN);
                        w -= gone;
                        vanished += gone as u64;
                    }
                    if moving {
                        room.still = 0;
                    } else {
                        room.still = room.still.saturating_add(1);
                    }
                    if (room.still >= SETTLE_TICKS && (w >= SETTLE_DEPTH || joined)) || level >= 2 {
                        room.source = true;
                    }
                    // Flowing water is watched until it settles or goes.
                    busy |= !room.source;
                }
                // A river's channel holds its level: what piles over it
                // (momentum heaps water at bends, and it spilled over the
                // banks) goes, as the sea takes what reaches it.
                if let Some(level) = river.filter(|&l| sources && room.lo < l && l <= room.hi) {
                    let cap = (level + RIVER_TOPUP).min(room.hi).saturating_sub(room.lo);
                    if w > cap {
                        vanished += (w - cap) as u64;
                        w = cap;
                    }
                }
                if drain {
                    let kept = w.min(edge_level.saturating_sub(room.lo));
                    drains.push((i, (w - kept) as u64, false));
                    w = kept;
                }
                if self.params.drain_floor && room.lo == 0 {
                    drains.push((i, w as u64, true));
                    w = 0;
                }
                if stuck && w <= evaporate_at {
                    // Counted, like every other loss.
                    vanished += w as u64;
                    w = 0;
                }
                room.water = w;
                if w == 0 {
                    room.flux = [0.0; 4];
                    room.source = false;
                    room.still = 0;
                    room.reach = 0;
                }
                if w != before {
                    any = true;
                }
                if room.flux.iter().any(|&f| f >= 1.0) {
                    busy = true;
                }
            }
            // Waterfalls: smooth the rate toward this tick's feed.
            let had_falls = !col.falls.is_empty();
            for f in &mut col.falls {
                f.rate = 0.75 * f.rate + 0.25 * f.fed as f32;
                f.fed = 0;
            }
            col.falls.retain(|f| f.rate >= 1.0);
            if had_falls {
                any = true;
                busy |= !col.falls.is_empty();
            }
            if any {
                changed.push(i as u32);
            }
            if any || busy {
                self.wake(i);
            }
            self.vanished += vanished;
        }

        for (i, units, floor) in drains {
            self.record_drain(i, units, floor);
        }

        // Neighbours of what changed may now flow.
        for &i in &changed {
            for d in SIDES {
                if let Some(n) = self.neighbour(i as usize, d) {
                    if self.columns[n].rooms.iter().any(|r| r.water > 0) {
                        self.wake(n);
                    }
                }
            }
        }
        changed
    }
}

/// Feeds `units` this tick into the waterfall from `top` to `bottom` in
/// `col`, starting one if there is none at that top.
fn feed_fall(col: &mut Column, top: u32, bottom: u32, units: u32) {
    if let Some(f) = col.falls.iter_mut().find(|f| f.top.abs_diff(top) < FULL / 2) {
        f.fed += units;
        f.bottom = bottom;
        f.top = f.top.max(top);
    } else {
        col.falls.push(Waterfall { top, bottom, rate: 0.0, fed: units });
    }
}

/// The rooms of column `(x, z)`: the open parts of its cells, merged where
/// one cell's opening runs into the next.
pub fn read_rooms(terrain: &Terrain, x: u32, z: u32, height: u32) -> Vec<Room> {
    let mut rooms: Vec<Room> = Vec::new();
    for y in 0..height {
        let (floor, ceil) = cell_room(terrain, UVec3::new(x, y, z));
        if floor == ceil {
            continue;
        }
        let lo = y * FULL + floor as u32;
        let hi = y * FULL + ceil as u32;
        match rooms.last_mut() {
            Some(r) if r.hi == lo => r.hi = hi,
            _ => rooms.push(Room::new(lo, hi)),
        }
    }
    rooms
}

/// Floor and ceiling of terrain cell `c`, in water units from its bottom,
/// read along the cell's central vertical line.
///
/// The density on that line at the bottom and top faces is the mean of the
/// face's four corners (the bilinear interpolant at the face centre), and the
/// crossing between them goes through [`crossing_t`], as the mesher's does.
pub fn cell_room(terrain: &Terrain, c: UVec3) -> (u16, u16) {
    let (x, y, z) = (c.x as usize, c.y as usize, c.z as usize);
    let face = |y: usize| {
        let d = |dx: usize, dz: usize| terrain.get(x + dx, y, z + dz).density() as u32;
        ((d(0, 0) + d(1, 0) + d(0, 1) + d(1, 1) + 2) / 4) as u8
    };
    let (bottom, top) = (face(y), face(y + 1));
    let full = FULL as u16;
    match (bottom > ISO, top > ISO) {
        (true, true) => (full, full),
        (false, false) => (0, full),
        (true, false) => {
            let t = crossing_t(bottom, top);
            ((t * FULL as f32).round() as u16, full)
        }
        (false, true) => {
            let t = crossing_t(bottom, top);
            (0, (t * FULL as f32).round() as u16)
        }
    }
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
