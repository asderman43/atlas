//! The generator's height where no chunk is known: on a lattice of columns fixed to the world,
//! and straight between them. It need not be exact, but the same for all who ask.

use std::sync::{Arc, Mutex};

use bevy_math::prelude::*;
use bevy_platform::collections::HashMap;

use super::{REACH, SIDE};
use crate::{generator::WorldGen, lod::NodeKey};

/// World units between the lattice's columns, and columns along a tile.
const APART: i32 = 4;
const TILE: i32 = 16;

/// Ground covers what is under it from this far under its height on: noise and carving take up to
/// that much off it, and a surface chunk is not to be in the shade of the ground of its own slope.
pub(super) const UNDER: i32 = 3;

/// Heights are in parts of a unit.
const PARTS: i32 = 16;

/// Columns of the lattice along a region, and what they are apart, in the region's samples.
pub const LATTICE: usize = 26;
const SAMPLES: i32 = 4;

type Tile = Arc<[i16; (TILE * TILE) as usize]>;

/// The lattice's tiles asked for so far. Clones share them.
#[derive(Clone, Default)]
pub struct Ground(Arc<Mutex<HashMap<IVec2, Tile>>>);

impl Ground {
    /// Tiles kept before it starts over: 2 MB, 16 km².
    const LIMIT: usize = 4000;

    fn tile(&self, gen: &WorldGen, at: IVec2) -> Tile {
        if let Some(tile) = self.0.lock().ok().and_then(|t| t.get(&at).cloned()) {
            return tile;
        }
        let columns: Vec<Vec2> = (0..TILE * TILE).map(|i| ((at * TILE + IVec2::new(i % TILE, i / TILE)) * APART).as_vec2()).collect();
        let shapes = gen.shapes_at(&columns);
        let tile: Tile = Arc::new(std::array::from_fn(|i| (shapes[i].height * PARTS as f32).floor() as i16));
        if let Ok(mut tiles) = self.0.lock() {
            if tiles.len() >= Self::LIMIT {
                tiles.clear();
            }
            tiles.insert(at, tile.clone());
        }
        tile
    }

    /// Asks the generator for what [`Self::heights`] of this chunk needs (some 55 us a tile, one a
    /// chunk as they are shared), so that it is there on the frame's thread.
    pub fn prepare(&self, gen: &WorldGen, key: NodeKey) -> Heights {
        self.gather(key, |at| self.tile(gen, at))
    }

    /// The heights over a chunk's region. Tiles nobody prepared count as no ground.
    pub fn heights(&self, key: NodeKey) -> Heights {
        let none: Tile = Arc::new([i16::MIN; (TILE * TILE) as usize]);
        self.gather(key, |at| self.0.lock().ok().and_then(|t| t.get(&at).cloned()).unwrap_or_else(|| none.clone()))
    }

    fn gather(&self, key: NodeKey, tile: impl Fn(IVec2) -> Tile) -> Heights {
        let apart = SAMPLES * key.step();
        let first = (key.sample_origin().xz() - REACH * key.step()).div_euclid(IVec2::splat(apart)) * apart;
        let first_column = first / APART;
        let (lo, hi) = (first_column.div_euclid(IVec2::splat(TILE)), (first_column + (LATTICE as i32 - 1) * key.step()).div_euclid(IVec2::splat(TILE)));
        let wide = hi.x - lo.x + 1;
        let tiles: Vec<Tile> = (lo.y..=hi.y).flat_map(|z| (lo.x..=hi.x).map(move |x| IVec2::new(x, z))).map(tile).collect();
        let mut of = Box::new([0; LATTICE * LATTICE]);
        for (i, h) in of.iter_mut().enumerate() {
            let c = first_column + IVec2::new((i % LATTICE) as i32, (i / LATTICE) as i32) * key.step() - lo * TILE;
            *h = tiles[(c.x / TILE + wide * (c.y / TILE)) as usize][(c.x % TILE + TILE * (c.y % TILE)) as usize] as i32;
        }
        Heights { first, apart, highest: of.iter().max().unwrap().div_euclid(PARTS), of }
    }
}

/// The ground over a region: the lattice's columns, x first.
#[derive(Clone, Debug)]
pub struct Heights {
    /// The world `(x, z)` of the first, and how far apart they are.
    pub first: IVec2,
    pub apart: i32,
    highest: i32,
    pub of: Box<[i32; LATTICE * LATTICE]>,
}

const _: () = assert!(((LATTICE as i32 - 2) * SAMPLES) as usize >= SIDE);

impl Heights {
    /// The highest world sample that may be rock by them.
    pub fn highest(&self) -> i32 {
        self.highest
    }

    /// The highest rock of a column. In whole numbers, as `light.wesl` asks whether a sample is
    /// no higher: the same there.
    pub fn at(&self, p: IVec2) -> i32 {
        let from = p - self.first;
        let (c, t) = (from.div_euclid(IVec2::splat(self.apart)), from.rem_euclid(IVec2::splat(self.apart)));
        let h = |x: i32, z: i32| self.of[(c.x + x + LATTICE as i32 * (c.y + z)) as usize];
        let u = self.apart - t;
        let sum = (h(0, 0) * u.x + h(1, 0) * t.x) * u.y + (h(0, 1) * u.x + h(1, 1) * t.x) * t.y;
        sum.div_euclid(PARTS * self.apart * self.apart)
    }

    /// Which columns of a block, `step` apart from world `(x, z)` `from` on, have ground at `y` or
    /// higher: `row` is given each row's number and its columns, a bit each.
    pub(super) fn reaching(&self, from: IVec2, step: i32, n: IVec2, y: i32, mut row: impl FnMut(i32, u128)) {
        let cell = |p: IVec2| (p - self.first).div_euclid(IVec2::splat(self.apart));
        for z in 0..n.y {
            let mut bits = 0;
            let mut x = 0;
            while x < n.x {
                let p = from + IVec2::new(x, z) * step;
                let c = cell(p);
                // The columns up to the next of the lattice; all alike, mostly.
                let end = ((self.first.x + (c.x + 1) * self.apart - from.x + step - 1) / step).min(n.x);
                let i = (c.x + LATTICE as i32 * c.y) as usize;
                let four = [self.of[i], self.of[i + 1], self.of[i + LATTICE], self.of[i + LATTICE + 1]];
                let lowest = y * PARTS;
                if four.iter().all(|h| *h >= lowest) {
                    bits |= ((1u128 << end) - 1) & !((1u128 << x) - 1);
                } else if four.iter().any(|h| *h >= lowest) {
                    bits |= (x..end).filter(|x| self.at(from + IVec2::new(*x, z) * step) >= y).fold(0, |bits, x| bits | 1 << x);
                }
                x = end;
            }
            row(z, bits);
        }
    }

    pub fn solid(&self, p: IVec3) -> bool {
        p.y <= self.at(p.xz())
    }
}
