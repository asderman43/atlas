//! Chunks saved whole, as Minecraft does: every chunk the window has held
//! (and every chunk edited from afar) is written with all its samples, so
//! the world you explored stays as it was even if the generator changes.
//!
//! A chunk is a level-0 node's owned box: world samples from
//! `index · STRIDE + APRON`, `STRIDE`³ of them. Stored as two planes (the
//! densities, then the materials, which repeat far more than interleaved
//! samples do), and for a chunk holding edits a third, which samples are
//! edits (0/1), zlib-compressed. Chunks are grouped in **region files** of
//! [`REGION`]×[`REGION`] chunk columns, every height:
//!
//! ```text
//! <save>.regions/r.<rx>.<rz>.bvr:
//! "BVRG" version:u32 count:u32 (x:i32 y:i32 z:i32 offset:u64 length:u32 flags:u32)* blobs
//! ```
//!
//! `flags` bit 0: the chunk holds edits (version 1 had no flags). A region
//! file is rewritten whole (a temporary file renamed over it), keeping the
//! blobs of the chunks not written again.
//!
//! Loading reads the blobs into a [`ChunkStore`], compressed, and nothing
//! more: a saved chunk is decoded when something is built from it, and
//! then it is used as saved, in place of the generator (window, level-0
//! chunks, the cursor's patch). Coarse LOD blocks lay only the edited
//! samples over the generator, on their lattice, as they do this session's
//! edits: a saved sample's density ramp ends a unit from the surface, so
//! at a coarse step the whole chunk would put the surface mid-cell (and the
//! rest is the generator's own, unless it changed since, when far views
//! show the new generator there until they come near). A save writes a chunk without
//! new edits back as the blob it was loaded as.

use std::{
    collections::VecDeque,
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use bevy_math::prelude::*;
use bevy_platform::collections::{HashMap, HashSet};
use flate2::{read::ZlibDecoder, write::ZlibEncoder, Compression};

use super::{
    edits::EditStore,
    generator::WorldGen,
    terrain::{Terrain, STRIDE},
};
use atlas_voxel::{APRON, Sample};

const MAGIC: &[u8; 4] = b"BVRG";
const VERSION: u32 = 2;

/// Chunk columns per region side.
pub const REGION: i32 = 32;

/// Samples in a chunk.
const VOLUME: usize = STRIDE * STRIDE * STRIDE;

/// The chunk owning world sample `p`.
pub fn chunk_of(p: IVec3) -> IVec3 {
    super::lod::NodeKey::holding(p, 0).index
}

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

/// Compresses a chunk's samples.
pub fn encode(samples: &[Sample]) -> Vec<u8> {
    encode_edited(samples, None)
}

/// Compresses a chunk's samples, and which are edits if it holds any.
pub fn encode_edited(samples: &[Sample], edited: Option<&[bool]>) -> Vec<u8> {
    let mut planes = Vec::with_capacity(samples.len() * 3);
    planes.extend(samples.iter().map(|s| s.0 as u8));
    planes.extend(samples.iter().map(|s| (s.0 >> 8) as u8));
    if let Some(mask) = edited {
        planes.extend(mask.iter().map(|&e| e as u8));
    }
    let mut z = ZlibEncoder::new(Vec::new(), Compression::default());
    z.write_all(&planes).expect("writing to memory");
    z.finish().expect("writing to memory")
}

pub fn decode(bytes: &[u8]) -> Result<Vec<Sample>, String> {
    Ok(decode_edited(bytes)?.0)
}

/// A chunk's samples, and which are edits if it holds any.
pub fn decode_edited(bytes: &[u8]) -> Result<(Vec<Sample>, Option<Vec<bool>>), String> {
    let mut planes = Vec::with_capacity(VOLUME * 3);
    ZlibDecoder::new(bytes).read_to_end(&mut planes).map_err(|e| format!("chunk data: {e}"))?;
    if planes.len() != VOLUME * 2 && planes.len() != VOLUME * 3 {
        return Err(format!("chunk data: {} bytes, expected {} or {}", planes.len(), VOLUME * 2, VOLUME * 3));
    }
    let samples = (0..VOLUME).map(|i| Sample(planes[i] as u16 | (planes[VOLUME + i] as u16) << 8)).collect();
    let mask = (planes.len() == VOLUME * 3).then(|| planes[VOLUME * 2..].iter().map(|&e| e != 0).collect());
    Ok((samples, mask))
}

/// A decoded saved chunk.
pub struct Decoded {
    pub samples: Vec<Sample>,
    /// Which samples are edits (a chunk holding edits).
    pub edited: Option<Vec<bool>>,
}

/// A saved chunk as written: compressed, and whether it holds edits.
#[derive(Clone, Debug, PartialEq)]
pub struct Blob {
    pub bytes: Vec<u8>,
    pub edited: bool,
}

/// Decoded chunks kept at once ([`ChunkStore::samples`]): 432 KB each.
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

    /// The saved chunks owning samples in the box `lo..hi`.
    pub fn in_box(&self, lo: IVec3, hi: IVec3) -> Vec<IVec3> {
        if self.chunks.is_empty() {
            return Vec::new();
        }
        let (a, b) = (chunk_of(lo), chunk_of(hi - 1));
        let span = (b - a + 1).as_i64vec3();
        if span.x * span.y * span.z <= self.chunks.len() as i64 {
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
    /// world `origin + i·step` (X-major): at step 1 all its samples, coarser
    /// only its edits on that lattice, ramps rescaled to the step.
    pub fn lay_over(&self, c: IVec3, samples: &mut [Sample], origin: IVec3, dims: [usize; 3], step: i32) {
        let Some(saved) = self.samples(c) else { return };
        let base = c * STRIDE as i32 + APRON as i32;
        let n = STRIDE as i32;
        // Per axis, the block indices whose lattice points fall in the chunk.
        let range = |axis: usize| {
            let ceil = |a: i32| -(-a).div_euclid(step);
            let lo = ceil(base[axis] - origin[axis]).max(0);
            let hi = ceil(base[axis] + n - origin[axis]).min(dims[axis] as i32);
            lo..hi
        };
        let (rx, ry, rz) = (range(0), range(1), range(2));
        let (nx, ny) = (dims[0], dims[1]);
        for k in rz {
            let lz = origin.z + k * step - base.z;
            for j in ry.clone() {
                let ly = origin.y + j * step - base.y;
                for i in rx.clone() {
                    let lx = origin.x + i * step - base.x;
                    let at = (lx + n * (ly + n * lz)) as usize;
                    if step > 1 && !saved.edited.as_ref().is_some_and(|m| m[at]) {
                        continue;
                    }
                    samples[i as usize + nx * (j as usize + ny * k as usize)] = super::edits::at_step(saved.samples[at], step);
                }
            }
        }
    }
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

/// A save's region files.
pub struct Regions {
    pub dir: PathBuf,
}

fn region_of(chunk: IVec3) -> IVec2 {
    chunk.xz().div_euclid(IVec2::splat(REGION))
}

impl Regions {
    /// The regions beside save file `save` (`world.bvs` → `world.regions/`).
    pub fn beside(save: &Path) -> Regions {
        Regions { dir: save.with_extension("regions") }
    }

    fn file(&self, r: IVec2) -> PathBuf {
        self.dir.join(format!("r.{}.{}.bvr", r.x, r.y))
    }

    /// Every saved chunk, compressed, and whether it holds edits (`None`:
    /// a version-1 file, which didn't say).
    pub fn read_all(&self) -> Result<Vec<(IVec3, Vec<u8>, Option<bool>)>, String> {
        self.recover()?;
        let entries = match std::fs::read_dir(&self.dir) {
            Ok(entries) => entries,
            // Only a missing directory is an empty world: one that can't be
            // read is not to be saved over as if it were.
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(format!("{}: {e}", self.dir.display())),
        };
        let mut out = Vec::new();
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().is_some_and(|e| e == "bvr") {
                out.extend(read_region(&path)?);
            }
        }
        Ok(out)
    }

    /// Writes chunks into their region files, keeping the other chunks
    /// there (one a version-1 file left unflagged is taken to hold edits).
    /// With `wipe`, the save is a whole world: it is written beside the old
    /// one, which goes only once every file of the new one is there.
    pub fn write(&self, chunks: Vec<(IVec3, Arc<Blob>)>, wipe: bool) -> Result<(), String> {
        self.recover()?;
        if !wipe {
            return self.write_into(chunks);
        }
        let new = Regions { dir: self.beside_dir("new") };
        let at = |dir: &Path, e: std::io::Error| format!("{}: {e}", dir.display());
        if new.dir.exists() {
            std::fs::remove_dir_all(&new.dir).map_err(|e| at(&new.dir, e))?;
        }
        new.write_into(chunks)?;
        let old = self.beside_dir("old");
        if self.dir.exists() {
            if old.exists() {
                std::fs::remove_dir_all(&old).map_err(|e| at(&old, e))?;
            }
            std::fs::rename(&self.dir, &old).map_err(|e| at(&self.dir, e))?;
        }
        std::fs::rename(&new.dir, &self.dir).map_err(|e| {
            // The old world back in its place.
            let _ = std::fs::rename(&old, &self.dir);
            at(&self.dir, e)
        })?;
        // The save is in place: what is left of the old one does no harm.
        let _ = std::fs::remove_dir_all(&old);
        Ok(())
    }

    /// The directory's name with `.what` after it.
    fn beside_dir(&self, what: &str) -> PathBuf {
        let mut name = self.dir.clone().into_os_string();
        name.push(format!(".{what}"));
        name.into()
    }

    /// A save cut off between moving the old world aside and the new one in:
    /// the old one goes back.
    fn recover(&self) -> Result<(), String> {
        let old = self.beside_dir("old");
        if !self.dir.exists() && old.exists() {
            std::fs::rename(&old, &self.dir).map_err(|e| format!("{}: {e}", old.display()))?;
        }
        Ok(())
    }

    fn write_into(&self, chunks: Vec<(IVec3, Arc<Blob>)>) -> Result<(), String> {
        std::fs::create_dir_all(&self.dir).map_err(|e| format!("{}: {e}", self.dir.display()))?;
        let mut by_region: HashMap<IVec2, Vec<(IVec3, Arc<Blob>)>> = HashMap::default();
        for (c, blob) in chunks {
            by_region.entry(region_of(c)).or_default().push((c, blob));
        }
        for (r, new) in by_region {
            let path = self.file(r);
            let mut all: HashMap<IVec3, Arc<Blob>> = if path.exists() {
                read_region(&path)?.into_iter().map(|(c, bytes, edited)| (c, Arc::new(Blob { bytes, edited: edited.unwrap_or(true) }))).collect()
            } else {
                HashMap::default()
            };
            all.extend(new);
            write_region(&path, all)?;
        }
        Ok(())
    }
}

fn read_region(path: &Path) -> Result<Vec<(IVec3, Vec<u8>, Option<bool>)>, String> {
    let err = |e: String| format!("{}: {e}", path.display());
    let bytes = std::fs::read(path).map_err(|e| err(e.to_string()))?;
    let u32_at = |i: usize| bytes.get(i..i + 4).map(|b| u32::from_le_bytes(b.try_into().unwrap())).ok_or_else(|| err("cut short".into()));
    if bytes.get(0..4) != Some(MAGIC) {
        return Err(err("not a region file".into()));
    }
    let version = u32_at(4)?;
    if version != 1 && version != VERSION {
        return Err(err(format!("region version {version}, expected {VERSION}")));
    }
    let entry = if version == 1 { 24 } else { 28 };
    let count = u32_at(8)? as usize;
    // Garbage would ask for gigabytes.
    if count > (bytes.len() - 12) / entry {
        return Err(err("cut short".into()));
    }
    let mut out = Vec::with_capacity(count);
    for k in 0..count {
        let e = 12 + k * entry;
        let c = IVec3::new(u32_at(e)? as i32, u32_at(e + 4)? as i32, u32_at(e + 8)? as i32);
        let offset = u32_at(e + 12)? as usize | (u32_at(e + 16)? as usize) << 32;
        let len = u32_at(e + 20)? as usize;
        let edited = if version == 1 { None } else { Some(u32_at(e + 24)? & 1 != 0) };
        let blob = offset.checked_add(len).and_then(|end| bytes.get(offset..end)).ok_or_else(|| err("chunk past the end".into()))?;
        out.push((c, blob.to_vec(), edited));
    }
    Ok(out)
}

fn write_region(path: &Path, chunks: HashMap<IVec3, Arc<Blob>>) -> Result<(), String> {
    let mut chunks: Vec<(IVec3, Arc<Blob>)> = chunks.into_iter().collect();
    chunks.sort_unstable_by_key(|(c, _)| (c.y, c.z, c.x));
    let mut out = Vec::new();
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&VERSION.to_le_bytes());
    out.extend_from_slice(&(chunks.len() as u32).to_le_bytes());
    let mut offset = 12 + chunks.len() * 28;
    for (c, blob) in &chunks {
        for v in c.to_array() {
            out.extend_from_slice(&v.to_le_bytes());
        }
        out.extend_from_slice(&(offset as u64).to_le_bytes());
        out.extend_from_slice(&(blob.bytes.len() as u32).to_le_bytes());
        out.extend_from_slice(&(blob.edited as u32).to_le_bytes());
        offset += blob.bytes.len();
    }
    for (_, blob) in &chunks {
        out.extend_from_slice(&blob.bytes);
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, out).map_err(|e| format!("{}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, path).map_err(|e| format!("{}: {e}", path.display()))
}

/// Which chunks a save must hold, and which of them each slot already has
/// as they are now.
#[cfg_attr(feature = "ecs", derive(bevy_ecs::prelude::Resource))]
#[derive(Default, Debug)]
pub struct ChunkSaves {
    /// Every chunk the window has held.
    pub visited: HashSet<IVec3>,
    /// Per slot (index slot − 1): the chunks it holds as they are now, or
    /// `None` if this session hasn't saved or loaded it (it is then written
    /// whole).
    pub synced: Vec<Option<HashSet<IVec3>>>,
    /// Chunks compressed ahead of a save (as the window left them), not
    /// yet written: each with the edit stamp it was taken at
    /// ([`EditStore::stamp`]); one edited since is stale.
    ready: HashMap<IVec3, (u64, Arc<Blob>)>,
    /// `ready`'s chunks oldest first, to drop past [`READY_BYTES`] (stale
    /// entries are skipped).
    ready_order: VecDeque<(IVec3, u64)>,
    ready_bytes: usize,
    /// Counts loads: compressions begun in another world are dropped.
    pub world: u64,
}

/// At most this much compressed ahead of a save (about 14 000 chunks);
/// past it the oldest are dropped, and the save compresses them again.
pub const READY_BYTES: usize = 256 << 20;

impl ChunkSaves {
    pub fn new(slots: usize) -> Self {
        ChunkSaves { synced: vec![None; slots], ..Default::default() }
    }

    /// Bytes of chunks compressed ahead and kept (at most [`READY_BYTES`]).
    pub fn ready_bytes(&self) -> usize {
        self.ready_bytes
    }

    /// Chunk `c` compressed as it is now, if it was compressed ahead.
    pub fn ready(&self, c: IVec3, edits: &EditStore) -> Option<Arc<Blob>> {
        self.ready.get(&c).filter(|(stamp, _)| !edits.edited_since(c, *stamp)).map(|(_, b)| b.clone())
    }

    /// Keeps chunks compressed at edit stamp `stamp` in world `world`.
    pub fn keep_ready(&mut self, world: u64, stamp: u64, blobs: Vec<(IVec3, Arc<Blob>)>) {
        if world != self.world {
            return;
        }
        for (c, blob) in blobs {
            self.ready_bytes += blob.bytes.len();
            if let Some((_, old)) = self.ready.insert(c, (stamp, blob)) {
                self.ready_bytes -= old.bytes.len();
            }
            self.ready_order.push_back((c, stamp));
        }
        while self.ready_bytes > READY_BYTES {
            let Some((c, stamp)) = self.ready_order.pop_front() else { break };
            if self.ready.get(&c).is_some_and(|(s, _)| *s == stamp) {
                self.forget(c);
            }
        }
    }

    /// Chunks written: no longer kept ready.
    pub fn written(&mut self, chunks: &[IVec3]) {
        for &c in chunks {
            self.forget(c);
        }
        if self.ready.is_empty() {
            self.ready_order.clear();
        }
    }

    fn forget(&mut self, c: IVec3) {
        if let Some((_, b)) = self.ready.remove(&c) {
            self.ready_bytes -= b.bytes.len();
        }
    }

    /// Another world was loaded: nothing compressed so far is its.
    pub fn new_world(&mut self) {
        self.world += 1;
        self.ready.clear();
        self.ready_order.clear();
        self.ready_bytes = 0;
    }

    /// Chunks were edited: no slot holds them as they are now.
    pub fn edited(&mut self, chunks: impl IntoIterator<Item = IVec3>) {
        for c in chunks {
            for s in self.synced.iter_mut().flatten() {
                s.remove(&c);
            }
        }
    }

    /// What saving to `slot` must write, and whether it starts over.
    pub fn to_write(&self, slot: usize, edited: impl IntoIterator<Item = IVec3>) -> (Vec<IVec3>, bool) {
        let mut all: HashSet<IVec3> = self.visited.clone();
        all.extend(edited);
        match &self.synced[slot] {
            Some(have) => (all.difference(have).copied().collect(), false),
            None => (all.into_iter().collect(), true),
        }
    }
}

#[cfg(test)]
mod tests;
