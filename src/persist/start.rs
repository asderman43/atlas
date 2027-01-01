//! The save at start-up: slot 1 read. What can't be loaded is moved aside, so that no save writes over it; where that
//! fails too, the slot is held: nothing is saved to it this time.

use bevy::prelude::*;

use atlas_world::{generator::WorldGen, save::{Loaded, SaveGame}};

use super::{files::WorldFiles, saves_enabled, world_files, SLOTS};
use crate::terrain::window::WORLD_CHUNKS;

/// Slots not to be saved to this time, and why: what is on disk there would be lost.
#[derive(Resource, Clone, Debug, Default, PartialEq)]
pub(crate) struct HeldSlots(pub(crate) [Option<String>; SLOTS as usize]);

/// Slot 1's world, if there is one to load, and the slots held.
pub(crate) fn load_at_start(gen: &WorldGen) -> (Option<(SaveGame, Loaded)>, HeldSlots) {
    let mut held = HeldSlots::default();
    if !saves_enabled() {
        // `--save`'s world too: it was named, but not loaded.
        hold_unloaded(&std::array::from_fn(|i| world_files(i as u8 + 1)), &mut held);
        return (None, held);
    }
    let files = world_files(1);
    match read_or_set_aside(&files, |files| read(files, gen)) {
        Ok(loaded) => (loaded, held),
        Err(why) => {
            held.0[0] = Some(why);
            (None, held)
        }
    }
}

/// Holds the slots with a world, in a run that loads none (`--fresh`): F5 would put the new world
/// in place of the player's.
fn hold_unloaded(slots: &[WorldFiles; SLOTS as usize], held: &mut HeldSlots) {
    for (slot, held) in slots.iter().zip(&mut held.0) {
        if slot.any() {
            *held = Some(format!("{} is a world this run didn't load; pick an empty slot", slot.path().display()));
        }
    }
}

/// A slot's world, as F9 and the start read it.
pub(crate) fn read(files: &WorldFiles, gen: &WorldGen) -> Result<(SaveGame, Loaded), String> {
    files.known()?;
    let save = SaveGame::read(&files.state())?;
    let loaded = save.load(gen, WORLD_CHUNKS, &files.chunks())?;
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
}
