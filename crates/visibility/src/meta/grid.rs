//! The chunks round the eye, of every level, found by place.

use bevy_math::prelude::*;
use bevy_platform::collections::HashMap;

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
    /// Those past their level's grid: the edit window's fine chunks, with the eye far over
    /// or away from it.
    away: HashMap<NodeKey, u16>,
    /// What lines are measured from, so that they keep their digits far from the world's
    /// middle.
    pub origin: IVec3,
}

impl Grid {
    pub fn new(keys: &[NodeKey], eye: Vec3) -> Grid {
        let at = eye.floor().as_ivec3();
        let first = std::array::from_fn(|l| NodeKey::holding(at, l as u8).index - SIDE / 2);
        let mut out = Grid { first, ids: vec![NONE; (SIDE * SIDE * SIDE) as usize * LEVELS as usize], away: HashMap::default(), origin: at };
        for (i, k) in keys.iter().enumerate() {
            if let Some(j) = out.slot(k.level, k.index) {
                out.ids[j] = i as u16;
            } else {
                out.away.insert(*k, i as u16);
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
            let id = match self.slot(l, index) {
                Some(j) => self.ids[j],
                None if self.away.is_empty() => return None,
                None => *self.away.get(&NodeKey { level: l, index })?,
            };
            let size = (STRIDE as i32) << l;
            (id != NONE).then(|| Found { id: id as usize, level: l, lo: (index * size + APRON as i32 - self.origin).as_vec3(), size: size as f32 })
        };
        at(level).or_else(|| at(level + 1)).or_else(|| (0..LEVELS).filter(|l| *l != level && *l != level + 1).find_map(at))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every chunk is found from inside it, near the eye or far from it, whatever level is
    /// tried first; and nothing where there is none.
    #[test]
    fn chunks_are_found_by_place() {
        let key = |level, x, y, z| NodeKey { level, index: IVec3::new(x, y, z) };
        let keys = [key(0, 1, 2, 3), key(0, -30, 0, 4), key(2, -2, 0, 1), key(5, 2, -1, 0)];
        let eye = Vec3::new(70.0, 1500.0, -20.0);
        let grid = Grid::new(&keys, eye);
        for (i, k) in keys.iter().enumerate() {
            for level in 0..LEVELS {
                let p = (k.min() + k.max()).as_vec3() * 0.5 - grid.origin.as_vec3();
                let f = grid.find(p, level).unwrap();
                assert_eq!((f.id, f.level, f.size), (i, k.level, k.size() as f32));
                assert!((f.lo + grid.origin.as_vec3()).distance(k.min().as_vec3()) < 0.01);
            }
        }
        assert!(grid.find(Vec3::ZERO, 0).is_none() && grid.covers(eye) && !grid.covers(Vec3::ZERO));
    }
}
