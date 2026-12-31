//! The save at start-up: the old saves copied to their new place, then slot 1 read.
//! What can't be loaded is moved aside, so that no save writes over it; where that
//! fails too, the slot is held: nothing is saved to it this time.

use std::path::{Path, PathBuf};

use bevy::prelude::*;

use atlas_world::{generator::WorldGen, save::{Loaded, SaveGame}};

use super::{files::WorldFiles, old::{self, Outcome}, saves_enabled, world_files, SLOTS};
use crate::{dev::config::config, settings::DATA, terrain::window::WORLD_CHUNKS};

/// Slots not to be saved to this time, and why: what is on disk there, or is still to come there
/// from the old folder, would be lost.
#[derive(Resource, Clone, Debug, Default, PartialEq)]
pub(crate) struct HeldSlots(pub(crate) [Option<String>; SLOTS as usize]);

/// Slot 1's world, if there is one to load, and the slots held. The world may have another seed
/// than `gen`: the game goes on with that one. `copying` is told of each old save
/// being copied.
pub(crate) fn load_at_start(gen: &WorldGen, copying: impl FnMut(&str)) -> (Option<(SaveGame, Loaded)>, HeldSlots) {
    let (new, slots) = (config().data.join("saves"), std::array::from_fn(|i| world_files(i as u8 + 1)));
    // Another `--data` is a place of its own, and `--save` names a world itself: neither takes
    // the old saves.
    let usual = same_place(&config().data, Path::new(DATA));
    if !saves_enabled() || !usual || config().save.is_some() {
        let waiting = if usual { old::pending(old::OLD.as_ref(), &new).unwrap_or_default() } else { Vec::new() };
        let mut held = held_uncopied(&slots, &new, &waiting);
        if !saves_enabled() {
            // `--save`'s world too: it was named, but not loaded.
            hold_unloaded(&slots, &mut held);
            return (None, held);
        }
        return load_slot_1(gen, held);
    }
    let held = held_by_copy(old::copy_all(old::OLD.as_ref(), &new, copying), &new);
    load_slot_1(gen, held)
}

/// Whether two paths are one folder, however they are written (`data`, `./data`, the whole path),
/// there or not.
fn same_place(a: &Path, b: &Path) -> bool {
    let whole = |p: &Path| {
        p.canonicalize().or_else(|_| {
            // Not there yet, but what it is in may be.
            let parent = p.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
            match (parent.canonicalize(), p.file_name()) {
                (Ok(parent), Some(name)) => Ok(parent.join(name)),
                _ => std::path::absolute(p),
            }
        })
    };
    a == b || matches!((whole(a), whole(b)), (Ok(a), Ok(b)) if a == b)
}

fn load_slot_1(gen: &WorldGen, mut held: HeldSlots) -> (Option<(SaveGame, Loaded)>, HeldSlots) {
    let files = world_files(1);
    match read_or_set_aside(&files, |files| read_whatever_seed(files, gen)) {
        Ok(loaded) => (loaded, held),
        Err(why) => {
            held.0[0] = Some(why);
            (None, held)
        }
    }
}

/// Holds the slots an old save not copied yet belongs in: a world saved there first would take its
/// place for good.
fn held_uncopied(slots: &[WorldFiles; SLOTS as usize], new: &Path, waiting: &[(String, PathBuf)]) -> HeldSlots {
    HeldSlots(std::array::from_fn(|i| {
        let (_, save) = waiting.iter().find(|(name, _)| slots[i].path() == new.join(name) && !slots[i].any())?;
        Some(format!("the old save {} is to be copied there, at the next start without --fresh or --save", save.display()))
    }))
}

/// Holds the slots with a world, in a run that loads none (`--fresh`): F5 would put the new world
/// in place of the player's.
fn hold_unloaded(slots: &[WorldFiles; SLOTS as usize], held: &mut HeldSlots) {
    for (slot, held) in slots.iter().zip(&mut held.0) {
        if held.is_none() && slot.any() {
            *held = Some(format!("{} is a world this run didn't load; pick an empty slot", slot.path().display()));
        }
    }
}

/// Logs what the copying came to, and holds the slots whose old save didn't make it.
fn held_by_copy(result: Result<Vec<(String, Outcome)>, String>, new: &Path) -> HeldSlots {
    let mut held = HeldSlots::default();
    let slot_of = |name: &str| (1..=SLOTS).find(|&s| WorldFiles::slot(&new.join("world"), s).path() == new.join(name));
    match result {
        Ok(outcomes) => {
            for (name, outcome) in outcomes {
                let (from, to) = (format!("{}/{name}.bvs", old::OLD), new.join(&name));
                match outcome {
                    Outcome::Copied { bytes } => info!("old save {from} copied to {} ({} KB, read back and compared); the old one stays as it is", to.display(), bytes / 1024),
                    Outcome::Taken => warn!("old save {from} not copied: {} is there already; both stay as they are", to.display()),
                    Outcome::Failed(e) => {
                        warn!("old save {from} could not be copied: {e}; it is tried again at the next start");
                        if let Some(slot) = slot_of(&name) {
                            held.0[slot as usize - 1] = Some(format!("the old save {from} could not be copied there: {e}"));
                        }
                    }
                }
            }
        }
        Err(e) => {
            warn!("could not look for old saves: {e}");
            for slot in 1..=SLOTS {
                // One with a world of its own takes no old save's place.
                if !WorldFiles::slot(&new.join("world"), slot).any() {
                    held.0[slot as usize - 1] = Some(format!("old saves may belong there: {e}"));
                }
            }
        }
    }
    held
}

/// A slot's world, as F9 reads it: only one of the seed being played.
pub(crate) fn read(files: &WorldFiles, gen: &WorldGen) -> Result<(SaveGame, Loaded), String> {
    files.known()?;
    let save = SaveGame::read(&files.state())?;
    let loaded = save.load(gen, WORLD_CHUNKS, &files.chunks())?;
    Ok((save, loaded))
}

/// What to tell of a world at `files` of another seed than `seed`: F9 can't load it, and a save
/// would replace it.
pub(crate) fn other_seed(files: &WorldFiles, seed: u32) -> Option<String> {
    let theirs = SaveGame::read(&files.state()).ok()?.seed;
    (theirs != seed).then(|| format!("a world of another seed, {theirs}, is there; start with --save {} to play it", files.path().display()))
}

/// The world at `files` by the seed it was made with, whichever `gen` gives new ones.
fn read_whatever_seed(files: &WorldFiles, gen: &WorldGen) -> Result<(SaveGame, Loaded), String> {
    files.known()?;
    let save = SaveGame::read(&files.state())?;
    let loaded = save.load(&gen.with_seed(save.seed), WORLD_CHUNKS, &files.chunks())?;
    Ok((save, loaded))
}

/// Reads the world at `files`, if there is one. One that won't load is moved aside, chunks and all
/// (a save to a slot not loaded this session wipes them). `Err`: it stays where it is and
/// must not be saved over.
fn read_or_set_aside<T>(files: &WorldFiles, read: impl FnOnce(&WorldFiles) -> Result<T, String>) -> Result<Option<T>, String> {
    if !files.any() {
        return Ok(None);
    }
    // A newer game's world is fine where it is.
    if let Err(newer) = files.known() {
        warn!("not loading the save: {newer}");
        return Err(newer);
    }
    let e = match read(files) {
        Ok(loaded) => return Ok(Some(loaded)),
        Err(e) => e,
    };
    match files.set_aside() {
        Ok(to) => {
            warn!("not loading the save: {e}; moved to {}", to.display());
            Ok(None)
        }
        Err(why) => {
            warn!("not loading the save: {e}; could not move it aside either: {why}");
            Err(format!("{} would not load ({e}) nor be moved aside ({why})", files.path().display()))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::persist::test_dir;

    #[test]
    fn a_world_that_will_not_load_is_moved_aside_whole() {
        let root = test_dir("start-aside");
        let files = WorldFiles::Folder(root.join("world"));
        assert_eq!(read_or_set_aside(&files, |_| Ok(1)), Ok(None), "nothing there");
        std::fs::create_dir_all(files.chunks().dir).unwrap();
        // Chunks without the file beside them are a player's too.
        std::fs::write(files.chunks().dir.join("r.0.0.bvr"), "x").unwrap();
        assert_eq!(read_or_set_aside::<u8>(&files, |_| Err("broken".into())), Ok(None));
        assert!(!files.any() && root.join("world.unloaded/chunks/r.0.0.bvr").exists());
        std::fs::remove_dir_all(root).unwrap();
    }

    /// Another seed in the generation file must not move the player's world aside.
    #[test]
    fn the_start_takes_a_world_of_another_seed() {
        let root = test_dir("start-seed");
        let files = WorldFiles::Folder(root.join("world"));
        std::fs::create_dir_all(files.chunks().dir).unwrap();
        let gen = WorldGen::default();
        let theirs = gen.with_seed(gen.seed + 1);
        SaveGame::capture(&theirs, WORLD_CHUNKS, Default::default(), Default::default(), &Default::default(), &[], 0.0).write(&files.state()).unwrap();
        assert_eq!(read_whatever_seed(&files, &gen).unwrap().0.seed, theirs.seed);
        assert!(read(&files, &gen).is_err(), "F9 stays in the world being played");
        assert!(other_seed(&files, gen.seed).unwrap().contains("--save"), "and F5 doesn't replace it");
        assert_eq!(other_seed(&files, theirs.seed), None);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_newer_world_stays_and_is_held() {
        let root = test_dir("start-newer");
        let files = WorldFiles::Folder(root.join("world"));
        std::fs::create_dir_all(files.path()).unwrap();
        std::fs::write(files.state(), "x").unwrap();
        std::fs::write(files.path().join("world.yaml"), "format: 99\n").unwrap();
        assert!(read_or_set_aside(&files, |_| Ok(1)).unwrap_err().contains("newer"));
        assert!(files.state().exists());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_run_that_copies_and_loads_nothing_leaves_both_worlds_their_place() {
        let new = test_dir("start-fresh");
        let slots: [WorldFiles; SLOTS as usize] = std::array::from_fn(|i| WorldFiles::slot(&new.join("world"), i as u8 + 1));
        std::fs::create_dir_all(slots[2].path()).unwrap();
        std::fs::write(slots[2].state(), "x").unwrap();
        let mut held = held_uncopied(&slots, &new, &[("world-2".into(), "saves/world-2.bvs".into())]);
        assert_eq!(held.0.iter().map(Option::is_some).collect::<Vec<_>>(), [false, true, false, false]);
        hold_unloaded(&slots, &mut held);
        assert_eq!(held.0.iter().map(Option::is_some).collect::<Vec<_>>(), [false, true, true, false]);
        std::fs::remove_dir_all(new).unwrap();
    }

    /// Else the old worlds are never copied, and once there is a new one of the name they never will be.
    #[test]
    fn a_folder_is_the_same_however_it_is_written() {
        let here = std::env::current_dir().unwrap();
        // `src` is there, `not-there` isn't.
        for name in ["src", "not-there"] {
            for other in [Path::new(".").join(name), here.join(name), here.join("src/..").join(name), format!("{name}/").into()] {
                assert!(same_place(&other, Path::new(name)), "{}", other.display());
            }
            assert!(!same_place(&here.join("docs").join(name), Path::new(name)));
        }
        assert!(!same_place(Path::new("src"), Path::new("docs")));
    }

    /// `--fresh --save PATH`: the world there wasn't loaded either.
    #[test]
    fn a_named_world_not_loaded_is_held() {
        let root = test_dir("start-named");
        let slots: [WorldFiles; SLOTS as usize] = std::array::from_fn(|i| WorldFiles::slot(&root.join("w.bvs"), i as u8 + 1));
        std::fs::write(slots[0].state(), "x").unwrap();
        let mut held = HeldSlots::default();
        hold_unloaded(&slots, &mut held);
        assert_eq!(held.0.iter().map(Option::is_some).collect::<Vec<_>>(), [true, false, false, false]);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_failed_copy_holds_its_slot_only() {
        let new = Path::new("data/saves");
        let held = held_by_copy(Ok(vec![("world-3".into(), Outcome::Failed("full".into())), ("mine".into(), Outcome::Failed("full".into())), ("world".into(), Outcome::Taken)]), new);
        assert_eq!(held.0.iter().map(Option::is_some).collect::<Vec<_>>(), [false, false, true, false]);
        let nowhere = test_dir("start-held");
        assert!(held_by_copy(Err("no".into()), &nowhere).0.iter().all(Option::is_some));
    }
}
