//! Edits anywhere in the world, kept over the generator.
//!
//! The dense window is only a cache: the generator, the loaded save's
//! chunks over it ([`ChunkStore`], whole, as saved), and this session's
//! edits over those. Every sample an edit touches is recorded here, in
//! world coordinates, in 16³ bricks of optional samples (`None`: what lies
//! under). When the window moves on, what was dug stays dug: level-0 chunks
//! anywhere lay the store over the generator, and a window coming back
//! regenerates with it.

use std::sync::Arc;

use bevy_math::prelude::*;
use bevy_platform::collections::HashMap;

use super::{regions::ChunkStore, terrain::{Terrain, STRIDE}};
use atlas_voxel::{density_from_distance, Sample, APRON, CROSSING, RAMP, S_MAX};

/// Brick edge, in samples.
pub const BRICK: i32 = 16;
const VOLUME: usize = (BRICK * BRICK * BRICK) as usize;

type Brick = Arc<Vec<Option<Sample>>>;

fn split(p: IVec3) -> (IVec3, usize) {
    let b = p.div_euclid(IVec3::splat(BRICK));
    let l = p - b * BRICK;
    (b, (l.x + BRICK * (l.y + BRICK * l.z)) as usize)
}

/// Every edited sample in the world.
#[cfg_attr(feature = "ecs", derive(bevy_ecs::prelude::Resource))]
#[derive(Clone, Default, Debug)]
pub struct EditStore {
    bricks: HashMap<IVec3, Brick>,
    /// The loaded save's chunks, under the bricks.
    saved: Arc<ChunkStore>,
    /// Chunks edited since [`Self::take_changed`] last asked (for the
    /// chunk saves: `regions.rs`).
    changed: bevy_platform::collections::HashSet<IVec3>,
    /// Counts [`Self::set`] calls: a chunk compressed when the count was
    /// `n` is still as compressed unless it was edited after (`last`).
    stamp: u64,
    /// Per chunk, the stamp of its latest edit.
    last: HashMap<IVec3, u64>,
}

impl EditStore {
    /// A store over a loaded save's chunks, with no edits yet.
    pub fn with_saved(saved: ChunkStore) -> Self {
        EditStore { saved: Arc::new(saved), ..Default::default() }
    }

    /// The loaded save's chunks.
    pub fn saved(&self) -> &ChunkStore {
        &self.saved
    }

    pub fn get(&self, p: IVec3) -> Option<Sample> {
        let (b, i) = split(p);
        self.bricks.get(&b).and_then(|brick| brick[i])
    }

    pub fn set(&mut self, p: IVec3, s: Sample) {
        let (b, i) = split(p);
        let brick = self.bricks.entry(b).or_insert_with(|| Arc::new(vec![None; VOLUME]));
        Arc::make_mut(brick)[i] = Some(s);
        let c = super::regions::chunk_of(p);
        self.changed.insert(c);
        self.stamp += 1;
        self.last.insert(c, self.stamp);
    }

    /// Whether chunk `c` was edited since [`Self::take_changed`] last asked.
    pub fn changed(&self, c: IVec3) -> bool {
        self.changed.contains(&c)
    }

    /// The edit count so far: see [`Self::edited_since`].
    pub fn stamp(&self) -> u64 {
        self.stamp
    }

    /// Whether chunk `c` was edited after [`Self::stamp`] was `stamp`.
    pub fn edited_since(&self, c: IVec3, stamp: u64) -> bool {
        self.last.get(&c).is_some_and(|&s| s > stamp)
    }

    /// The chunks edited since the last call.
    pub fn take_changed(&mut self) -> bevy_platform::collections::HashSet<IVec3> {
        std::mem::take(&mut self.changed)
    }

    /// Every chunk holding an edit made this session.
    pub fn chunks(&self) -> bevy_platform::collections::HashSet<IVec3> {
        let mut out = bevy_platform::collections::HashSet::default();
        for b in self.bricks.keys() {
            let (lo, hi) = (super::regions::chunk_of(*b * BRICK), super::regions::chunk_of(*b * BRICK + BRICK - 1));
            for z in lo.z..=hi.z {
                for y in lo.y..=hi.y {
                    for x in lo.x..=hi.x {
                        out.insert(IVec3::new(x, y, z));
                    }
                }
            }
        }
        out
    }

    /// Which of chunk `c`'s samples (`x + STRIDE (y + STRIDE z)`) are
    /// edits: the saved chunk's and this session's.
    pub fn edited_in(&self, c: IVec3) -> Vec<bool> {
        let n = STRIDE as i32;
        let mut mask = self.saved.samples(c).and_then(|d| d.edited.clone()).unwrap_or_else(|| vec![false; STRIDE * STRIDE * STRIDE]);
        let base = c * n + APRON as i32;
        for (b, brick) in self.bricks_in(base, base + n) {
            for (i, s) in brick.iter().enumerate() {
                if s.is_none() {
                    continue;
                }
                let i = i as i32;
                let l = b * BRICK + IVec3::new(i % BRICK, i / BRICK % BRICK, i / (BRICK * BRICK)) - base;
                if l.cmpge(IVec3::ZERO).all() && l.cmplt(IVec3::splat(n)).all() {
                    mask[(l.x + n * (l.y + n * l.z)) as usize] = true;
                }
            }
        }
        mask
    }

    /// Records the window's samples over `min..=max` (window-local) as edits.
    pub fn record(&mut self, terrain: &Terrain, min: IVec3, max: IVec3) {
        let o = terrain.origin();
        for z in min.z..=max.z {
            for y in min.y..=max.y {
                for x in min.x..=max.x {
                    self.set(o + IVec3::new(x, y, z), terrain.get(x as usize, y as usize, z as usize));
                }
            }
        }
    }

    /// Lays the saved chunks and every edit inside the window over it.
    pub fn apply(&self, terrain: &mut Terrain) {
        let o = terrain.origin();
        let dims = IVec3::from_array(terrain.dims().map(|d| d as i32));
        let size = terrain.dims();
        for c in self.saved.in_box(o, o + dims) {
            self.saved.lay_over(c, terrain.samples_mut(), o, size, 1);
        }
        for (b, brick) in self.bricks_in(o, o + dims) {
            for (i, s) in brick.iter().enumerate() {
                let Some(s) = s else { continue };
                let i = i as i32;
                let l = b * BRICK + IVec3::new(i % BRICK, i / BRICK % BRICK, i / (BRICK * BRICK)) - o;
                if l.cmpge(IVec3::ZERO).all() && l.cmplt(dims).all() {
                    terrain.set(l.x as usize, l.y as usize, l.z as usize, *s);
                }
            }
        }
    }

    /// The bricks and saved chunks meeting the box `lo..hi` (world
    /// samples), cheap to clone.
    pub fn overlay(&self, lo: IVec3, hi: IVec3) -> Overlay {
        let chunks: Vec<(IVec3, bool)> = self.saved.in_box(lo, hi).into_iter().map(|c| (c, self.saved.edited(c))).collect();
        Overlay {
            bricks: self.bricks_in(lo, hi).map(|(b, brick)| (b, brick.clone())).collect(),
            saved: (!chunks.is_empty()).then(|| self.saved.clone()),
            chunks,
        }
    }

    /// Whether any edit lies in the box `lo..hi`: this session's (whole
    /// bricks) or a saved chunk holding edits.
    pub fn any_in(&self, lo: IVec3, hi: IVec3) -> bool {
        self.bricks_in(lo, hi).next().is_some() || self.saved.in_box(lo, hi).into_iter().any(|c| self.saved.edited(c))
    }

    /// The world boxes (`lo..hi`) of the edits meeting the box `lo..hi`:
    /// this session's bricks and the saved chunks holding edits.
    pub fn edited_boxes(&self, lo: IVec3, hi: IVec3) -> Vec<(IVec3, IVec3)> {
        let bricks = self.bricks_in(lo, hi).map(|(b, _)| (b * BRICK, b * BRICK + BRICK));
        let chunks = self.saved.in_box(lo, hi).into_iter().filter(|c| self.saved.edited(*c)).map(|c| {
            let key = super::lod::NodeKey { level: 0, index: c };
            (key.min(), key.max())
        });
        bricks.chain(chunks).collect()
    }

    fn bricks_in(&self, lo: IVec3, hi: IVec3) -> impl Iterator<Item = (IVec3, &Brick)> {
        let blo = lo.div_euclid(IVec3::splat(BRICK));
        let bhi = (hi - 1).div_euclid(IVec3::splat(BRICK));
        // Few bricks exist: walk them, not the box.
        self.bricks.iter().filter(move |(b, _)| b.cmpge(blo).all() && b.cmple(bhi).all()).map(|(b, brick)| (*b, brick))
    }

    pub fn brick_count(&self) -> usize {
        self.bricks.len()
    }

    /// Every edited sample: world position and sample.
    pub fn samples(&self) -> impl Iterator<Item = (IVec3, Sample)> + '_ {
        self.bricks.iter().flat_map(|(b, brick)| {
            brick.iter().enumerate().filter_map(move |(i, s)| {
                let i = i as i32;
                s.map(|s| (*b * BRICK + IVec3::new(i % BRICK, i / BRICK % BRICK, i / (BRICK * BRICK)), s))
            })
        })
    }
}

/// A step-1 sample as a block at `step` sees it: its density ramp rescaled
/// as the generator's are. Clamped ends mean "at least this far": they stay.
pub(crate) fn at_step(s: Sample, step: i32) -> Sample {
    if step == 1 || s.density() == 0 || s.density() == S_MAX {
        s
    } else {
        let d = (s.density() as f32 - CROSSING) / RAMP;
        s.with_density(density_from_distance(d / step as f32))
    }
}

/// Some of the store's bricks and saved chunks, for a chunk built off the
/// main thread.
#[derive(Clone, Debug, Default)]
pub struct Overlay {
    bricks: Vec<(IVec3, Brick)>,
    /// The saved chunks meeting the block, and whether each holds edits.
    chunks: Vec<(IVec3, bool)>,
    saved: Option<Arc<ChunkStore>>,
}

impl Overlay {
    /// No edits here: no bricks, no saved chunk holding edits (saved
    /// chunks without are the generator's, so a block's shortcuts for
    /// empty sky and solid rock still hold).
    pub fn is_empty(&self) -> bool {
        self.bricks.is_empty() && !self.chunks.iter().any(|c| c.1)
    }

    /// Whether edits lie in the box `lo..hi` itself (whole bricks, and saved
    /// chunks holding edits), not only in the samples round it.
    pub fn edits_in(&self, lo: IVec3, hi: IVec3) -> bool {
        let meets = |a: IVec3, b: IVec3| a.cmplt(hi).all() && b.cmpgt(lo).all();
        self.bricks.iter().any(|(b, _)| meets(*b * BRICK, *b * BRICK + BRICK))
            || self.chunks.iter().filter(|c| c.1).any(|(c, _)| {
                let key = super::lod::NodeKey { level: 0, index: *c };
                meets(key.min(), key.max())
            })
    }
    /// Whether [`lay_over_step`](Self::lay_over_step) at `step` writes
    /// anything: level 0 takes every saved chunk, coarser blocks only those
    /// holding edits.
    pub fn lays(&self, step: i32) -> bool {
        !self.bricks.is_empty() || self.chunks.iter().any(|c| step == 1 || c.1)
    }

    /// Writes the edits into a block of `n³` samples whose sample `i` sits
    /// at world `origin + i` (level 0: step 1), X-major.
    pub fn lay_over(&self, samples: &mut [Sample], origin: IVec3, n: usize) {
        self.lay_over_step(samples, origin, n, 1);
    }

    /// The same for a coarse block, sample `i` at world `origin + i·step`:
    /// the edits on that lattice, point-sampled, their density ramps
    /// rescaled to the block's step as the generator's are
    /// (`density_from_distance(distance / step)`). Edits smaller than a
    /// step may fall between its samples and vanish, as detail does there.
    /// Saved chunks go first (at level 0 all of them, coarser only those
    /// holding edits), this session's edits over them.
    pub fn lay_over_step(&self, samples: &mut [Sample], origin: IVec3, n: usize, step: i32) {
        self.lay_over_block(samples, origin, [n; 3], step);
    }

    /// The same for a block of `dims` samples (X-major), not a cube.
    pub fn lay_over_block(&self, samples: &mut [Sample], origin: IVec3, dims: [usize; 3], step: i32) {
        if let Some(saved) = &self.saved {
            for &(c, edited) in &self.chunks {
                if step == 1 || edited {
                    saved.lay_over(c, samples, origin, dims, step);
                }
            }
        }
        let n = IVec3::new(dims[0] as i32, dims[1] as i32, dims[2] as i32);
        for (b, brick) in &self.bricks {
            for (i, s) in brick.iter().enumerate() {
                let Some(s) = s else { continue };
                let i = i as i32;
                let w = *b * BRICK + IVec3::new(i % BRICK, i / BRICK % BRICK, i / (BRICK * BRICK)) - origin;
                if w.rem_euclid(IVec3::splat(step)) != IVec3::ZERO {
                    continue;
                }
                let l = w / step;
                if l.cmpge(IVec3::ZERO).all() && l.cmplt(n).all() {
                    samples[(l.x + n.x * (l.y + n.y * l.z)) as usize] = at_step(*s, step);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use atlas_voxel::Material;

    /// A chunk reads samples past its own: an edit there is in its overlay,
    /// but not in it.
    #[test]
    fn a_neighbours_edits_are_not_a_chunks_own() {
        let key = |x| super::super::lod::NodeKey { level: 0, index: IVec3::new(x, 0, 0) };
        // In the last brick that lies wholly in chunk 0's neighbour.
        let mut store = EditStore::default();
        store.set(IVec3::new(64, 20, 20), Sample::new(0, Material::Air));
        let overlay = |k: super::super::lod::NodeKey| store.overlay(k.sample_origin(), k.sample_origin() + 70);
        assert!(!overlay(key(0)).is_empty() && !overlay(key(0)).edits_in(key(0).min(), key(0).max()));
        assert!(overlay(key(1)).edits_in(key(1).min(), key(1).max()));
    }
    #[test]
    fn edits_land_where_they_were_made() {
        let mut store = EditStore::default();
        let s = Sample::new(200, Material::Stone);
        for p in [IVec3::new(-1, 0, -17), IVec3::new(70, 16, 91), IVec3::new(400, 3, -900)] {
            assert_eq!(store.get(p), None);
            store.set(p, s);
            assert_eq!(store.get(p), Some(s));
        }
        assert_eq!(store.samples().count(), 3);

        // A window at an offset picks up only its own.
        let mut terrain = Terrain::new_at(UVec3::new(1, 1, 1), IVec3::new(1, 0, 1));
        store.apply(&mut terrain);
        let o = terrain.origin();
        // The others are outside it: nothing else changed.
        assert_eq!(terrain.samples().iter().filter(|x| **x == s).count(), 1);
        let l = IVec3::new(70, 16, 91) - o;
        assert_eq!(terrain.get(l.x as usize, l.y as usize, l.z as usize), s);

        // A block laid over by an overlay.
        let mut block = vec![Sample::AIR; 64 * 64 * 64];
        let at = IVec3::new(60, 0, 60);
        store.overlay(at, at + 64).lay_over(&mut block, at, 64);
        assert_eq!(block[10 + 64 * (16 + 64 * 31)], s);
        assert_eq!(block.iter().filter(|x| **x == s).count(), 1);
    }

    #[test]
    fn coarse_blocks_see_edits_on_their_lattice() {
        let mut store = EditStore::default();
        let air = Sample::new(0, Material::Stone);
        let ramp = Sample::new(density_from_distance(1.0), Material::Stone);
        store.set(IVec3::new(8, 4, 12), air);
        store.set(IVec3::new(10, 4, 12), ramp);
        store.set(IVec3::new(9, 4, 12), air); // off the step-2 lattice
        let (n, step, origin) = (16, 2, IVec3::new(-4, 0, 0));
        let mut block = vec![Sample::new(255, Material::Grass); n * n * n];
        store.overlay(origin, origin + 64).lay_over_step(&mut block, origin, n, step);
        let at = |x: usize, y: usize, z: usize| block[x + n * (y + n * z)];
        assert_eq!(at(6, 2, 6), air);
        // A ramp a sample in, at step 2, is half a sample in.
        assert_eq!(at(7, 2, 6).density(), density_from_distance(0.5));
        assert_eq!(block.iter().filter(|s| s.material() == Material::Stone).count(), 2);
    }
}
