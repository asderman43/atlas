//! Saving and loading the world: where the window and camera are, and
//! what the chunks don't hold.
//!
//! The terrain is saved as whole chunks beside this file, every chunk the
//! window has held, compressed, in region files (`regions/`, as
//! Minecraft does). This file holds the rest. The format is little-endian
//! binary:
//!
//! ```text
//! "BVSV" version:u32 [chunk:u32 voxel:f32] seed:u32 chunks:3×u32 origin:3×i32 camera:6×f32
//! felled:u32   (x:i32 z:i32)*      felled trees' cells
//! torches:u32  (x:f32 y:f32 z:f32)*  torches' feet
//! time:f32     the time of day, 0..1 (unused: the day cycle was removed)
//! ```
//!
//! `chunk` and `voxel`, the sizes in `assets/world/chunks.yaml`, are there in version 15 only: that is
//! written where they aren't 64 and 1. Samples of other sizes can't be laid in this world
//! ([`other_sizes`]).
//!
//! Writes go to a temporary file renamed over the old one, so a crash mid
//! save never leaves a broken file.

use std::path::Path;

use bevy_math::{IVec2, IVec3, UVec3, Vec3};
use bevy_platform::collections::HashSet;

use atlas_voxel::size::{AS_EVER, CHUNK, VOXEL};

use super::{
    edits::EditStore,
    foliage::Felled,
    generator::WorldGen,
    regions::{chunk_samples, decode, encode_edited, Blob, ChunkStore, Regions},
};

/// Saved chunks with their edit marks. Version-1 region files had none: a
/// chunk of theirs holds edits where it differs from the generator, worked
/// out here once (on every core; the mask joins the blob), and the next
/// save writes them marked.
fn upgrade(gen: &WorldGen, read: Vec<(IVec3, Vec<u8>, Option<bool>)>) -> Result<Vec<(IVec3, Blob)>, String> {
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
    let per = read.len().div_ceil(threads).max(1);
    let parts: Vec<Result<Vec<(IVec3, Blob)>, String>> = std::thread::scope(|scope| {
        let handles: Vec<_> = read
            .chunks(per)
            .map(|part| {
                scope.spawn(move || {
                    part.iter()
                        .map(|(c, bytes, edited)| {
                            if let Some(edited) = edited {
                                return Ok((*c, Blob { bytes: bytes.clone(), edited: *edited }));
                            }
                            let saved = decode(bytes)?;
                            let mask: Vec<bool> = saved.iter().zip(chunk_samples(gen, &EditStore::default(), *c)).map(|(s, g)| *s != g).collect();
                            Ok((*c, if mask.contains(&true) {
                                Blob { bytes: encode_edited(&saved, Some(&mask)), edited: true }
                            } else {
                                Blob { bytes: bytes.clone(), edited: false }
                            }))
                        })
                        .collect()
                })
            })
            .collect();
        handles.into_iter().map(|h| h.join().expect("upgrading a chunk")).collect()
    });
    let mut out = Vec::with_capacity(read.len());
    for p in parts {
        out.extend(p?);
    }
    Ok(out)
}

const MAGIC: &[u8; 4] = b"BVSV";
/// Bump when the format or the generator changes: a save is laid over the
/// generator's world, so a new generator would put old edits in new hills.
const VERSION: u32 = 14;
/// The same, with the chunk and voxel size.
const VERSION_SIZED: u32 = 15;

/// Of the bytes of a save, why its samples can't be in this world: it was made with another chunk
/// or voxel size than the game is built with.
pub fn other_sizes(bytes: &[u8]) -> Option<String> {
    let mut r = Reader { bytes, at: 0 };
    if r.take(4).ok()? != MAGIC {
        return None;
    }
    let (chunk, voxel) = match r.u32().ok()? {
        VERSION => (64, 1.0),
        VERSION_SIZED => (r.u32().ok()?, r.f32().ok()?),
        _ => return None,
    };
    ((chunk, voxel) != (CHUNK as u32, VOXEL)).then(|| format!("made with chunk_size {chunk} and voxel_size {voxel}, and this game is built with {CHUNK} and {VOXEL} (assets/world/chunks.yaml)"))
}

#[derive(Clone, Debug, PartialEq)]
pub struct SaveGame {
    pub seed: u32,
    /// The window's size and its origin, in chunks.
    pub chunks: UVec3,
    pub origin: IVec3,
    /// Camera position and focus.
    pub camera: (Vec3, Vec3),
    /// Felled trees' cells ([`Felled`]), sorted.
    pub felled: Vec<IVec2>,
    /// Torches' feet, in world units.
    pub torches: Vec<Vec3>,
    /// The time of day.
    pub time: f32,
}

/// What a save puts back.
pub struct Loaded {
    pub edits: EditStore,
    /// The chunks saved beside it: the window had held them.
    pub chunks: HashSet<IVec3>,
    /// Some came from version-1 region files, without the mark of which
    /// hold edits (worked out on loading): write the save whole next time.
    pub upgraded: bool,
    pub felled: Felled,
    pub torches: Vec<Vec3>,
}

impl SaveGame {
    /// The world as it is.
    pub fn capture(gen: &WorldGen, chunks: UVec3, origin: IVec3, camera: (Vec3, Vec3), felled: &Felled, torches: &[Vec3], time: f32) -> Self {
        let mut felled: Vec<IVec2> = felled.0.iter().copied().collect();
        felled.sort_unstable_by_key(|c| (c.y, c.x));
        SaveGame { seed: gen.seed, chunks, origin, camera, felled, torches: torches.to_vec(), time }
    }

    /// The terrain (the chunks in `regions`, kept whole and compressed),
    /// checked against this world's seed and window.
    pub fn load(&self, gen: &WorldGen, chunks: UVec3, regions: &Regions) -> Result<Loaded, String> {
        if self.seed != gen.seed || self.chunks != chunks {
            return Err(format!(
                "save is for seed {} and window {}, this world is seed {} and window {}",
                self.seed, self.chunks, gen.seed, chunks
            ));
        }
        let read = regions.read_all()?;
        let upgraded = read.iter().any(|r| r.2.is_none());
        let blobs = upgrade(gen, read)?;
        let chunks: HashSet<IVec3> = blobs.iter().map(|b| b.0).collect();
        let edits = EditStore::with_saved(ChunkStore::new(blobs));
        let mut felled = Felled::default();
        for &c in &self.felled {
            felled.insert(c);
        }
        Ok(Loaded { edits, chunks, felled, torches: self.torches.clone(), upgraded })
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(64 + self.felled.len() * 8 + self.torches.len() * 12);
        out.extend_from_slice(MAGIC);
        out.extend_from_slice(&if AS_EVER { VERSION } else { VERSION_SIZED }.to_le_bytes());
        if !AS_EVER {
            out.extend_from_slice(&(CHUNK as u32).to_le_bytes());
            out.extend_from_slice(&VOXEL.to_le_bytes());
        }
        for v in [self.seed, self.chunks.x, self.chunks.y, self.chunks.z] {
            out.extend_from_slice(&v.to_le_bytes());
        }
        for v in self.origin.to_array() {
            out.extend_from_slice(&v.to_le_bytes());
        }
        for v in self.camera.0.to_array().into_iter().chain(self.camera.1.to_array()) {
            out.extend_from_slice(&v.to_le_bytes());
        }
        out.extend_from_slice(&(self.felled.len() as u32).to_le_bytes());
        for c in &self.felled {
            for v in [c.x, c.y] {
                out.extend_from_slice(&v.to_le_bytes());
            }
        }
        out.extend_from_slice(&(self.torches.len() as u32).to_le_bytes());
        for t in &self.torches {
            for v in t.to_array() {
                out.extend_from_slice(&v.to_le_bytes());
            }
        }
        out.extend_from_slice(&self.time.to_le_bytes());
        out
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self, String> {
        let mut r = Reader { bytes, at: 0 };
        if r.take(4)? != MAGIC {
            return Err("not a atlas save".into());
        }
        let version = r.u32()?;
        if ![VERSION, VERSION_SIZED].contains(&version) {
            return Err(format!("save version {version}, expected {VERSION} or {VERSION_SIZED}"));
        }
        if let Some(why) = other_sizes(bytes) {
            return Err(why);
        }
        if version == VERSION_SIZED {
            r.take(8)?;
        }
        let seed = r.u32()?;
        let chunks = UVec3::new(r.u32()?, r.u32()?, r.u32()?);
        let origin = IVec3::new(r.i32()?, r.i32()?, r.i32()?);
        let camera = (Vec3::new(r.f32()?, r.f32()?, r.f32()?), Vec3::new(r.f32()?, r.f32()?, r.f32()?));
        let n = r.count(8)?;
        let felled = (0..n).map(|_| Ok(IVec2::new(r.i32()?, r.i32()?))).collect::<Result<_, String>>()?;
        let n = r.count(12)?;
        let torches = (0..n).map(|_| Ok(Vec3::new(r.f32()?, r.f32()?, r.f32()?))).collect::<Result<_, String>>()?;
        let time = r.f32()?.rem_euclid(1.0);
        if r.at != bytes.len() {
            return Err("trailing bytes after the save".into());
        }
        Ok(SaveGame { seed, chunks, origin, camera, felled, torches, time })
    }

    /// Writes atomically: a temporary file, then a rename.
    pub fn write(&self, path: &Path) -> Result<(), String> {
        if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        let tmp = path.with_extension("tmp");
        std::fs::write(&tmp, self.to_bytes()).map_err(|e| format!("{}: {e}", tmp.display()))?;
        std::fs::rename(&tmp, path).map_err(|e| format!("{}: {e}", path.display()))
    }

    pub fn read(path: &Path) -> Result<Self, String> {
        let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        Self::from_bytes(&bytes).map_err(|e| format!("{}: {e}", path.display()))
    }
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn take(&mut self, n: usize) -> Result<&[u8], String> {
        let end = self.at.checked_add(n).filter(|&e| e <= self.bytes.len()).ok_or("save is truncated")?;
        let out = &self.bytes[self.at..end];
        self.at = end;
        Ok(out)
    }
    fn u32(&mut self) -> Result<u32, String> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn i32(&mut self) -> Result<i32, String> {
        Ok(i32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn f32(&mut self) -> Result<f32, String> {
        Ok(f32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    /// A record count, checked against the bytes left so a corrupt count
    /// can't ask for gigabytes.
    fn count(&mut self, record: usize) -> Result<usize, String> {
        let n = self.u32()? as usize;
        if n.saturating_mul(record) > self.bytes.len() - self.at {
            return Err("save is truncated".into());
        }
        Ok(n)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::regions::Blob;
    use atlas_voxel::{Material, S_MAX};

    use crate::{
        generator::WINDOW_CHUNKS,
        terrain::{brush, Terrain},
    };

    struct World {
        gen: WorldGen,
        terrain: Terrain,
        edits: EditStore,
        felled: Felled,
    }

    /// The window as the generator makes it.
    fn generated(gen: &WorldGen) -> Terrain {
        let mut t = Terrain::new_at(WINDOW_CHUNKS, IVec3::ZERO);
        gen.generate(&mut t);
        t
    }

    fn world() -> World {
        let gen = WorldGen::default();
        let mut edits = EditStore::default();
        let mut terrain = generated(&gen);
        for (c, r, dig) in [(Vec3::new(60.0, 25.0, 60.0), 5.0, true), (Vec3::new(150.0, 30.0, 180.0), 3.0, false)] {
            let (lo, hi) = brush(&mut terrain, c, r, dig, Material::Stone, S_MAX as f32);
            edits.record(&terrain, lo, hi);
        }
        let mut felled = Felled::default();
        felled.insert(IVec2::new(12, -7));
        felled.insert(IVec2::new(-3, 40));
        World { gen, terrain, edits, felled }
    }

    fn capture(w: &World) -> SaveGame {
        let camera = (Vec3::new(1.0, 2.0, 3.0), Vec3::new(4.0, 5.0, 6.0));
        SaveGame::capture(&w.gen, WINDOW_CHUNKS, IVec3::ZERO, camera, &w.felled, &[Vec3::new(1.5, 20.0, -3.0)], 0.6)
    }

    /// The window's chunks saved whole, as the demo does, in a fresh
    /// directory.
    fn save_chunks(w: &World, name: &str) -> Regions {
        use crate::regions::{encode, owned_of};
        let regions = Regions { dir: std::env::temp_dir().join(format!("atlas-{name}-{}", std::process::id())) };
        let d = WINDOW_CHUNKS;
        let edited = w.edits.chunks();
        let chunks = (0..d.x * d.y * d.z)
            .map(|i| UVec3::new(i % d.x, i / d.x % d.y, i / (d.x * d.y)))
            .map(|c| {
                let at = c.as_ivec3() + w.terrain.origin_chunk();
                (at, std::sync::Arc::new(Blob { bytes: encode(&owned_of(&w.terrain, c)), edited: edited.contains(&at) }))
            })
            .collect();
        regions.write(chunks, true).unwrap();
        regions
    }

    #[test]
    fn a_save_restores_the_edits() {
        let w = world();
        let save = capture(&w);
        let loaded = SaveGame::from_bytes(&save.to_bytes()).unwrap();
        assert_eq!(loaded, save);
        assert_eq!(loaded.time, 0.6, "the time of day comes back");

        let regions = save_chunks(&w, "restore");
        let Loaded { edits, chunks, felled, torches, upgraded } = loaded.load(&w.gen, WINDOW_CHUNKS, &regions).unwrap();
        assert!(!upgraded);
        assert_eq!(torches, vec![Vec3::new(1.5, 20.0, -3.0)], "torches come back");
        assert_eq!(felled, w.felled, "felled trees stay felled");
        std::fs::remove_dir_all(&regions.dir).unwrap();
        assert_eq!(chunks.len(), WINDOW_CHUNKS.element_product() as usize);
        // Kept whole, marked by whether they hold edits; nothing compared.
        assert_eq!(edits.saved().len(), chunks.len());
        assert_eq!(edits.samples().count(), 0);
        let marked: HashSet<IVec3> = edits.saved().keys().filter(|c| edits.saved().edited(*c)).collect();
        assert_eq!(marked, w.edits.chunks().into_iter().collect());
        let mut terrain = generated(&w.gen);
        edits.apply(&mut terrain);
        assert_eq!(terrain.samples(), w.terrain.samples());
    }

    /// Version-1 chunks have no mark: the ones differing from the generator
    /// are found to hold edits, once, on loading.
    #[test]
    fn old_chunks_are_marked_on_loading() {
        use crate::regions::{chunk_samples, encode};
        let gen = WorldGen::default();
        let (plain, dug) = (IVec3::new(0, 0, 0), IVec3::new(1, 0, 0));
        let mut changed = chunk_samples(&gen, &EditStore::default(), dug);
        changed[1234] = atlas_voxel::Sample::AIR;
        let read = vec![
            (plain, encode(&chunk_samples(&gen, &EditStore::default(), plain)), None),
            (dug, encode(&changed), None),
            (IVec3::new(2, 0, 0), vec![1, 2], Some(true)),
        ];
        let blobs = upgrade(&gen, read).unwrap();
        let marks: Vec<(IVec3, bool)> = blobs.iter().map(|(c, b)| (*c, b.edited)).collect();
        assert_eq!(marks, vec![(plain, false), (dug, true), (IVec3::new(2, 0, 0), true)]);
        // The dug one carries which sample differs.
        let (samples, mask) = crate::regions::decode_edited(&blobs[1].1.bytes).unwrap();
        assert_eq!(samples, changed);
        let mask = mask.unwrap();
        assert!(mask[1234] && mask.iter().filter(|e| **e).count() == 1);
    }

    #[test]
    fn bad_saves_are_refused() {
        let w = world();
        let bytes = capture(&w).to_bytes();
        assert!(SaveGame::from_bytes(&bytes[..bytes.len() - 3]).is_err());
        assert!(SaveGame::from_bytes(b"nope").is_err());
        let mut huge = bytes.clone();
        // A felled count far beyond the file: after the header, which is longer when it says the sizes.
        let at = if AS_EVER { 60 } else { 68 };
        huge[at..at + 4].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(SaveGame::from_bytes(&huge).is_err());
        let other = WorldGen { seed: 8, ..WorldGen::default() };
        let none = Regions { dir: std::env::temp_dir().join("atlas-no-regions") };
        assert!(SaveGame::from_bytes(&bytes).unwrap().load(&other, WINDOW_CHUNKS, &none).is_err());
    }

    #[test]
    fn writing_is_atomic_and_reads_back() {
        let save = capture(&world());
        let dir = std::env::temp_dir().join(format!("atlas-save-test-{}", std::process::id()));
        let path = dir.join("world.bvs");
        save.write(&path).unwrap();
        assert!(!path.with_extension("tmp").exists());
        assert_eq!(SaveGame::read(&path).unwrap(), save);
        std::fs::remove_dir_all(&dir).ok();
    }
}
