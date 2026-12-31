use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use bevy_math::prelude::*;
use bevy_platform::collections::HashMap;

use super::{Blob, Regions, MAGIC, REGION, VERSION};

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

pub(super) fn read_region(path: &Path) -> Result<Vec<(IVec3, Vec<u8>, Option<bool>)>, String> {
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
