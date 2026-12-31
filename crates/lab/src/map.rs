//! The map's data: what the ground is at each point of a picture from above.

use atlas_voxel::Material;
use atlas_world::{
    foliage,
    generator::{Biome, Climate, WorldGen},
};
use bevy_math::Vec2;

use crate::{kinds::Kind, work::Turn};

/// The ground at a place.
#[derive(Clone, Copy, Debug)]
pub struct Cell {
    pub height: f32,
    /// Rise per unit, whichever way it goes.
    pub slope: f32,
    pub top: Material,
    pub kind: Kind,
    pub biome: Biome,
    pub climate: Climate,
    /// The share of places that have a tree or a cactus.
    pub trees: f32,
}

/// The ground at the places `at`.
pub fn cells(gen: &WorldGen, at: &[Vec2]) -> Vec<Cell> {
    let cell = |(p, s): (&Vec2, atlas_world::generator::Surface)| {
        let (slope, biome) = (s.rise.length(), s.shape.biome);
        // As `foliage::place` has it: what they stand on.
        let takes_trees = match s.top {
            Material::Grass => true,
            Material::Sand => biome.desert >= 0.5,
            Material::Snow => biome.tundra >= 0.5,
            _ => false,
        };
        let trees = if takes_trees && slope <= 0.75 { foliage::stand(gen, *p, s.shape.height, slope, &s.shape).keep.min(1.0) } else { 0.0 };
        Cell { height: s.shape.height, slope, top: s.top, kind: Kind::of(&biome), biome, climate: gen.climate(*p), trees }
    };
    at.iter().zip(gen.surfaces_at(at)).map(cell).collect()
}

/// A picture to make: `n` cells from the corner with the least x and z, `size` units each.
#[derive(Clone, Debug)]
pub struct MapAsk {
    pub gen: WorldGen,
    /// Tells pictures of one world from those of the next.
    pub version: u64,
    pub corner: Vec2,
    pub size: f32,
    pub n: [usize; 2],
}

/// A picture made: cells row by row, x fastest.
pub struct MapCells {
    pub version: u64,
    pub corner: Vec2,
    pub size: f32,
    pub n: [usize; 2],
    pub cells: Vec<Cell>,
    /// Whether this is all that was asked for, and not a coarser one before it.
    pub fine: bool,
}

/// How many cells a side are one, in the coarse picture that comes first.
const COARSE: usize = 6;

pub fn make(ask: &MapAsk, turn: &Turn<MapCells>) {
    for by in [COARSE, 1] {
        let n = ask.n.map(|n| n.div_ceil(by));
        let size = ask.size * by as f32;
        let rows = turn.share(n[1], |z| {
            let at: Vec<Vec2> = (0..n[0]).map(|x| ask.corner + (Vec2::new(x as f32, z as f32) + 0.5) * size).collect();
            cells(&ask.gen, &at)
        });
        let Some(rows) = rows else { return };
        turn.give(MapCells { version: ask.version, corner: ask.corner, size, n, cells: rows.concat(), fine: by == 1 });
    }
}
