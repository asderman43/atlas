use std::{
    io::Read,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

use bevy_math::prelude::*;
use bevy_platform::collections::HashMap;

use super::{before::LAST_OLD, Blob, Regions, MAGIC, REGION, VERSION};

/// A chunk as a region file holds it.
#[derive(Clone, Debug, PartialEq)]
pub struct SavedChunk {
    pub chunk: IVec3,
    /// Compressed.
    pub bytes: Vec<u8>,
    /// Of its file: says how the bytes are laid out.
    pub version: u32,
    /// Whether it holds edits (version 1 didn't say: `false`).
    pub edited: bool,
}

/// Gives a finished file or folder the name `to`, which isn't taken.
pub fn rename_new(from: &Path, to: &Path) -> Result<(), String> {
    // On Windows a virus scanner may have one of its files open for a moment.
    let until = Instant::now() + Duration::from_secs(3);
    while let Err(e) = std::fs::rename(from, to) {
        if to.exists() || !from.exists() || Instant::now() > until {
            return Err(format!("{}: {e}", to.display()));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Ok(())
}

fn region_of(chunk: IVec3) -> IVec2 {
    chunk.xz().div_euclid(IVec2::splat(REGION))
}

impl Regions {
    /// The regions beside save file `save` (`world.bvs` → `world.regions/`).
    pub fn beside(save: &Path) -> Regions {
        Regions { dir: save.with_extension("regions") }
    }

    pub(super) fn file(&self, r: IVec2) -> PathBuf {
        self.dir.join(format!("r.{}.{}.bvr", r.x, r.y))
    }

    /// Every saved chunk, compressed.
    pub fn read_all(&self) -> Result<Vec<SavedChunk>, String> {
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

    /// Whether a region file here holds chunks of the old resolution
    /// (version 1 or 2): such a world is copied before it is saved over.
    pub fn holds_before_half(&self) -> Result<bool, String> {
        self.recover()?;
        let at = |p: &Path, e: std::io::Error| format!("{}: {e}", p.display());
        let entries = match std::fs::read_dir(&self.dir) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
            Err(e) => return Err(at(&self.dir, e)),
        };
        for entry in entries {
            let path = entry.map_err(|e| at(&self.dir, e))?.path();
            if path.extension().is_none_or(|e| e != "bvr") {
                continue;
            }
            let mut head = Vec::with_capacity(8);
            std::fs::File::open(&path).and_then(|f| f.take(8).read_to_end(&mut head)).map_err(|e| at(&path, e))?;
            if head.len() == 8 && head[..4] == MAGIC[..] && u32::from_le_bytes([head[4], head[5], head[6], head[7]]) <= LAST_OLD {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Writes chunks into their region files, keeping the other chunks
    /// there; not into a world of the old resolution, whose chunks can't lie
    /// beside today's.
    /// With `wipe`, the save is a whole world: it is written beside the old
    /// one, which goes only once every file of the new one is there.
    pub fn write(&self, chunks: Vec<(IVec3, Arc<Blob>)>, wipe: bool) -> Result<(), String> {
        self.recover()?;
        if !wipe {
            if self.holds_before_half()? {
                return Err(format!("{}: holds chunks of the old resolution, not to be written into", self.dir.display()));
            }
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
            rename_new(&self.dir, &old)?;
        }
        rename_new(&new.dir, &self.dir).inspect_err(|_| {
            // The old world back in its place.
            let _ = rename_new(&old, &self.dir);
        })?;
        // The save is in place: what is left of the old one does no harm.
        let _ = std::fs::remove_dir_all(&old);
        Ok(())
    }

    /// The directory's name with `.what` after it.
    pub(super) fn beside_dir(&self, what: &str) -> PathBuf {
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
                read_region(&path)?.into_iter().map(|s| (s.chunk, Arc::new(Blob { bytes: s.bytes, edited: s.edited }))).collect()
            } else {
                HashMap::default()
            };
            all.extend(new);
            write_region(&path, all)?;
        }
        Ok(())
    }
}

pub(super) fn read_region(path: &Path) -> Result<Vec<SavedChunk>, String> {
    let err = |e: String| format!("{}: {e}", path.display());
    let bytes = std::fs::read(path).map_err(|e| err(e.to_string()))?;
    let u32_at = |i: usize| bytes.get(i..i + 4).map(|b| u32::from_le_bytes(b.try_into().unwrap())).ok_or_else(|| err("cut short".into()));
    if bytes.get(0..4) != Some(MAGIC) {
        return Err(err("not a region file".into()));
    }
    let version = u32_at(4)?;
    if !(1..=VERSION).contains(&version) {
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
        let edited = version != 1 && u32_at(e + 24)? & 1 != 0;
        let blob = offset.checked_add(len).and_then(|end| bytes.get(offset..end)).ok_or_else(|| err("chunk past the end".into()))?;
        out.push(SavedChunk { chunk: c, bytes: blob.to_vec(), version, edited });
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
