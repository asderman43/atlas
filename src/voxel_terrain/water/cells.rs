//! From columns to voxels: the water as the renderer sees it, per cell.
//!
//! Enshrouded's renderer voxelises the simulation's columns and fetches
//! "dirty boxes" to update; this is ours. Each column the sim reports as
//! changed is rewritten here cell by cell, and the cells that changed go on
//! to the field ([`super::render::WaterField`]).

use bevy::prelude::*;

use super::sim::{WaterSim, FULL, MIN_VISIBLE};

/// Per cell: whether any of it is open, the water level within it, and the
/// flow of any waterfall through it.
#[derive(Resource, Clone, Debug)]
pub struct WaterCells {
    dims: UVec3,
    /// 0 = dry; otherwise the surface height within the cell, `l / 255` of
    /// a cell (255 = full).
    level: Vec<u8>,
    open: Vec<bool>,
    /// Waterfall flow, units per tick; 0 = none.
    stream: Vec<u16>,
    /// Whether the cell is in its column's top room, open to the window's
    /// top: under the sky. Water in a room below a ceiling is in a cave,
    /// and drawn dark.
    sky: Vec<bool>,
    /// Whether the cell holds the surface of a thin film on the move (a
    /// cascade down a slope): drawn like falling water, over the terrain's
    /// bumps, which would otherwise hide it in patches.
    flowing: Vec<bool>,
}

/// A room shallower than this, in units, whose outflow is at least
/// [`FLOWING_FLUX`], is a flowing film ([`WaterCells::is_flowing`]).
const FLOWING_DEPTH: u32 = FULL / 2;

/// Outflow, units per tick over all sides, of a flowing film. Still water
/// stays under half a unit; a cascade's films carry a few units and more.
const FLOWING_FLUX: f32 = 2.0;

impl WaterCells {
    /// All open and dry.
    pub fn new(dims: UVec3) -> Self {
        let n = (dims.x * dims.y * dims.z) as usize;
        WaterCells { dims, level: vec![0; n], open: vec![true; n], stream: vec![0; n], sky: vec![true; n], flowing: vec![false; n] }
    }

    /// The whole sim, voxelised.
    pub fn from_sim(sim: &WaterSim) -> Self {
        let mut cells = WaterCells::new(sim.dims());
        let n = sim.dims().x * sim.dims().z;
        let mut scratch = Vec::new();
        for i in 0..n {
            cells.voxelize_column(sim, i as usize, &mut scratch);
        }
        cells
    }

    pub fn dims(&self) -> UVec3 {
        self.dims
    }

    pub fn index(&self, c: UVec3) -> usize {
        (c.x + self.dims.x * (c.y + self.dims.y * c.z)) as usize
    }

    /// The surface level within the cell as a fraction of its height, or
    /// `None` when dry. 1 for a full cell.
    pub fn level(&self, c: UVec3) -> Option<f32> {
        let l = self.level[self.index(c)];
        (l > 0).then(|| l as f32 / 255.0)
    }

    /// Whether any of the cell is open (not solid through).
    pub fn is_open(&self, c: UVec3) -> bool {
        self.open[self.index(c)]
    }

    /// Whether the cell is open to the sky (in its column's top room).
    pub fn is_sky(&self, c: UVec3) -> bool {
        self.sky[self.index(c)]
    }

    /// Whether the cell holds a flowing film's surface.
    pub fn is_flowing(&self, c: UVec3) -> bool {
        self.flowing[self.index(c)]
    }

    pub fn set_flowing(&mut self, c: UVec3, flowing: bool) {
        let i = self.index(c);
        self.flowing[i] = flowing;
    }

    /// Waterfall flow through the cell, units per tick.
    pub fn stream(&self, c: UVec3) -> u32 {
        self.stream[self.index(c)] as u32
    }

    pub fn set_level(&mut self, c: UVec3, level: Option<f32>) {
        let i = self.index(c);
        self.level[i] = level.map_or(0, |l| (l.clamp(0.0, 1.0) * 255.0).round().max(1.0) as u8);
    }

    pub fn set_open(&mut self, c: UVec3, open: bool) {
        let i = self.index(c);
        self.open[i] = open;
    }

    pub fn set_stream(&mut self, c: UVec3, flow: u32) {
        let i = self.index(c);
        self.stream[i] = flow.min(u16::MAX as u32) as u16;
    }

    /// Rewrites the cells of the given columns from the sim. Returns the flat
    /// indices of the cells that changed.
    pub fn update(&mut self, sim: &WaterSim, columns: &[u32]) -> Vec<u32> {
        let mut changed = Vec::new();
        for &i in columns {
            self.voxelize_column(sim, i as usize, &mut changed);
        }
        changed
    }

    fn voxelize_column(&mut self, sim: &WaterSim, i: usize, changed: &mut Vec<u32>) {
        let xz = sim.column_xz(i);
        let col = sim.column(xz.x, xz.y);
        for y in 0..self.dims.y {
            let c = UVec3::new(xz.x, y, xz.y);
            let (lo, hi) = (y * FULL, (y + 1) * FULL);
            let mut open = false;
            let mut sky = false;
            let mut level = 0u8;
            let mut flowing = false;
            for r in &col.rooms {
                if r.hi <= lo || r.lo >= hi {
                    continue;
                }
                open = true;
                sky |= r.hi >= self.dims.y * FULL;
                if r.water < MIN_VISIBLE {
                    continue;
                }
                let s = r.surface();
                if s > lo {
                    let l = ((s.min(hi) - lo) as f32 / FULL as f32 * 255.0).round().max(1.0) as u8;
                    level = level.max(l);
                    flowing |= r.water < FLOWING_DEPTH && r.flux.iter().map(|f| f.abs()).sum::<f32>() >= FLOWING_FLUX;
                }
            }
            let mut stream = 0u32;
            for f in &col.falls {
                if f.bottom < hi && lo < f.top {
                    stream = stream.max(f.rate as u32);
                }
            }
            let k = self.index(c);
            let stream = stream.min(u16::MAX as u32) as u16;
            if self.level[k] != level || self.open[k] != open || self.stream[k] != stream || self.sky[k] != sky || self.flowing[k] != flowing {
                self.flowing[k] = flowing;
                self.level[k] = level;
                self.open[k] = open;
                self.stream[k] = stream;
                self.sky[k] = sky;
                changed.push(k as u32);
            }
        }
    }
}
