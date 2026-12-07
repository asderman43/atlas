//! Chunks saved whole, as Minecraft does: every chunk the window has held
//! (and every chunk edited from afar) is written with all its samples, so
//! the world you explored stays as it was even if the generator changes.
//!
//! A chunk is a level-0 node's owned box: world samples from
//! `index · STRIDE + APRON`, `STRIDE`³ of them. Stored as two planes (the
//! densities, then the materials, which repeat far more than interleaved
//! samples do), zlib-compressed. Chunks are grouped in **region files** of
//! [`REGION`]×[`REGION`] chunk columns, every height:
//!
//! ```text
//! <save>.regions/r.<rx>.<rz>.bvr:
//! "BVRG" version:u32 count:u32 (x:i32 y:i32 z:i32 offset:u64 length:u32)* blobs
//! ```
//!
//! A region file is rewritten whole (a temporary file renamed over it),
//! keeping the blobs of the chunks not written again. In memory the world
//! stays the generator plus the [`EditStore`]: loading compares each saved
//! chunk with the generator and records where they differ.

use std::{
    io::{Read, Write},
    path::{Path, PathBuf},
};

use bevy::{
    platform::collections::{HashMap, HashSet},
    prelude::*,
};
use flate2::{read::ZlibDecoder, write::ZlibEncoder, Compression};

use super::{
    edits::EditStore,
    generator::WorldGen,
    terrain::{Terrain, STRIDE},
};
use crate::voxel_terrain::isosurface::{flying_edges::APRON, Sample};

const MAGIC: &[u8; 4] = b"BVRG";
const VERSION: u32 = 1;

/// Chunk columns per region side.
pub const REGION: i32 = 32;

/// Samples in a chunk.
const VOLUME: usize = STRIDE * STRIDE * STRIDE;

/// The chunk owning world sample `p`.
pub fn chunk_of(p: IVec3) -> IVec3 {
    (p - APRON as i32).div_euclid(IVec3::splat(STRIDE as i32))
}

/// A chunk's samples (`x + STRIDE (y + STRIDE z)`, from its first owned
/// sample): the generator with the edits over it.
pub fn chunk_samples(gen: &WorldGen, edits: &EditStore, chunk: IVec3) -> Vec<Sample> {
    let mut t = Terrain::new_at(UVec3::ONE, chunk);
    gen.generate(&mut t);
    edits.apply(&mut t);
    owned(&t)
}

/// The owned samples of a one-chunk window (or of chunk `c` of a window).
pub fn owned_of(t: &Terrain, c: UVec3) -> Vec<Sample> {
    let o = (c * STRIDE as u32).as_ivec3() + APRON as i32;
    let mut out = Vec::with_capacity(VOLUME);
    for z in 0..STRIDE as i32 {
        for y in 0..STRIDE as i32 {
            for x in 0..STRIDE as i32 {
                let p = o + IVec3::new(x, y, z);
                out.push(t.get(p.x as usize, p.y as usize, p.z as usize));
            }
        }
    }
    out
}

fn owned(t: &Terrain) -> Vec<Sample> {
    owned_of(t, UVec3::ZERO)
}

/// Compresses a chunk's samples.
pub fn encode(samples: &[Sample]) -> Vec<u8> {
    let mut planes = Vec::with_capacity(samples.len() * 2);
    planes.extend(samples.iter().map(|s| s.0 as u8));
    planes.extend(samples.iter().map(|s| (s.0 >> 8) as u8));
    let mut z = ZlibEncoder::new(Vec::new(), Compression::default());
    z.write_all(&planes).expect("writing to memory");
    z.finish().expect("writing to memory")
}

pub fn decode(bytes: &[u8]) -> Result<Vec<Sample>, String> {
    let mut planes = Vec::with_capacity(VOLUME * 2);
    ZlibDecoder::new(bytes).read_to_end(&mut planes).map_err(|e| format!("chunk data: {e}"))?;
    if planes.len() != VOLUME * 2 {
        return Err(format!("chunk data: {} bytes, expected {}", planes.len(), VOLUME * 2));
    }
    Ok((0..VOLUME).map(|i| Sample(planes[i] as u16 | (planes[VOLUME + i] as u16) << 8)).collect())
}

/// Records where a saved chunk differs from the generator as edits.
pub fn lay_over(gen: &WorldGen, chunk: IVec3, saved: &[Sample], edits: &mut EditStore) {
    let generated = chunk_samples(gen, &EditStore::default(), chunk);
    let o = chunk * STRIDE as i32 + APRON as i32;
    for (i, (&s, &g)) in saved.iter().zip(&generated).enumerate() {
        if s != g {
            let i = i as i32;
            let n = STRIDE as i32;
            edits.set(o + IVec3::new(i % n, i / n % n, i / (n * n)), s);
        }
    }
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

    /// Every saved chunk, compressed.
    pub fn read_all(&self) -> Result<Vec<(IVec3, Vec<u8>)>, String> {
        let Ok(entries) = std::fs::read_dir(&self.dir) else { return Ok(Vec::new()) };
        let mut out = Vec::new();
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().is_some_and(|e| e == "bvr") {
                out.extend(read_region(&path)?);
            }
        }
        Ok(out)
    }

    /// Writes chunks (compressed) into their region files, keeping the
    /// other chunks there. With `wipe`, the regions are emptied first: the
    /// save is a whole world.
    pub fn write(&self, chunks: Vec<(IVec3, Vec<u8>)>, wipe: bool) -> Result<(), String> {
        if wipe && self.dir.exists() {
            std::fs::remove_dir_all(&self.dir).map_err(|e| format!("{}: {e}", self.dir.display()))?;
        }
        std::fs::create_dir_all(&self.dir).map_err(|e| format!("{}: {e}", self.dir.display()))?;
        let mut by_region: HashMap<IVec2, Vec<(IVec3, Vec<u8>)>> = HashMap::default();
        for (c, blob) in chunks {
            by_region.entry(region_of(c)).or_default().push((c, blob));
        }
        for (r, new) in by_region {
            let path = self.file(r);
            let mut all: HashMap<IVec3, Vec<u8>> = if path.exists() { read_region(&path)?.into_iter().collect() } else { HashMap::default() };
            all.extend(new);
            write_region(&path, all)?;
        }
        Ok(())
    }
}

fn read_region(path: &Path) -> Result<Vec<(IVec3, Vec<u8>)>, String> {
    let err = |e: String| format!("{}: {e}", path.display());
    let bytes = std::fs::read(path).map_err(|e| err(e.to_string()))?;
    let u32_at = |i: usize| bytes.get(i..i + 4).map(|b| u32::from_le_bytes(b.try_into().unwrap())).ok_or_else(|| err("cut short".into()));
    if bytes.get(0..4) != Some(MAGIC) {
        return Err(err("not a region file".into()));
    }
    if u32_at(4)? != VERSION {
        return Err(err(format!("region version {}, expected {VERSION}", u32_at(4)?)));
    }
    let count = u32_at(8)? as usize;
    let mut out = Vec::with_capacity(count);
    for k in 0..count {
        let e = 12 + k * 24;
        let c = IVec3::new(u32_at(e)? as i32, u32_at(e + 4)? as i32, u32_at(e + 8)? as i32);
        let offset = u32_at(e + 12)? as usize | (u32_at(e + 16)? as usize) << 32;
        let len = u32_at(e + 20)? as usize;
        let blob = bytes.get(offset..offset + len).ok_or_else(|| err("chunk past the end".into()))?;
        out.push((c, blob.to_vec()));
    }
    Ok(out)
}

fn write_region(path: &Path, chunks: HashMap<IVec3, Vec<u8>>) -> Result<(), String> {
    let mut chunks: Vec<(IVec3, Vec<u8>)> = chunks.into_iter().collect();
    chunks.sort_unstable_by_key(|(c, _)| (c.y, c.z, c.x));
    let mut out = Vec::new();
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&VERSION.to_le_bytes());
    out.extend_from_slice(&(chunks.len() as u32).to_le_bytes());
    let mut offset = 12 + chunks.len() * 24;
    for (c, blob) in &chunks {
        for v in c.to_array() {
            out.extend_from_slice(&v.to_le_bytes());
        }
        out.extend_from_slice(&(offset as u64).to_le_bytes());
        out.extend_from_slice(&(blob.len() as u32).to_le_bytes());
        offset += blob.len();
    }
    for (_, blob) in &chunks {
        out.extend_from_slice(blob);
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, out).map_err(|e| format!("{}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, path).map_err(|e| format!("{}: {e}", path.display()))
}

/// Which chunks a save must hold, and which of them each slot already has
/// as they are now.
#[derive(Resource, Default, Debug)]
pub struct ChunkSaves {
    /// Every chunk the window has held.
    pub visited: HashSet<IVec3>,
    /// Per slot (index slot − 1): the chunks it holds as they are now, or
    /// `None` if this session hasn't saved or loaded it (it is then written
    /// whole).
    pub synced: Vec<Option<HashSet<IVec3>>>,
}

impl ChunkSaves {
    pub fn new(slots: usize) -> Self {
        ChunkSaves { visited: HashSet::default(), synced: vec![None; slots] }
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
mod tests {
    use super::*;
    use crate::voxel_terrain::isosurface::{Material, S_MAX};

    #[test]
    fn chunks_round_trip_and_compress() {
        let gen = WorldGen::default();
        let c = IVec3::new(1, 0, 2);
        let samples = chunk_samples(&gen, &EditStore::default(), c);
        let blob = encode(&samples);
        assert_eq!(decode(&blob).unwrap(), samples);
        assert!(blob.len() < VOLUME * 2 / 8, "{} bytes", blob.len());
    }

    #[test]
    fn saved_chunks_come_back_as_edits() {
        let gen = WorldGen::default();
        let c = IVec3::new(0, 0, 0);
        let mut edits = EditStore::default();
        let p = c * STRIDE as i32 + APRON as i32 + IVec3::new(10, 30, 10);
        edits.set(p, Sample::new(S_MAX, Material::Sand));
        let saved = chunk_samples(&gen, &edits, c);
        let mut loaded = EditStore::default();
        lay_over(&gen, c, &saved, &mut loaded);
        assert_eq!(loaded.samples().collect::<Vec<_>>(), vec![(p, Sample::new(S_MAX, Material::Sand))]);
        assert_eq!(chunk_of(p), c);
    }

    #[test]
    fn region_files_keep_other_chunks() {
        let dir = std::env::temp_dir().join(format!("bevy-verse-regions-{}", std::process::id()));
        let regions = Regions { dir: dir.clone() };
        let a = (IVec3::new(0, 0, 0), vec![1, 2, 3]);
        let b = (IVec3::new(1, -1, 0), vec![4, 5]);
        let far = (IVec3::new(40, 0, -3), vec![6]);
        regions.write(vec![a.clone(), far.clone()], true).unwrap();
        regions.write(vec![b.clone(), (a.0, vec![9])], false).unwrap();
        let mut all = regions.read_all().unwrap();
        all.sort_by_key(|(c, _)| (c.x, c.y, c.z));
        assert_eq!(all, vec![(a.0, vec![9]), b, far]);
        regions.write(vec![(a.0, vec![7])], true).unwrap();
        assert_eq!(regions.read_all().unwrap(), vec![(a.0, vec![7])]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn slots_write_what_changed() {
        let mut saves = ChunkSaves::new(2);
        saves.visited.extend([IVec3::ZERO, IVec3::X]);
        let (all, wipe) = saves.to_write(0, []);
        assert!(wipe && all.len() == 2);
        saves.synced[0] = Some(all.into_iter().collect());
        assert_eq!(saves.to_write(0, []).0.len(), 0);
        saves.edited([IVec3::X]);
        saves.visited.insert(IVec3::Z);
        let (mut next, wipe) = saves.to_write(0, []);
        next.sort_by_key(|c| (c.x, c.z));
        assert!(!wipe);
        assert_eq!(next, vec![IVec3::Z, IVec3::X]);
    }
}
