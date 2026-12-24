//! The chunks round the eye, of every level, found by place.

use bevy_math::prelude::*;

use atlas_voxel::APRON;
use atlas_world::{lod::{NodeKey, LEVELS}, terrain::STRIDE};

/// Chunks a side, of each level, round the eye. A chunk is drawn at a level only
/// within about four of its sizes, so this holds them all with room to move.
const SIDE: i32 = 16;
const NONE: u16 = u16::MAX;

/// A chunk found: its place in the list the grid was made from.
#[derive(Clone, Copy, Debug)]
pub struct Found {
    pub id: usize,
    pub level: u8,
    /// Its first owned sample, from the grid's corner.
    pub lo: Vec3,
    pub size: f32,
}

#[derive(Default)]
pub struct Grid {
    /// The first chunk of each level's grid.
    first: [IVec3; LEVELS as usize],
    ids: Vec<u16>,
    /// What lines are measured from, so that they keep their digits far from the world's
    /// middle.
    pub origin: IVec3,
}

impl Grid {
    pub fn new(keys: &[NodeKey], eye: Vec3) -> Grid {
        let at = eye.floor().as_ivec3();
        let first = std::array::from_fn(|l| NodeKey::holding(at, l as u8).index - SIDE / 2);
        let mut out = Grid { first, ids: vec![NONE; (SIDE * SIDE * SIDE) as usize * LEVELS as usize], origin: at };
        for (i, k) in keys.iter().enumerate() {
            if let Some(j) = out.slot(k.level, k.index) {
                out.ids[j] = i as u16;
            }
        }
        out
    }

    /// Whether the eye is still well inside.
    pub fn covers(&self, eye: Vec3) -> bool {
        !self.ids.is_empty() && (NodeKey::holding(eye.floor().as_ivec3(), 0).index - self.first[0] - SIDE / 2).abs().max_element() <= 2
    }

    fn slot(&self, level: u8, index: IVec3) -> Option<usize> {
        let l = index - self.first[level as usize];
        ((l.x | l.y | l.z) & !(SIDE - 1) == 0).then(|| (l.x + SIDE * (l.y + SIDE * (l.z + SIDE * level as i32))) as usize)
    }

    /// The chunk holding `p` (from [`Grid::origin`]); looked for first at `level`.
    pub fn find(&self, p: Vec3, level: u8) -> Option<Found> {
        let q = p.floor().as_ivec3() + self.origin - APRON as i32;
        // One division; every level's place is a shift away.
        let fine = q.div_euclid(IVec3::splat(STRIDE as i32));
        let at = |l: u8| {
            if l >= LEVELS {
                return None;
            }
            let index = fine >> l as i32;
            let id = self.ids[self.slot(l, index)?];
            let size = (STRIDE as i32) << l;
            (id != NONE).then(|| Found { id: id as usize, level: l, lo: (index * size + APRON as i32 - self.origin).as_vec3(), size: size as f32 })
        };
        at(level).or_else(|| at(level + 1)).or_else(|| (0..LEVELS).filter(|l| *l != level && *l != level + 1).find_map(at))
    }
}
