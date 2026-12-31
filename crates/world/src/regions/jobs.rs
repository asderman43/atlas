use std::sync::{Arc, Mutex};

use atlas_voxel::{APRON, Sample};
use bevy_math::prelude::*;

use super::{encode_edited, Blob, VOLUME};
use crate::{
    edits::EditStore,
    generator::WorldGen,
    terrain::{Terrain, STRIDE},
};

/// A chunk's samples (`x + STRIDE (y + STRIDE z)`, from its first owned
/// sample): the generator with the edits over it.
/// On the calling thread: callers run it for many chunks at once.
pub fn chunk_samples(gen: &WorldGen, edits: &EditStore, chunk: IVec3) -> Vec<Sample> {
    let mut t = Terrain::new_at(UVec3::ONE, chunk);
    gen.generate_on(&mut t, 1);
    edits.apply(&mut t);
    owned(&t)
}

/// The owned samples of a one-chunk window (or of chunk `c` of a window),
/// copied a row at a time.
pub fn owned_of(t: &Terrain, c: UVec3) -> Vec<Sample> {
    let o = c * STRIDE as u32 + APRON as u32;
    let all = t.samples();
    let mut out = Vec::with_capacity(VOLUME);
    for z in 0..STRIDE {
        for y in 0..STRIDE {
            let i = t.index(o.x as usize, o.y as usize + y, o.z as usize + z);
            out.extend_from_slice(&all[i..i + STRIDE]);
        }
    }
    out
}

fn owned(t: &Terrain) -> Vec<Sample> {
    owned_of(t, UVec3::ZERO)
}

/// Where a chunk being saved comes from.
pub enum ChunkSource {
    /// Already compressed (as loaded, or ahead of the save).
    Blob(Arc<Blob>),
    /// Its owned samples, copied out of the window.
    Samples(Vec<Sample>),
    /// Local chunk of the window given to [`encode_jobs`].
    Window(UVec3),
    /// The generator, with the saved chunk and the edits over it.
    Generate,
}

/// A chunk to compress: `edited` chunks carry the edit mask.
pub struct ChunkJob {
    pub chunk: IVec3,
    pub source: ChunkSource,
    pub edited: bool,
}

/// Compresses chunks on `threads` threads of their own. `edits` must be
/// the store as it was when the samples (and `window`) were taken.
pub fn encode_jobs(gen: &WorldGen, edits: &EditStore, window: Option<&Terrain>, jobs: Vec<ChunkJob>, threads: usize) -> Vec<(IVec3, Arc<Blob>)> {
    let jobs: Vec<Mutex<Option<ChunkJob>>> = jobs.into_iter().map(|j| Mutex::new(Some(j))).collect();
    let next = std::sync::atomic::AtomicUsize::new(0);
    let out = Mutex::new(Vec::with_capacity(jobs.len()));
    let work = || {
        let mut mine = Vec::new();
        loop {
            let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let Some(job) = jobs.get(i) else { break };
            let ChunkJob { chunk, source, edited } = job.lock().unwrap().take().expect("each job taken once");
            let blob = match source {
                ChunkSource::Blob(b) => b,
                ChunkSource::Samples(samples) => encode_chunk(edits, chunk, &samples, edited),
                ChunkSource::Window(local) => encode_chunk(edits, chunk, &owned_of(window.expect("a window for window chunks"), local), edited),
                ChunkSource::Generate => encode_chunk(edits, chunk, &chunk_samples(gen, edits, chunk), edited),
            };
            mine.push((chunk, blob));
        }
        out.lock().unwrap().extend(mine);
    };
    let threads = threads.clamp(1, jobs.len().max(1));
    std::thread::scope(|scope| {
        for _ in 1..threads {
            scope.spawn(work);
        }
        work();
    });
    out.into_inner().unwrap()
}

fn encode_chunk(edits: &EditStore, c: IVec3, samples: &[Sample], edited: bool) -> Arc<Blob> {
    let mask = edited.then(|| edits.edited_in(c));
    Arc::new(Blob { bytes: encode_edited(samples, mask.as_deref()), edited })
}
