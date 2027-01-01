//! Edits anywhere in the world, kept over the generator.
//!
//! The dense window is only a cache: the generator, the loaded save's
//! chunks over it ([`ChunkStore`], whole, as saved), and this session's
//! edits over those. Every sample an edit touches is recorded here, by its
//! world place (on the lattice of level-0 samples, [`VOXEL`] apart), in 16³
//! bricks of optional samples (`None`: what lies under). Inside, a sample is
//! numbered by its place over [`VOXEL`]. When the window moves on, what was dug stays dug: level-0 chunks
//! anywhere lay the store over the generator, and a window coming back
//! regenerates with it.

use std::sync::Arc;

use bevy_math::prelude::*;
use bevy_platform::collections::HashMap;

use super::{regions::ChunkStore, terrain::{Terrain, ORIGIN, STRIDE, VOXEL}};
use atlas_voxel::{density_from_distance, Sample, CROSSING, RAMP, S_MAX};

/// Brick edge, in samples.
pub const BRICK: i32 = 16;
const VOLUME: usize = (BRICK * BRICK * BRICK) as usize;

type Brick = Arc<Vec<Option<Sample>>>;

/// The number of chunk 0's first owned sample, on each axis.
const FIRST: i32 = ORIGIN / VOXEL;

/// The sample at world place `p`.
fn sample_at(p: IVec3) -> IVec3 {
    debug_assert!(p.rem_euclid(IVec3::splat(VOXEL)) == IVec3::ZERO, "{p} is between samples");
    p.div_euclid(IVec3::splat(VOXEL))
}

/// Where sample `i` of brick `b` is, as a sample number.
fn in_brick(b: IVec3, i: usize) -> IVec3 {
    let i = i as i32;
    b * BRICK + IVec3::new(i % BRICK, i / BRICK % BRICK, i / (BRICK * BRICK))
}

/// A sample's brick, and its index there.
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
    /// chunk saves: `regions/`).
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

    /// The edit at world place `p`.
    pub fn get(&self, p: IVec3) -> Option<Sample> {
        let (b, i) = split(sample_at(p));
        self.bricks.get(&b).and_then(|brick| brick[i])
    }

    /// Edits the sample at world place `p`.
    pub fn set(&mut self, p: IVec3, s: Sample) {
        let (b, i) = split(sample_at(p));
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
            let (lo, hi) = (super::regions::chunk_of(*b * BRICK * VOXEL), super::regions::chunk_of((*b * BRICK + BRICK - 1) * VOXEL));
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
        let base = c * n + FIRST;
        for (b, brick) in self.bricks_in(base * VOXEL, (base + n) * VOXEL) {
            for (i, s) in brick.iter().enumerate() {
                if s.is_none() {
                    continue;
                }
                let l = in_brick(b, i) - base;
                if l.cmpge(IVec3::ZERO).all() && l.cmplt(IVec3::splat(n)).all() {
                    mask[(l.x + n * (l.y + n * l.z)) as usize] = true;
                }
            }
        }
        mask
    }

    /// Records the window's samples over the sample box `min..=max`
    /// (window-local) as edits.
    pub fn record(&mut self, terrain: &Terrain, min: IVec3, max: IVec3) {
        for z in min.z..=max.z {
            for y in min.y..=max.y {
                for x in min.x..=max.x {
                    self.set(terrain.world_of(IVec3::new(x, y, z)), terrain.get(x as usize, y as usize, z as usize));
                }
            }
        }
    }

    /// Lays the saved chunks and every edit inside the window over it.
    pub fn apply(&self, terrain: &mut Terrain) {
        let o = terrain.origin();
        let dims = IVec3::from_array(terrain.dims().map(|d| d as i32));
        let size = terrain.dims();
        let end = o + dims * VOXEL;
        for c in self.saved.in_box(o, end) {
            self.saved.lay_over(c, terrain.samples_mut(), o, size, VOXEL);
        }
        let first = sample_at(o);
        for (b, brick) in self.bricks_in(o, end) {
            for (i, s) in brick.iter().enumerate() {
                let Some(s) = s else { continue };
                let l = in_brick(b, i) - first;
                if l.cmpge(IVec3::ZERO).all() && l.cmplt(dims).all() {
                    terrain.set(l.x as usize, l.y as usize, l.z as usize, *s);
                }
            }
        }
    }

    /// The bricks and saved chunks meeting the world box `lo..hi`, cheap to
    /// clone.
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
        let bricks = self.bricks_in(lo, hi).map(|(b, _)| (b * BRICK * VOXEL, (b * BRICK + BRICK) * VOXEL));
        let chunks = self.saved.in_box(lo, hi).into_iter().filter(|c| self.saved.edited(*c)).map(|c| {
            let key = super::lod::NodeKey { level: 0, index: c };
            (key.min(), key.max())
        });
        bricks.chain(chunks).collect()
    }

    /// The bricks holding a sample in the world box `lo..hi`.
    fn bricks_in(&self, lo: IVec3, hi: IVec3) -> impl Iterator<Item = (IVec3, &Brick)> {
        let blo = (lo + VOXEL - 1).div_euclid(IVec3::splat(VOXEL)).div_euclid(IVec3::splat(BRICK));
        let bhi = (hi - 1).div_euclid(IVec3::splat(VOXEL)).div_euclid(IVec3::splat(BRICK));
        // Few bricks exist: walk them, not the box.
        self.bricks.iter().filter(move |(b, _)| b.cmpge(blo).all() && b.cmple(bhi).all()).map(|(b, brick)| (*b, brick))
    }

    pub fn brick_count(&self) -> usize {
        self.bricks.len()
    }

    /// Every edited sample: world place and sample.
    pub fn samples(&self) -> impl Iterator<Item = (IVec3, Sample)> + '_ {
        self.bricks.iter().flat_map(|(b, brick)| {
            brick.iter().enumerate().filter_map(move |(i, s)| {
                s.map(|s| (in_brick(*b, i) * VOXEL, s))
            })
        })
    }
}

/// A level-0 sample as a block at `step` units sees it: its density ramp rescaled
/// as the generator's are. Clamped ends mean "at least this far": they stay.
pub(crate) fn at_step(s: Sample, step: i32) -> Sample {
    if step == VOXEL || s.density() == 0 || s.density() == S_MAX {
        s
    } else {
        let d = (s.density() as f32 - CROSSING) / RAMP;
        s.with_density(density_from_distance(d / (step / VOXEL) as f32))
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

    /// Whether [`lay_over_step`](Self::lay_over_step) at `step` writes
    /// anything: level 0 takes every saved chunk, coarser blocks only those
    /// holding edits.
    pub fn lays(&self, step: i32) -> bool {
        !self.bricks.is_empty() || self.chunks.iter().any(|c| step == VOXEL || c.1)
    }

    /// Writes the edits into a block of `n³` samples whose sample `i` sits
    /// at world `origin + i·VOXEL` (level 0), X-major.
    pub fn lay_over(&self, samples: &mut [Sample], origin: IVec3, n: usize) {
        self.lay_over_step(samples, origin, n, VOXEL);
    }

    /// The same for a coarse block, sample `i` at world `origin + i·step`:
    /// the edits on that lattice, point-sampled, their density ramps
    /// rescaled to the block's step as the generator's are
    /// (`density_from_distance(distance / step)`, `step` in units). Edits smaller than a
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
                if step == VOXEL || edited {
                    saved.lay_over(c, samples, origin, dims, step);
                }
            }
        }
        let n = IVec3::new(dims[0] as i32, dims[1] as i32, dims[2] as i32);
        for (b, brick) in &self.bricks {
            for (i, s) in brick.iter().enumerate() {
                let Some(s) = s else { continue };
                let w = in_brick(*b, i) * VOXEL - origin;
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
    use crate::{
        generator::WorldGen,
        lod::{node_buffer, BoundsCache, NodeKey},
        terrain::{brush, CHUNK, CHUNK_UNITS},
    };
    use atlas_voxel::Material;

    /// One edit, asked for at one world place, is there in the store, the window,
    /// a chunk built outside it and a coarser one.
    #[test]
    fn an_edit_lands_in_the_same_world_place_everywhere() {
        let gen = WorldGen::default();
        let mut terrain = Terrain::new(UVec3::new(2, 2, 2));
        gen.generate(&mut terrain);
        let mut store = EditStore::default();
        // A ball of stone in the sky, about a place on the level-1 lattice.
        let at = IVec3::splat(ORIGIN) + IVec3::new(92, 96, 92);
        let radius = 6.0;
        let (min, max) = brush(&mut terrain, at.as_vec3(), radius, false, Material::Stone, S_MAX as f32);
        store.record(&terrain, min, max);
        let s = store.get(at).expect("edited there");
        assert!(s.is_solid());
        assert_eq!(terrain.get_i(terrain.sample_of(at)), Some(s));
        assert_eq!(terrain.density_at(at.as_vec3()), s.density() as f32);
        // The top of the ball, from above.
        let hit = terrain.raycast(at.as_vec3() + Vec3::Y * 20.0, Vec3::NEG_Y, 30.0).expect("the ball");
        assert!((hit.y - at.y as f32 - radius).abs() < VOXEL as f32, "hit at {hit}");
        for level in 0..2 {
            let key = NodeKey::holding(at, level);
            let lo = key.sample_origin();
            let overlay = store.overlay(lo, lo + CHUNK as i32 * key.step());
            let buffer = node_buffer(key, &gen, &overlay, &BoundsCache::default()).expect("a surface");
            let l = ((at - lo) / key.step()).as_uvec3();
            assert_eq!(buffer.get(l.x as usize, l.y as usize, l.z as usize), at_step(s, key.step()), "level {level}");
        }
        // And back onto a fresh window.
        let mut again = Terrain::new(UVec3::new(2, 2, 2));
        gen.generate(&mut again);
        store.apply(&mut again);
        assert!(again.samples() == terrain.samples());
    }

    #[test]
    fn edits_land_where_they_were_made() {
        let mut store = EditStore::default();
        let s = Sample::new(200, Material::Stone);
        // In the window below.
        let inside = IVec3::new(1, 0, 1) * CHUNK_UNITS + ORIGIN + IVec3::new(8, 14, 29) * VOXEL;
        for p in [IVec3::new(-1, 0, -17) * VOXEL, inside, IVec3::new(400, 3, -900) * VOXEL] {
            assert_eq!(store.get(p), None);
            store.set(p, s);
            assert_eq!(store.get(p), Some(s));
        }
        assert_eq!(store.samples().count(), 3);

        // A window at an offset picks up only its own.
        let mut terrain = Terrain::new_at(UVec3::new(1, 1, 1), IVec3::new(1, 0, 1));
        store.apply(&mut terrain);
        // The others are outside it: nothing else changed.
        assert_eq!(terrain.samples().iter().filter(|x| **x == s).count(), 1);
        let l = terrain.sample_of(inside);
        assert_eq!(terrain.get(l.x as usize, l.y as usize, l.z as usize), s);

        // A block laid over by an overlay.
        let mut block = vec![Sample::AIR; CHUNK * CHUNK * CHUNK];
        let at = IVec3::new(1, 0, 1) * CHUNK_UNITS;
        store.overlay(at, at + CHUNK as i32 * VOXEL).lay_over(&mut block, at, CHUNK);
        let l = ((inside - at) / VOXEL).as_uvec3();
        assert_eq!(block[l.x as usize + CHUNK * (l.y as usize + CHUNK * l.z as usize)], s);
        assert_eq!(block.iter().filter(|x| **x == s).count(), 1);
    }

    #[test]
    fn coarse_blocks_see_edits_on_their_lattice() {
        let mut store = EditStore::default();
        let air = Sample::new(0, Material::Stone);
        let ramp = Sample::new(density_from_distance(1.0), Material::Stone);
        store.set(IVec3::new(8, 4, 12) * VOXEL, air);
        store.set(IVec3::new(10, 4, 12) * VOXEL, ramp);
        store.set(IVec3::new(9, 4, 12) * VOXEL, air); // off the coarse lattice
        let (n, step, origin) = (16, 2 * VOXEL, IVec3::new(-4, 0, 0) * VOXEL);
        let mut block = vec![Sample::new(255, Material::Grass); n * n * n];
        store.overlay(origin, origin + 64 * VOXEL).lay_over_step(&mut block, origin, n, step);
        let at = |x: usize, y: usize, z: usize| block[x + n * (y + n * z)];
        assert_eq!(at(6, 2, 6), air);
        // A ramp a sample in, at step 2, is half a sample in.
        assert_eq!(at(7, 2, 6).density(), density_from_distance(0.5));
        assert_eq!(block.iter().filter(|s| s.material() == Material::Stone).count(), 2);
    }
}
