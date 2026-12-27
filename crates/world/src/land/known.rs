//! Heights of the ground asked for lately, so that footprints beside one another, and one that is
//! dug again and again, don't ask the generator for the same column twice.
//!
//! Two kinds, by level, as [`super::rows`] asks them: **near** columns in tiles of a node's
//! footprint, which a build's own columns fill for nothing ([`ColumnCache`]), and **far** ones, on
//! their diagonals' lattice, in blocks. A height is a pure function of its place, so it doesn't
//! matter who writes one, when, or twice: a cell holds nothing yet, or the one right value.

use std::sync::{
    atomic::{AtomicBool, AtomicU32, Ordering::Relaxed},
    Arc, Mutex,
};

use bevy_math::prelude::*;
use bevy_platform::collections::HashMap;

use super::{rows::{Row, Rows}, sweep::{Area, EVERY}};
use crate::{generator::{ColumnCache, WorldGen}, lod::NodeKey, terrain::{CHUNK, STRIDE}};
use atlas_voxel::APRON;

/// Tiles and blocks kept, those longest unused going first: 14 KB and 1 KB each, 2.4 MB in all.
const TILES: usize = 96;
const BLOCKS: usize = 1024;

/// Columns of a tile a side: a node's own.
const TILE: i32 = STRIDE as i32;
/// Far columns of a block, along the diagonal and across diagonals.
const BLOCK: i32 = 16;

/// Heights, a square of them; NaN: not known.
struct Cells {
    of: Box<[AtomicU32]>,
    /// The columns of a build have been put in.
    whole: AtomicBool,
}

impl Cells {
    fn new(side: i32) -> Arc<Self> {
        Arc::new(Cells { of: (0..side * side).map(|_| AtomicU32::new(f32::NAN.to_bits())).collect(), whole: AtomicBool::new(false) })
    }
}

type Kept<K> = HashMap<K, (Arc<Cells>, u64)>;

#[derive(Default)]
struct Map {
    /// Seed and window (its bits: the shape depends on its centre) of the world they are of.
    world: (u32, [u32; 2]),
    /// By level and node.
    tiles: Kept<(u8, IVec2)>,
    /// By level, band and place.
    blocks: Kept<(u8, u8, IVec2)>,
    /// The clock for least recently used.
    clock: u64,
}

/// Thread-safe; clones share it.
#[derive(Clone, Default)]
pub(super) struct Heights {
    map: Arc<Mutex<Map>>,
    columns: ColumnCache,
}

/// [`Heights`] of one world.
pub(super) struct Known<'a> {
    pub(super) heights: &'a Heights,
    pub(super) gen: &'a WorldGen,
}

/// Those a footprint's rows lie in.
pub(super) struct Open {
    near: Grid,
    /// By band.
    far: Vec<Grid>,
}

/// `n.x` by `n.y` pieces from `first` on, x first.
struct Grid {
    side: i32,
    first: IVec2,
    n: IVec2,
    cells: Vec<Arc<Cells>>,
}

impl Grid {
    /// The pieces holding the places `lo..=hi`.
    fn over<K: std::hash::Hash + Eq + Copy>(kept: &mut Kept<K>, clock: u64, side: i32, (lo, hi): (IVec2, IVec2), key: impl Fn(IVec2) -> K) -> Grid {
        let (first, last) = (lo.div_euclid(IVec2::splat(side)), hi.div_euclid(IVec2::splat(side)));
        let n = (last - first + 1).max(IVec2::ZERO);
        let cells = (0..n.x * n.y).map(|i| {
            let slot = kept.entry(key(first + IVec2::new(i % n.x, i / n.x))).or_insert_with(|| (Cells::new(side), clock));
            slot.1 = clock;
            slot.0.clone()
        });
        Grid { side, first, n, cells: cells.collect() }
    }

    /// Goes through places `at`, `at + way`, .. as many as `out` has, in runs within one piece: `f`
    /// gets its cells, the first one's number, how far on the next is, and the run's part of `out`.
    fn runs(&self, mut at: IVec2, way: IVec2, n: usize, mut f: impl FnMut(&[AtomicU32], i32, i32, std::ops::Range<usize>)) {
        let mut done = 0;
        while done < n {
            let (piece, cell) = (at.div_euclid(IVec2::splat(self.side)), at.rem_euclid(IVec2::splat(self.side)));
            let left = |cell: i32, way: i32| match way {
                0 => i32::MAX,
                1 => self.side - cell,
                _ => cell + 1,
            };
            let run = left(cell.x, way.x).min(left(cell.y, way.y)).min((n - done) as i32);
            let p = piece - self.first;
            debug_assert!(p.cmpge(IVec2::ZERO).all() && p.cmplt(self.n).all(), "{at} was not opened");
            f(&self.cells[(p.x + self.n.x * p.y) as usize].of, cell.x + self.side * cell.y, way.x + self.side * way.y, done..done + run as usize);
            at += way * run;
            done += run as usize;
        }
    }

    fn read(&self, at: IVec2, way: IVec2, out: &mut [f32]) {
        self.runs(at, way, out.len(), |cells, first, by, to| {
            for (i, h) in (0..).zip(&mut out[to]) {
                *h = f32::from_bits(cells[(first + i * by) as usize].load(Relaxed));
            }
        });
    }

    fn write(&self, at: IVec2, way: IVec2, from: &[f32]) {
        self.runs(at, way, from.len(), |cells, first, by, to| {
            for (i, h) in (0..).zip(&from[to]) {
                cells[(first + i * by) as usize].store(h.to_bits(), Relaxed);
            }
        });
    }
}

fn forget<K: std::hash::Hash + Eq + Copy>(kept: &mut Kept<K>, most: usize) {
    if kept.len() > most {
        // An eighth more than is needed, so that it isn't done each time.
        let mut used: Vec<u64> = kept.values().map(|k| k.1).collect();
        let nth = kept.len() - most + most / 8;
        let oldest = *used.select_nth_unstable(nth - 1).1;
        kept.retain(|_, k| k.1 > oldest);
    }
}

impl Heights {
    pub(super) fn new(columns: ColumnCache) -> Self {
        Heights { columns, ..Default::default() }
    }

    /// What it takes in memory.
    pub(super) fn bytes(&self) -> usize {
        self.map.lock().map_or(0, |m| 4 * (m.tiles.len() * (TILE * TILE) as usize + m.blocks.len() * (BLOCK * BLOCK) as usize))
    }
}

impl Known<'_> {
    pub(super) fn open(&self, area: &Area, rows: &Rows, raised: bool) -> Open {
        let level = area.footprint.level;
        let world = (self.gen.seed, self.gen.window.to_array().map(f32::to_bits));
        // (A panic elsewhere while it was locked leaves it whole.)
        let mut map = self.heights.map.lock().unwrap_or_else(|e| e.into_inner());
        if map.world != world {
            *map = Map { world, ..Map::default() };
        }
        map.clock += 1;
        let clock = map.clock;
        let last = area.hi - if raised { IVec2::ZERO } else { IVec2::X };
        let near = Grid::over(&mut map.tiles, clock, TILE, (area.lo - area.near() * IVec2::X, last + area.near() * IVec2::Y), |at| (level, at));
        let far = (0..rows.bands().len() as u8).map(|b| {
            let of = rows.all().iter().filter(|r| r.band == Some(b) && !r.range().is_empty());
            let places = of.fold((IVec2::MAX, IVec2::MIN), |(lo, hi), r| {
                let from = IVec2::new(r.first, r.d / EVERY);
                (lo.min(from), hi.max(from + IVec2::X * (r.range().len() as i32 - 1)))
            });
            Grid::over(&mut map.blocks, clock, BLOCK, places, |at| (level, b, at))
        });
        let open = Open { near, far: far.collect() };
        forget(&mut map.tiles, TILES);
        forget(&mut map.blocks, BLOCKS);
        drop(map);
        self.take_columns(&open.near, level);
        open
    }

    /// Fills tiles from the columns of nodes that were built.
    fn take_columns(&self, near: &Grid, level: u8) {
        for (i, tile) in (0..).zip(&near.cells) {
            if tile.whole.load(Relaxed) {
                continue;
            }
            let at = near.first + IVec2::new(i % near.n.x, i / near.n.x);
            let key = NodeKey { level, index: IVec3::new(at.x, 0, at.y) };
            let Some(columns) = self.heights.columns.known(self.gen, key.sample_origin().xz(), key.step(), [CHUNK; 2]) else { continue };
            // A node's samples begin `APRON` before its own; those round it are of the tiles beside.
            let (lo, hi) = (near.first * TILE, (near.first + near.n) * TILE);
            for z in 0..CHUNK as i32 {
                let c = at * TILE - APRON as i32 + IVec2::Y * z;
                let (from, to) = (lo.x.max(c.x), hi.x.min(c.x + CHUNK as i32));
                if c.y >= lo.y && c.y < hi.y {
                    let row: [f32; CHUNK] = std::array::from_fn(|x| columns.height(x, z as usize));
                    near.write(IVec2::new(from, c.y), IVec2::X, &row[(from - c.x) as usize..(to - c.x) as usize]);
                }
            }
            tile.whole.store(true, Relaxed);
        }
    }
}

/// A row's grid, its first place there, and the way to the next.
fn place(row: &Row) -> (IVec2, IVec2) {
    match row.band {
        None => (IVec2::new(row.first, row.d - row.first), IVec2::new(1, -1)),
        Some(_) => (IVec2::new(row.first, row.d / EVERY), IVec2::X),
    }
}

impl Open {
    fn grid(&self, row: &Row) -> &Grid {
        row.band.map_or(&self.near, |b| &self.far[b as usize])
    }

    /// The heights of all rows, one after another; NaN where one isn't known.
    pub(super) fn read(&self, rows: &Rows, out: &mut [f32]) {
        for row in rows.all() {
            let (at, way) = place(row);
            self.grid(row).read(at, way, &mut out[row.range()]);
        }
    }

    pub(super) fn keep(&self, rows: &Rows, heights: &[f32]) {
        for row in rows.all() {
            let (at, way) = place(row);
            self.grid(row).write(at, way, &heights[row.range()]);
        }
    }

    /// Those of the footprint's own columns, x first.
    pub(super) fn read_own(&self, area: &Area, out: &mut [f32]) {
        for (z, out) in (area.lo.y..).zip(out.chunks_mut(area.footprint.n.x as usize)) {
            self.near.read(IVec2::new(area.lo.x, z), IVec2::X, out);
        }
    }

    pub(super) fn keep_own(&self, area: &Area, heights: &[f32]) {
        for (z, from) in (area.lo.y..).zip(heights.chunks(area.footprint.n.x as usize)) {
            self.near.write(IVec2::new(area.lo.x, z), IVec2::X, from);
        }
    }
}
