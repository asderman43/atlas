use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
};

use bevy_math::prelude::*;
use bevy_platform::collections::HashMap;

use atlas_voxel::Sample;

use crate::terrain::{CHUNK_UNITS, ORIGIN, STRIDE, VOXEL};
use super::{chunk_of, decode_edited, Blob};

/// A decoded saved chunk.
pub struct Decoded {
    pub samples: Vec<Sample>,
    /// Which samples are edits (a chunk holding edits).
    pub edited: Option<Vec<bool>>,
}

/// Decoded chunks kept at once ([`ChunkStore::samples`]): 81 KB each with its mask.
const DECODED: usize = 64;

/// A loaded save's chunks, compressed, decoded when a build reads them (the
/// last [`DECODED`] kept).
#[derive(Default)]
pub struct ChunkStore {
    chunks: HashMap<IVec3, Arc<Blob>>,
    decoded: Mutex<(HashMap<IVec3, Arc<Decoded>>, VecDeque<IVec3>)>,
}

impl std::fmt::Debug for ChunkStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "ChunkStore({} chunks)", self.chunks.len())
    }
}

impl ChunkStore {
    pub fn new(chunks: impl IntoIterator<Item = (IVec3, Blob)>) -> Self {
        ChunkStore { chunks: chunks.into_iter().map(|(c, b)| (c, Arc::new(b))).collect(), decoded: Default::default() }
    }

    pub fn len(&self) -> usize {
        self.chunks.len()
    }

    pub fn is_empty(&self) -> bool {
        self.chunks.is_empty()
    }

    pub fn get(&self, c: IVec3) -> Option<&Arc<Blob>> {
        self.chunks.get(&c)
    }

    pub fn keys(&self) -> impl Iterator<Item = IVec3> + '_ {
        self.chunks.keys().copied()
    }

    /// Whether saved chunk `c` holds edits.
    pub fn edited(&self, c: IVec3) -> bool {
        self.chunks.get(&c).is_some_and(|b| b.edited)
    }

    /// The saved chunks owning samples in the world box `lo..hi`.
    pub fn in_box(&self, lo: IVec3, hi: IVec3) -> Vec<IVec3> {
        if self.chunks.is_empty() {
            return Vec::new();
        }
        let (a, b) = (chunk_of(lo), chunk_of(hi - 1));
        let span = (b - a + 1).to_array().map(i64::from);
        if span.iter().product::<i64>() <= self.chunks.len() as i64 {
            let mut out = Vec::new();
            for z in a.z..=b.z {
                for y in a.y..=b.y {
                    for x in a.x..=b.x {
                        let c = IVec3::new(x, y, z);
                        if self.chunks.contains_key(&c) {
                            out.push(c);
                        }
                    }
                }
            }
            out
        } else {
            self.chunks.keys().copied().filter(|c| c.cmpge(a).all() && c.cmple(b).all()).collect()
        }
    }

    /// Saved chunk `c`, decoded (`None`: not saved, or its data is
    /// damaged, when the generator stands in).
    pub fn samples(&self, c: IVec3) -> Option<Arc<Decoded>> {
        let blob = self.chunks.get(&c)?;
        if let Some(s) = self.decoded.lock().unwrap().0.get(&c) {
            return Some(s.clone());
        }
        let (samples, edited) = decode_edited(&blob.bytes).ok()?;
        let samples = Arc::new(Decoded { samples, edited });
        let mut cache = self.decoded.lock().unwrap();
        if cache.0.insert(c, samples.clone()).is_none() {
            cache.1.push_back(c);
            if cache.1.len() > DECODED {
                let old = cache.1.pop_front().unwrap();
                cache.0.remove(&old);
            }
        }
        Some(samples)
    }

    /// Writes saved chunk `c` into a block of `dims` samples, sample `i` at
    /// world `origin + i·step` (X-major): at level 0 all its samples, coarser
    /// only its edits on that lattice, ramps rescaled to the step.
    pub fn lay_over(&self, c: IVec3, samples: &mut [Sample], origin: IVec3, dims: [usize; 3], step: i32) {
        let Some(saved) = self.samples(c) else { return };
        // The chunk's first sample, in the world.
        let base = c * CHUNK_UNITS + ORIGIN;
        let n = STRIDE as i32;
        // Per axis, the block indices whose lattice points fall in the chunk.
        let range = |axis: usize| {
            let ceil = |a: i32| -(-a).div_euclid(step);
            let lo = ceil(base[axis] - origin[axis]).max(0);
            let hi = ceil(base[axis] + CHUNK_UNITS - origin[axis]).min(dims[axis] as i32);
            lo..hi
        };
        let (rx, ry, rz) = (range(0), range(1), range(2));
        let (nx, ny) = (dims[0], dims[1]);
        for k in rz {
            let lz = (origin.z + k * step - base.z) / VOXEL;
            for j in ry.clone() {
                let ly = (origin.y + j * step - base.y) / VOXEL;
                for i in rx.clone() {
                    let lx = (origin.x + i * step - base.x) / VOXEL;
                    let at = (lx + n * (ly + n * lz)) as usize;
                    if step > VOXEL && !saved.edited.as_ref().is_some_and(|m| m[at]) {
                        continue;
                    }
                    samples[i as usize + nx * (j as usize + ny * k as usize)] = crate::edits::at_step(saved.samples[at], step);
                }
            }
        }
    }
}
