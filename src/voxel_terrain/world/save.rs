//! Saving and loading the world: the edits, the water, where the window is.
//!
//! The terrain is saved as whole chunks beside this file, every chunk the
//! window has held, compressed, in region files (`regions.rs`, as
//! Minecraft does). This file holds the rest: the water of every column
//! the window has covered (the window's own, parked like the rest:
//! [`ParkedWater`]), where the window and camera are. Rooms are rebuilt
//! from the terrain. The format is little-endian binary (version 9 also
//! had the edited samples, `edits:u32 (x:i32 y:i32 z:i32 sample:u16)*`,
//! after the camera; it still loads):
//!
//! ```text
//! "BVSV" version:u32 seed:u32 chunks:3×u32 origin:3×i32 spring:u8 camera:6×f32
//! columns:u32  (x:i32 band_y:i32 z:i32 rooms:u32 (floor:u32 water:u32 flux:4×f32)*)*
//! loose:u32    (x:i32 y:i32 z:i32 units:u64)*
//! outflow:u32  (x:i32 z:i32 units:u64)*
//! far:u32      (x:i32 z:i32 water:u64 flux:4×f32)*  absorbed:i64
//! felled:u32   (x:i32 z:i32)*      felled trees' cells (from version 11)
//! torches:u32  (x:f32 y:f32 z:f32)*  torches' feet (from version 12)
//! time:f32     the time of day, 0..1 (`render/daylight.rs`; from version 13)
//! ```
//!
//! Far columns are coarse ([`STEP`](crate::voxel_terrain::water::far::STEP) samples a side); their floors come
//! from the ground on load.
//!
//! Writes go to a temporary file renamed over the old one, so a crash mid
//! save never leaves a broken file.

use std::path::Path;

use bevy::{
    math::{IVec2, IVec3, UVec3, Vec3},
    platform::collections::HashSet,
};

use super::{
    edits::EditStore,
    foliage::Felled,
    generator::WorldGen,
    regions::{decode, lay_over, Regions},
};
use crate::voxel_terrain::{
    isosurface::Sample,
    water::{
        parked::{world_ground, ParkedRoom, ParkedWater},
        sim::WaterSim,
    },
};

const MAGIC: &[u8; 4] = b"BVSV";
/// Bump when the format or the generator changes: a save is laid over the
/// generator's world, so a new generator would put old edits in new hills.
const VERSION: u32 = 13;
/// The last version with the edits in the save file itself (still read).
const EDITS_IN_FILE: u32 = 9;
/// The last version without felled trees (still read).
const NO_FELLED: u32 = 10;
/// The last version without torches (still read).
const NO_TORCHES: u32 = 11;
/// The last version without the time of day (still read).
const NO_TIME: u32 = 12;

#[derive(Clone, Debug, PartialEq)]
pub struct SaveGame {
    pub seed: u32,
    /// The window's size and its origin, in chunks.
    pub chunks: UVec3,
    pub origin: IVec3,
    pub spring_on: bool,
    /// Camera position and focus.
    pub camera: (Vec3, Vec3),
    /// Every edited sample: world position, sample bits. Only in saves of
    /// version 9 and before: since, the chunks themselves are saved beside
    /// the file (`regions.rs`).
    pub edits: Vec<(IVec3, u16)>,
    /// Water per world column and height band (x, band's world y, z).
    pub water: Vec<(IVec3, Vec<ParkedRoom>)>,
    /// Water at rest outside the window, not in a room, per world cell.
    pub loose: Vec<(IVec3, u64)>,
    /// Water waiting to enter a window, per world column (y 0).
    pub outflow: Vec<(IVec3, u64)>,
    /// The far sim's columns: coarse column, water, flux per side.
    pub far: Vec<(IVec2, u64, [f32; 4])>,
    /// What the far sim's sinks took
    /// ([`FarWater::absorbed`](crate::voxel_terrain::water::far::FarWater::absorbed)).
    pub absorbed: i64,
    /// Felled trees' cells ([`Felled`]), sorted.
    pub felled: Vec<IVec2>,
    /// Torches' feet, in world units.
    pub torches: Vec<Vec3>,
    /// The time of day; `None` from saves before it was kept.
    pub time: Option<f32>,
}

/// What a save puts back.
pub struct Loaded {
    pub edits: EditStore,
    pub parked: ParkedWater,
    /// The chunks saved beside it: the window had held them.
    pub chunks: HashSet<IVec3>,
    pub felled: Felled,
    pub torches: Vec<Vec3>,
}

impl SaveGame {
    /// The world as it is: the window `sim` (cell 0 at world sample
    /// `window_origin`) is parked with the rest of the water.
    #[allow(clippy::too_many_arguments)]
    pub fn capture(
        gen: &WorldGen,
        chunks: UVec3,
        origin: IVec3,
        window_origin: IVec3,
        edits: &EditStore,
        sim: &WaterSim,
        parked: &ParkedWater,
        spring_on: bool,
        camera: (Vec3, Vec3),
        felled: &Felled,
        torches: &[Vec3],
        time: f32,
    ) -> Self {
        let mut water = parked.clone();
        water.park(sim, window_origin, &sim.levels);
        let _ = edits;
        let edits = Vec::new();
        let mut loose: Vec<(IVec3, u64)> = water.loose().collect();
        loose.sort_unstable_by_key(|(c, _)| (c.y, c.z, c.x));
        let outflow = water.outflow();
        let mut far: Vec<(IVec2, u64, [f32; 4])> = water.far.columns().map(|(k, c)| (k, c.water, c.flux)).collect();
        far.sort_unstable_by_key(|(k, _, _)| (k.y, k.x));
        let absorbed = water.far.absorbed;
        let mut water: Vec<(IVec3, Vec<ParkedRoom>)> = water.columns().map(|(c, r)| (c, r.to_vec())).collect();
        water.sort_unstable_by_key(|(c, _)| (c.y, c.z, c.x));
        let mut felled: Vec<IVec2> = felled.0.iter().copied().collect();
        felled.sort_unstable_by_key(|c| (c.y, c.x));
        let torches = torches.to_vec();
        SaveGame { seed: gen.seed, chunks, origin, spring_on, camera, edits, water, loose, outflow, far, absorbed, felled, torches, time: Some(time) }
    }

    /// The terrain (the chunks in `regions`, laid over the generator where
    /// they differ from it) and the water, checked against this world's
    /// seed and window.
    pub fn load(&self, gen: &WorldGen, chunks: UVec3, regions: &Regions) -> Result<Loaded, String> {
        if self.seed != gen.seed || self.chunks != chunks {
            return Err(format!(
                "save is for seed {} and window {}, this world is seed {} and window {}",
                self.seed, self.chunks, gen.seed, chunks
            ));
        }
        let mut edits = EditStore::default();
        for &(p, s) in &self.edits {
            edits.set(p, Sample(s));
        }
        let mut saved = HashSet::default();
        for (c, blob) in regions.read_all()? {
            lay_over(gen, c, &decode(&blob)?, &mut edits);
            saved.insert(c);
        }
        edits.take_changed();
        let mut parked = ParkedWater::default();
        for (c, rooms) in &self.water {
            parked.insert(*c, rooms.clone());
        }
        for &(c, units) in &self.loose {
            parked.insert_loose(c, units);
        }
        for &(c, units) in &self.outflow {
            parked.insert_outflow(c, units);
        }
        let ground = |k: IVec2| world_ground(gen, &edits, k);
        parked.far.absorbed = self.absorbed;
        for &(k, water, flux) in &self.far {
            parked.far.insert(k, water, flux, &ground);
        }
        let mut felled = Felled::default();
        for &c in &self.felled {
            felled.insert(c);
        }
        Ok(Loaded { edits, parked, chunks: saved, felled, torches: self.torches.clone() })
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(64 + self.edits.len() * 14 + self.water.len() * 12);
        out.extend_from_slice(MAGIC);
        for v in [VERSION, self.seed, self.chunks.x, self.chunks.y, self.chunks.z] {
            out.extend_from_slice(&v.to_le_bytes());
        }
        for v in self.origin.to_array() {
            out.extend_from_slice(&v.to_le_bytes());
        }
        out.push(self.spring_on as u8);
        for v in self.camera.0.to_array().into_iter().chain(self.camera.1.to_array()) {
            out.extend_from_slice(&v.to_le_bytes());
        }
        out.extend_from_slice(&(self.water.len() as u32).to_le_bytes());
        for (c, rooms) in &self.water {
            for v in [c.x, c.y, c.z] {
                out.extend_from_slice(&v.to_le_bytes());
            }
            out.extend_from_slice(&(rooms.len() as u32).to_le_bytes());
            for &(lo, w, flux) in rooms {
                out.extend_from_slice(&lo.to_le_bytes());
                out.extend_from_slice(&w.to_le_bytes());
                for f in flux {
                    out.extend_from_slice(&f.to_le_bytes());
                }
            }
        }
        out.extend_from_slice(&(self.loose.len() as u32).to_le_bytes());
        for &(c, units) in &self.loose {
            for v in c.to_array() {
                out.extend_from_slice(&v.to_le_bytes());
            }
            out.extend_from_slice(&units.to_le_bytes());
        }
        out.extend_from_slice(&(self.outflow.len() as u32).to_le_bytes());
        for &(c, units) in &self.outflow {
            for v in [c.x, c.z] {
                out.extend_from_slice(&v.to_le_bytes());
            }
            out.extend_from_slice(&units.to_le_bytes());
        }
        out.extend_from_slice(&(self.far.len() as u32).to_le_bytes());
        for &(k, water, flux) in &self.far {
            for v in [k.x, k.y] {
                out.extend_from_slice(&v.to_le_bytes());
            }
            out.extend_from_slice(&water.to_le_bytes());
            for f in flux {
                out.extend_from_slice(&f.to_le_bytes());
            }
        }
        out.extend_from_slice(&self.absorbed.to_le_bytes());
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
        out.extend_from_slice(&self.time.unwrap_or(crate::voxel_terrain::render::daylight::START).to_le_bytes());
        out
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self, String> {
        let mut r = Reader { bytes, at: 0 };
        if r.take(4)? != MAGIC {
            return Err("not a bevy-verse save".into());
        }
        let version = r.u32()?;
        if !(EDITS_IN_FILE..=VERSION).contains(&version) {
            return Err(format!("save version {version}, expected {VERSION}"));
        }
        let seed = r.u32()?;
        let chunks = UVec3::new(r.u32()?, r.u32()?, r.u32()?);
        let origin = IVec3::new(r.i32()?, r.i32()?, r.i32()?);
        let spring_on = r.take(1)?[0] != 0;
        let camera = (Vec3::new(r.f32()?, r.f32()?, r.f32()?), Vec3::new(r.f32()?, r.f32()?, r.f32()?));
        let edits = if version == EDITS_IN_FILE {
            let n = r.count(14)?;
            (0..n).map(|_| Ok((IVec3::new(r.i32()?, r.i32()?, r.i32()?), r.u16()?))).collect::<Result<_, String>>()?
        } else {
            Vec::new()
        };
        let n = r.count(16)?;
        let water = (0..n)
            .map(|_| {
                let c = IVec3::new(r.i32()?, r.i32()?, r.i32()?);
                let rooms = r.count(24)?;
                let rooms = (0..rooms)
                    .map(|_| Ok((r.u32()?, r.u32()?, [r.f32()?, r.f32()?, r.f32()?, r.f32()?])))
                    .collect::<Result<_, String>>()?;
                Ok((c, rooms))
            })
            .collect::<Result<_, String>>()?;
        let n = r.count(20)?;
        let loose = (0..n).map(|_| Ok((IVec3::new(r.i32()?, r.i32()?, r.i32()?), r.u64()?))).collect::<Result<_, String>>()?;
        let n = r.count(16)?;
        let outflow = (0..n)
            .map(|_| {
                let (x, z) = (r.i32()?, r.i32()?);
                Ok((IVec3::new(x, 0, z), r.u64()?))
            })
            .collect::<Result<_, String>>()?;
        let n = r.count(32)?;
        let far = (0..n)
            .map(|_| Ok((IVec2::new(r.i32()?, r.i32()?), r.u64()?, [r.f32()?, r.f32()?, r.f32()?, r.f32()?])))
            .collect::<Result<_, String>>()?;
        let absorbed = r.u64()? as i64;
        let felled = if version > NO_FELLED {
            let n = r.count(8)?;
            (0..n).map(|_| Ok(IVec2::new(r.i32()?, r.i32()?))).collect::<Result<_, String>>()?
        } else {
            Vec::new()
        };
        let torches = if version > NO_TORCHES {
            let n = r.count(12)?;
            (0..n).map(|_| Ok(Vec3::new(r.f32()?, r.f32()?, r.f32()?))).collect::<Result<_, String>>()?
        } else {
            Vec::new()
        };
        let time = if version > NO_TIME { Some(r.f32()?.rem_euclid(1.0)) } else { None };
        if r.at != bytes.len() {
            return Err("trailing bytes after the save".into());
        }
        Ok(SaveGame { seed, chunks, origin, spring_on, camera, edits, water, loose, outflow, far, absorbed, felled, torches, time })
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
    fn u64(&mut self) -> Result<u64, String> {
        Ok(u64::from_le_bytes(self.take(8)?.try_into().unwrap()))
    }
    fn u16(&mut self) -> Result<u16, String> {
        Ok(u16::from_le_bytes(self.take(2)?.try_into().unwrap()))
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
    use crate::voxel_terrain::{
        demo::{build_window, brush},
        isosurface::S_MAX,
        water::{far, sim::FULL},
        world::{generator::WINDOW_CHUNKS, terrain::Terrain},
    };

    struct World {
        gen: WorldGen,
        terrain: Terrain,
        edits: EditStore,
        sim: WaterSim,
        parked: ParkedWater,
        felled: Felled,
    }

    fn world() -> World {
        let gen = WorldGen::default();
        let mut edits = EditStore::default();
        let mut parked = ParkedWater::default();
        let (mut terrain, _) = build_window(&gen, &edits, &mut parked, IVec3::ZERO);
        for (c, r, dig) in [(Vec3::new(60.0, 25.0, 60.0), 5.0, true), (Vec3::new(150.0, 30.0, 180.0), 3.0, false)] {
            let (lo, hi) = brush(&mut terrain, c, r, dig, crate::voxel_terrain::isosurface::Material::Stone, S_MAX as f32);
            edits.record(&terrain, lo, hi);
        }
        // Rebuilt over the edits, as the demo does.
        let mut parked = ParkedWater::default();
        let (terrain, mut sim) = build_window(&gen, &edits, &mut parked, IVec3::ZERO);
        // Conserved, so the poured water is all still there to save.
        sim.params.source_water = false;
        sim.add(UVec3::new(60, 40, 60), 20 * FULL);
        // Water outside: loose under a band, waiting to enter a window,
        // and moving in the far sim.
        parked.insert_loose(IVec3::new(-300, 25, 400), 999);
        parked.insert_outflow(IVec3::new(-1, 0, 50), 77);
        let ground = |k: IVec2| world_ground(&gen, &edits, k);
        parked.far.add(IVec2::new(-80, 100), 5 * far::CELL, &ground);
        parked.far.absorbed = 1234;
        for _ in 0..50 {
            sim.step();
        }
        let mut felled = Felled::default();
        felled.insert(IVec2::new(12, -7));
        felled.insert(IVec2::new(-3, 40));
        World { gen, terrain, edits, sim, parked, felled }
    }

    impl World {
        /// The window as the generator makes it.
        fn generated(&self) -> Terrain {
            let mut t = Terrain::new_at(WINDOW_CHUNKS, IVec3::ZERO);
            self.gen.generate(&mut t);
            t
        }
    }

    fn capture(w: &World) -> SaveGame {
        let camera = (Vec3::new(1.0, 2.0, 3.0), Vec3::new(4.0, 5.0, 6.0));
        SaveGame::capture(&w.gen, WINDOW_CHUNKS, IVec3::ZERO, w.terrain.origin(), &w.edits, &w.sim, &w.parked, true, camera, &w.felled, &[Vec3::new(1.5, 20.0, -3.0)], 0.6)
    }

    /// The window's chunks saved whole, as the demo does, in a fresh
    /// directory.
    fn save_chunks(w: &World, name: &str) -> Regions {
        use crate::voxel_terrain::world::regions::{encode, owned_of};
        let regions = Regions { dir: std::env::temp_dir().join(format!("bevy-verse-{name}-{}", std::process::id())) };
        let d = WINDOW_CHUNKS;
        let chunks = (0..d.x * d.y * d.z).map(|i| UVec3::new(i % d.x, i / d.x % d.y, i / (d.x * d.y))).map(|c| (c.as_ivec3() + w.terrain.origin_chunk(), encode(&owned_of(&w.terrain, c)))).collect();
        regions.write(chunks, true).unwrap();
        regions
    }

    #[test]
    fn a_save_restores_the_edits_and_the_water() {
        let w = world();
        let save = capture(&w);
        assert!(save.edits.is_empty(), "the terrain is in the chunks");
        assert!(!save.water.is_empty() && !save.loose.is_empty() && !save.outflow.is_empty() && !save.far.is_empty());
        let loaded = SaveGame::from_bytes(&save.to_bytes()).unwrap();
        assert_eq!(loaded, save);
        assert_eq!(loaded.time, Some(0.6), "the time of day comes back");

        let regions = save_chunks(&w, "restore");
        let Loaded { edits, mut parked, chunks, felled, torches } = loaded.load(&w.gen, WINDOW_CHUNKS, &regions).unwrap();
        assert_eq!(torches, vec![Vec3::new(1.5, 20.0, -3.0)], "torches come back");
        assert_eq!(felled, w.felled, "felled trees stay felled");
        std::fs::remove_dir_all(&regions.dir).unwrap();
        assert_eq!(chunks.len(), 32);
        let plain = w.generated();
        let differ = w.edits.samples().filter(|&(p, s)| {
            let l = p - plain.origin();
            plain.get(l.x as usize, l.y as usize, l.z as usize) != s
        });
        assert_eq!(edits.samples().count(), differ.count(), "only what differs from the generator");
        let (terrain, sim) = build_window(&w.gen, &edits, &mut parked, loaded.origin);
        assert_eq!(terrain.samples(), w.terrain.samples());
        assert_eq!(sim.total(), w.sim.total());
        assert_eq!(sim.water_state(), w.sim.water_state());
        assert_eq!(parked.column_count(), 0, "the window took its columns back");
        assert_eq!(parked.total(), 999 + 77, "loose water and outflow wait outside");
        assert_eq!(parked.far.excess(), w.parked.far.excess(), "the far water is back");
        assert_eq!(parked.far.get(IVec2::new(-80, 100)), w.parked.far.get(IVec2::new(-80, 100)));
    }

    #[test]
    fn bad_saves_are_refused() {
        let w = world();
        let bytes = capture(&w).to_bytes();
        assert!(SaveGame::from_bytes(&bytes[..bytes.len() - 3]).is_err());
        assert!(SaveGame::from_bytes(b"nope").is_err());
        let mut huge = bytes.clone();
        // An edit count far beyond the file: after the 61-byte header.
        huge[61..65].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(SaveGame::from_bytes(&huge).is_err());
        let other = WorldGen { seed: 8, ..WorldGen::default() };
        let none = Regions { dir: std::env::temp_dir().join("bevy-verse-no-regions") };
        assert!(SaveGame::from_bytes(&bytes).unwrap().load(&other, WINDOW_CHUNKS, &none).is_err());
    }

    #[test]
    fn writing_is_atomic_and_reads_back() {
        let save = capture(&world());
        let dir = std::env::temp_dir().join(format!("bevy-verse-save-test-{}", std::process::id()));
        let path = dir.join("world.bvs");
        save.write(&path).unwrap();
        assert!(!path.with_extension("tmp").exists());
        assert_eq!(SaveGame::read(&path).unwrap(), save);
        std::fs::remove_dir_all(&dir).ok();
    }
}
