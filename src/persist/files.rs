//! Where a saved world is on disk, and what its folder says of itself.
//!
//! ```text
//! data/saves/world/            slot 1 (world-2, world-3, world-4: the others)
//!   world.yaml                 what it is: name, format of the folder, seed, when saved
//!   world.bvs                  window, camera, felled trees, torches (`world/save.rs`)
//!   chunks/r.<x>.<z>.bvr       the chunks (`world/regions/`)
//! ```
//!
//! What a world holds besides later (player, objects, a simulation) gets a file or
//! folder of its own here. `--save w.bvs`, a path to a file, still means the layout
//! before: that file with `w.regions/` beside it.

use std::{io::Read, path::{Path, PathBuf}};

use atlas_voxel::size::{AS_EVER, CHUNK, VOXEL};
use atlas_world::{regions::Regions, save::other_sizes};

/// How a world's folder is laid out. Raise it when a game that knows only this one would read a
/// folder wrongly or lose part of it by saving into it.
pub(crate) const FORMAT: u32 = 2;

/// What a save writes: 1 with the chunk and voxel size there was before they could be chosen, so
/// that older games go on reading it.
const WRITTEN: u32 = if AS_EVER { 1 } else { FORMAT };

/// A saved world's files.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum WorldFiles {
    /// A folder of its own.
    Folder(PathBuf),
    /// The old layout: this file, its chunks in `<name>.regions/`.
    Beside(PathBuf),
}

impl WorldFiles {
    /// Slot `slot`'s world, slot 1 being at `base`; the others have `-2`, `-3`, ... after the name.
    pub(crate) fn slot(base: &Path, slot: u8) -> Self {
        let stem = |s: Option<&std::ffi::OsStr>| s.map_or("world".into(), |s| s.to_string_lossy().into_owned());
        if base.is_dir() || (base.extension().is_none() && !base.is_file()) {
            return WorldFiles::Folder(if slot <= 1 { base.into() } else { base.with_file_name(format!("{}-{slot}", stem(base.file_name()))) });
        }
        if slot <= 1 {
            return WorldFiles::Beside(base.into());
        }
        let ext = base.extension().map_or("bvs".into(), |s| s.to_string_lossy().into_owned());
        WorldFiles::Beside(base.with_file_name(format!("{}-{slot}.{ext}", stem(base.file_stem()))))
    }

    /// What the logs and the HUD call it.
    pub(crate) fn path(&self) -> &Path {
        match self {
            WorldFiles::Folder(p) | WorldFiles::Beside(p) => p,
        }
    }

    /// The file with the window, camera, trees and torches: a world is there once it is.
    pub(crate) fn state(&self) -> PathBuf {
        match self {
            WorldFiles::Folder(dir) => dir.join("world.bvs"),
            WorldFiles::Beside(file) => file.clone(),
        }
    }

    pub(crate) fn chunks(&self) -> Regions {
        match self {
            WorldFiles::Folder(dir) => Regions { dir: dir.join("chunks") },
            WorldFiles::Beside(file) => Regions::beside(file),
        }
    }

    /// `Err` if a newer game wrote it, or one built with another chunk or voxel size: not to be
    /// loaded, and not to be saved over. A `world.yaml` that is missing or can't be made out stops
    /// nothing.
    pub(crate) fn known(&self) -> Result<(), String> {
        // Its first bytes say it.
        let mut head = Vec::new();
        let read = std::fs::File::open(self.state()).and_then(|f| f.take(16).read_to_end(&mut head));
        if let Some(why) = read.ok().and_then(|_| other_sizes(&head)) {
            return Err(format!("{} was {why}", self.path().display()));
        }
        let WorldFiles::Folder(dir) = self else { return Ok(()) };
        // By its line alone: a newer game may write more here than `pairs` reads.
        let text = std::fs::read_to_string(dir.join("world.yaml")).unwrap_or_default();
        match text.lines().find_map(|l| l.strip_prefix("format:")).and_then(|v| v.trim().parse::<u32>().ok()) {
            Some(format) if format > FORMAT => Err(format!("{} is from a newer atlas (format {format}, this one knows {FORMAT})", dir.display())),
            _ => Ok(()),
        }
    }

    /// Writes what the folder is, when the rest of a save is in place.
    pub(crate) fn describe(&self, seed: u32, saved: &str) -> Result<(), String> {
        let name = self.path().file_name().map_or("world".into(), |n| n.to_string_lossy());
        self.describe_as(&name, seed, saved)
    }

    /// The same for a folder that is to get another name.
    pub(crate) fn describe_as(&self, name: &str, seed: u32, saved: &str) -> Result<(), String> {
        let WorldFiles::Folder(dir) = self else { return Ok(()) };
        let name = name.replace('\\', "\\\\").replace('"', "\\\"");
        let text = format!("# Written by atlas at every save.\nname: \"{name}\"\n# How this folder is laid out.\nformat: {WRITTEN}\nseed: {seed}\n# In UTC.\nsaved: {saved}\n# As in assets/world/chunks.yaml when it was made.\nchunk_size: {CHUNK}\nvoxel_size: {VOXEL}\n");
        let (path, tmp) = (dir.join("world.yaml"), dir.join("world.yaml.tmp"));
        std::fs::write(&tmp, text).and_then(|_| std::fs::rename(&tmp, &path)).map_err(|e| format!("{}: {e}", path.display()))
    }

    /// Whether anything of a world is there, whole or not.
    pub(crate) fn any(&self) -> bool {
        let chunks = self.chunks().dir;
        let holds = |dir: &Path| std::fs::read_dir(dir).is_ok_and(|mut d| d.next().is_some());
        // `chunks.old`: a save cut off, whose chunks `Regions` puts back.
        self.state().exists() || holds(&chunks) || holds(&with_suffix(&chunks, ".old"))
    }

    /// Moves the world out of the way, to a name not taken yet (`.unloaded`, `.unloaded-2`, ...),
    /// so that no save writes over it. Says where it went.
    pub(crate) fn set_aside(&self) -> Result<PathBuf, String> {
        let parts: Vec<PathBuf> = match self {
            WorldFiles::Folder(dir) => vec![dir.clone()],
            // The chunks first: without them moved, the file stays, and the world is still found.
            WorldFiles::Beside(file) => vec![Regions::beside(file).dir, file.clone()],
        };
        let suffix = |n: u32| if n == 1 { ".unloaded".to_string() } else { format!(".unloaded-{n}") };
        let n = (1..).find(|&n| parts.iter().all(|p| !with_suffix(p, &suffix(n)).exists())).expect("a free name");
        let there: Vec<&PathBuf> = parts.iter().filter(|p| p.exists()).collect();
        for (i, p) in there.iter().enumerate() {
            if let Err(e) = std::fs::rename(p, with_suffix(p, &suffix(n))) {
                // Not half of it: the file without its chunks would load as a world without edits.
                for back in &there[..i] {
                    let _ = std::fs::rename(with_suffix(back, &suffix(n)), back);
                }
                return Err(format!("{}: {e}", p.display()));
            }
        }
        Ok(with_suffix(self.path(), &suffix(n)))
    }
}

/// `path` with `suffix` after its whole name.
pub(super) fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.to_path_buf().into_os_string();
    name.push(suffix);
    name.into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{persist::test_dir, settings::files::pairs};

    #[test]
    fn slots_are_folders_or_files_as_the_path_says() {
        let at = |base: &str, slot| WorldFiles::slot(Path::new(base), slot);
        assert_eq!(at("data/saves/world", 1), WorldFiles::Folder("data/saves/world".into()));
        assert_eq!(at("data/saves/world", 3).state(), Path::new("data/saves/world-3/world.bvs"));
        assert_eq!(at("data/saves/world", 3).chunks().dir, Path::new("data/saves/world-3/chunks"));
        assert_eq!(at("x/w.bvs", 1), WorldFiles::Beside("x/w.bvs".into()));
        assert_eq!(at("x/w.bvs", 2).state(), Path::new("x/w-2.bvs"));
        assert_eq!(at("x/w.bvs", 2).chunks().dir, Path::new("x/w-2.regions"));
        // A folder with a dot in its name is still a folder.
        let dir = test_dir("dotted").join("my.world");
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(WorldFiles::slot(&dir, 1), WorldFiles::Folder(dir.clone()));
        std::fs::remove_dir_all(dir.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_folder_says_what_it_is_and_a_newer_one_is_refused() {
        let root = test_dir("describe");
        // A name YAML would read as something else without its quotes.
        let world = WorldFiles::Folder(root.join("- a #1 b's"));
        std::fs::create_dir_all(world.path()).unwrap();
        assert_eq!(world.known(), Ok(()), "none yet");
        world.describe(7, "2026-12-25 10:00:00 UTC").unwrap();
        let text = std::fs::read_to_string(world.path().join("world.yaml")).unwrap();
        let lines = pairs(&text).unwrap();
        assert_eq!(lines[0].value, world.path().file_name().unwrap().to_string_lossy());
        assert_eq!((lines[2].value.as_str(), lines[3].value.as_str()), ("7", "2026-12-25 10:00:00 UTC"));
        assert_eq!(world.known(), Ok(()));
        // One it can't make out is no reason to refuse a world.
        std::fs::write(world.path().join("world.yaml"), "format: \"\n").unwrap();
        assert_eq!(world.known(), Ok(()));
        std::fs::write(world.path().join("world.yaml"), "format: 3\nmore: [1]\n").unwrap();
        assert!(world.known().unwrap_err().contains("newer"));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_world_set_aside_keeps_its_files_and_takes_no_ones_place() {
        let root = test_dir("aside");
        for (world, state) in [(WorldFiles::Folder(root.join("w")), "world.bvs"), (WorldFiles::Beside(root.join("f.bvs")), "")] {
            for (n, suffix) in [".unloaded", ".unloaded-2"].into_iter().enumerate() {
                std::fs::create_dir_all(world.chunks().dir).unwrap();
                std::fs::write(world.chunks().dir.join("r.0.0.bvr"), [n as u8]).unwrap();
                std::fs::write(world.state(), [n as u8]).unwrap();
                let to = world.set_aside().unwrap();
                assert_eq!(to, with_suffix(world.path(), suffix));
                assert!(!world.any());
                assert_eq!(std::fs::read(if state.is_empty() { to } else { to.join(state) }).unwrap(), [n as u8]);
            }
        }
        std::fs::remove_dir_all(root).unwrap();
    }
}
