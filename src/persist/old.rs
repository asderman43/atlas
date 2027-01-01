//! Saves from before `data/`: each `saves/<name>.bvs` with `<name>.regions/` is
//! copied to `data/saves/<name>/` at the first start. The old folder is only read.
//!
//! A copy is made as `<name>.copying-<process>/`, every file forced to disk, read back and
//! compared, and only then given its name. So a folder under its own name is
//! whole; one cut off is thrown away and made again. `copied.txt` lists the names
//! dealt with: without it, a world deleted later would come back.

use std::{io::Write, path::{Path, PathBuf}, time::{Duration, Instant}};

use atlas_world::{regions::Regions, save::SaveGame};

use super::files::{with_suffix, WorldFiles};

/// Where saves were.
pub(crate) const OLD: &str = "saves";

/// The names dealt with, in the new folder, one a line.
const LIST: &str = "copied.txt";

/// What came of one old save.
#[derive(Debug, PartialEq)]
pub(crate) enum Outcome {
    Copied { bytes: u64 },
    /// The new folder has a world of that name already: it stays, and so does the old one.
    Taken,
    Failed(String),
}

/// Copies the worlds of `old` not dealt with yet into `new`, telling `progress` which. By name.
/// `Err`: whether there are any couldn't be found out.
pub(crate) fn copy_all(old: &Path, new: &Path, mut progress: impl FnMut(&str)) -> Result<Vec<(String, Outcome)>, String> {
    let list = new.join(LIST);
    let mut out = Vec::new();
    for (name, save) in pending(old, new)? {
        let to = new.join(&name);
        let outcome = if to.exists() {
            Outcome::Taken
        } else {
            progress(&name);
            match copy(&save, &to) {
                Ok(bytes) => Outcome::Copied { bytes },
                // Another start of the game was quicker.
                Err(_) if to.exists() => Outcome::Taken,
                Err(e) => Outcome::Failed(e),
            }
        };
        if !matches!(outcome, Outcome::Failed(_)) {
            // Not written: it is looked at again next time, and is then `Taken`.
            let _ = note(&list, &name);
        }
        out.push((name, outcome));
    }
    Ok(out)
}

/// The old saves not dealt with yet, by name, with their files. One dealt with but written since,
/// by a game from before `data/`, is not taken again (the player may have gone on from the copy):
/// a warning says so.
pub(crate) fn pending(old: &Path, new: &Path) -> Result<Vec<(String, PathBuf)>, String> {
    let entries = match std::fs::read_dir(old) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(format!("{}: {e}", old.display())),
    };
    let mut saves: Vec<PathBuf> = Vec::new();
    for entry in entries {
        let path = entry.map_err(|e| format!("{}: {e}", old.display()))?.path();
        if path.extension().is_some_and(|e| e == "bvs") && path.is_file() {
            saves.push(path);
        }
    }
    saves.sort_by_key(|p| p.file_stem().map(|s| s.to_os_string()));
    let list = new.join(LIST);
    let done = match std::fs::read_to_string(&list) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(format!("{}: {e}", list.display())),
    };
    let mut out = Vec::new();
    for save in saves {
        let Some(name) = save.file_stem().map(|s| s.to_string_lossy().into_owned()) else { continue };
        if !done.lines().any(|l| l == name) {
            out.push((name, save));
        } else if written(&save) > written(&list) {
            bevy::log::warn!("{} was saved to by an older atlas after it was copied; that is not in {}. To play it: --save {}", save.display(), new.join(&name).display(), save.display());
        }
    }
    Ok(out)
}

fn written(file: &Path) -> Option<std::time::SystemTime> {
    std::fs::metadata(file).and_then(|m| m.modified()).ok()
}

fn note(list: &Path, name: &str) -> std::io::Result<()> {
    std::fs::create_dir_all(list.parent().unwrap_or(Path::new("")))?;
    writeln!(std::fs::OpenOptions::new().create(true).append(true).open(list)?, "{name}")
}

/// Copies one old save to the folder `to`, which isn't there. Its size.
fn copy(save: &Path, to: &Path) -> Result<u64, String> {
    clear_cut_off(to);
    // One of its own for each running game: two may start at once.
    let half = with_suffix(to, &format!(".copying-{}", std::process::id()));
    let copied = copy_through(save, &half, to);
    if copied.is_err() {
        let _ = std::fs::remove_dir_all(&half);
    }
    copied
}

/// Throws away what cut-off copies to `to` left. One of another process may still be going on, so
/// only after a day.
pub(super) fn clear_cut_off(to: &Path) {
    let old = |p: &Path| written(p).and_then(|t| t.elapsed().ok()).is_some_and(|age| age > Duration::from_secs(24 * 3600));
    // As earlier builds named it.
    let mut left = vec![with_suffix(to, ".copying")];
    let ours = with_suffix(to, ".copying-");
    for path in to.parent().and_then(|dir| std::fs::read_dir(dir).ok()).into_iter().flatten().flatten().map(|e| e.path()) {
        if path.to_string_lossy().starts_with(&*ours.to_string_lossy()) && old(&path) {
            left.push(path);
        }
    }
    for path in left {
        let _ = std::fs::remove_dir_all(path);
    }
}

/// Copies to `half`, which then gets the name `to`.
fn copy_through(save: &Path, half: &Path, to: &Path) -> Result<u64, String> {
    let at = |p: &Path, e: std::io::Error| format!("{}: {e}", p.display());
    if half.exists() {
        std::fs::remove_dir_all(half).map_err(|e| at(half, e))?;
    }
    let world = WorldFiles::Folder(half.to_path_buf());
    let chunks = world.chunks().dir;
    std::fs::create_dir_all(&chunks).map_err(|e| at(&chunks, e))?;
    let mut bytes = copy_file(save, &world.state())?;
    let mut made = vec![world.state()];
    // A save cut off left its chunks under `.old` (`Regions::write`): read them there, move nothing.
    let regions = Regions::beside(save).dir;
    let aside = with_suffix(&regions, ".old");
    let from = if !regions.exists() && aside.exists() { aside } else { regions };
    if from.exists() {
        for (copy, size) in copy_regions(&from, &chunks)? {
            bytes += size;
            made.push(copy);
        }
    }
    // An unreadable save is copied as it is: loading says what is wrong with it.
    if let Ok(game) = SaveGame::read(save) {
        let saved = std::fs::metadata(save).and_then(|m| m.modified()).unwrap_or(std::time::SystemTime::now());
        let name = to.file_name().map_or("world".into(), |n| n.to_string_lossy());
        world.describe_as(&name, game.seed, &crate::dev::record::utc(saved, " ", ":"))?;
        made.push(half.join("world.yaml"));
    }
    // All that was copied is there, and nothing else.
    let mut there = Vec::new();
    for dir in [half, &chunks] {
        for entry in std::fs::read_dir(dir).map_err(|e| at(dir, e))? {
            there.push(entry.map_err(|e| at(dir, e))?.path());
        }
    }
    there.retain(|p| *p != chunks);
    made.sort();
    there.sort();
    if made != there {
        return Err(format!("{}: {} files are there, {} were copied", half.display(), there.len(), made.len()));
    }
    rename_new(half, to)?;
    Ok(bytes)
}

/// Gives the finished copy `half` the name `to`, which isn't taken.
pub(super) fn rename_new(half: &Path, to: &Path) -> Result<(), String> {
    // On Windows a virus scanner may have one of the new files open for a moment.
    let until = Instant::now() + Duration::from_secs(3);
    while let Err(e) = std::fs::rename(half, to) {
        if to.exists() || Instant::now() > until {
            return Err(format!("{}: {e}", to.display()));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Ok(())
}

/// Copies the region files of `from` into `to`, which is there, as [`copy_file`] does. The copies
/// and their sizes.
pub(super) fn copy_regions(from: &Path, to: &Path) -> Result<Vec<(PathBuf, u64)>, String> {
    let at = |e: std::io::Error| format!("{}: {e}", from.display());
    let mut out = Vec::new();
    for entry in std::fs::read_dir(from).map_err(at)? {
        let file = entry.map_err(at)?.path();
        if file.extension().is_some_and(|e| e == "bvr") {
            let copy = to.join(file.file_name().expect("a listed file has a name"));
            let size = copy_file(&file, &copy)?;
            out.push((copy, size));
        }
    }
    Ok(out)
}

/// Copies a file, forces it to disk, reads it back and compares. Its size.
pub(super) fn copy_file(from: &Path, to: &Path) -> Result<u64, String> {
    let at = |p: &Path, e: std::io::Error| format!("{}: {e}", p.display());
    let bytes = std::fs::read(from).map_err(|e| at(from, e))?;
    let mut file = std::fs::File::create(to).map_err(|e| at(to, e))?;
    file.write_all(&bytes).and_then(|_| file.sync_all()).map_err(|e| at(to, e))?;
    drop(file);
    if std::fs::read(to).map_err(|e| at(to, e))? != bytes {
        return Err(format!("{}: reads back differently from {}", to.display(), from.display()));
    }
    Ok(bytes.len() as u64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::persist::test_dir;
    use std::collections::BTreeMap;

    /// Every file under `dir` with what it holds.
    fn files(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
        let mut out = BTreeMap::new();
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                out.extend(files(&path));
            } else {
                out.insert(path.clone(), std::fs::read(&path).unwrap());
            }
        }
        out
    }

    /// An old folder with worlds of these names, two region files each.
    fn old_saves(root: &Path, names: &[&str]) -> PathBuf {
        let old = root.join("saves");
        for name in names {
            let regions = old.join(format!("{name}.regions"));
            std::fs::create_dir_all(&regions).unwrap();
            std::fs::write(old.join(format!("{name}.bvs")), format!("state of {name}")).unwrap();
            for r in ["r.0.0.bvr", "r.-1.0.bvr"] {
                std::fs::write(regions.join(r), format!("{r} of {name}")).unwrap();
            }
        }
        old
    }

    fn whole(new: &Path, name: &str) {
        let dir = new.join(name);
        assert_eq!(std::fs::read_to_string(dir.join("world.bvs")).unwrap(), format!("state of {name}"));
        for r in ["r.0.0.bvr", "r.-1.0.bvr"] {
            assert_eq!(std::fs::read_to_string(dir.join("chunks").join(r)).unwrap(), format!("{r} of {name}"));
        }
        assert!(!with_suffix(&dir, ".copying").exists());
    }

    #[test]
    fn old_saves_are_copied_once_and_left_as_they_are() {
        let root = test_dir("copy");
        let (old, new) = (old_saves(&root, &["world", "world-2"]), root.join("data/saves"));
        let before = files(&old);
        let mut told = Vec::new();
        let out = copy_all(&old, &new, |n| told.push(n.to_string())).unwrap();
        assert!(out.len() == 2 && out.iter().all(|(_, o)| matches!(o, Outcome::Copied { bytes } if *bytes > 0)), "{out:?}");
        assert_eq!(told, ["world", "world-2"]);
        whole(&new, "world");
        whole(&new, "world-2");
        assert_eq!(files(&old), before);
        // Not again, even once the player has deleted one.
        assert_eq!(pending(&old, &new), Ok(vec![]));
        std::fs::remove_dir_all(new.join("world")).unwrap();
        assert_eq!(copy_all(&old, &new, |_| {}), Ok(vec![]));
        assert!(!new.join("world").exists());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_copy_cut_off_is_made_again() {
        let root = test_dir("cut");
        let (old, new) = (old_saves(&root, &["world"]), root.join("data/saves"));
        std::fs::create_dir_all(new.join("world.copying/chunks")).unwrap();
        std::fs::write(new.join("world.copying/world.bvs"), "sta").unwrap();
        std::fs::write(new.join("world.copying/chunks/r.9.9.bvr"), "not of this world").unwrap();
        let out = copy_all(&old, &new, |_| {}).unwrap();
        assert!(matches!(out[..], [(_, Outcome::Copied { .. })]), "{out:?}");
        whole(&new, "world");
        assert!(!new.join("world/chunks/r.9.9.bvr").exists());
        std::fs::remove_dir_all(root).unwrap();
    }

    /// Two games started at once: neither touches the other's half, and it is no reason to hold the
    /// slot that the other was quicker.
    #[test]
    fn another_start_copying_at_once_is_left_alone() {
        let root = test_dir("twice");
        let (old, new) = (old_saves(&root, &["world"]), root.join("data/saves"));
        let theirs = new.join("world.copying-0");
        std::fs::create_dir_all(&theirs).unwrap();
        std::fs::write(theirs.join("world.bvs"), "sta").unwrap();
        let out = copy_all(&old, &new, |_| {}).unwrap();
        assert!(matches!(out[..], [(_, Outcome::Copied { .. })]), "{out:?}");
        assert_eq!(std::fs::read_to_string(theirs.join("world.bvs")).unwrap(), "sta");
        std::fs::remove_file(new.join(LIST)).unwrap();
        std::fs::remove_dir_all(new.join("world")).unwrap();
        // It gets there while ours is being made. (The renaming tries for up to 3 s.)
        let out = copy_all(&old, &new, |_| {
            std::fs::create_dir_all(new.join("world")).unwrap();
            std::fs::write(new.join("world/world.bvs"), "theirs").unwrap();
        }).unwrap();
        assert_eq!(out, [("world".into(), Outcome::Taken)]);
        assert_eq!(std::fs::read_to_string(new.join("world/world.bvs")).unwrap(), "theirs");
        assert!(!new.join(format!("world.copying-{}", std::process::id())).exists());
        std::fs::remove_dir_all(root).unwrap();
    }

    /// The copy says its own name, not the one it had while it was made.
    #[test]
    fn a_copied_world_has_its_name() {
        let root = test_dir("name");
        let old = root.join("saves");
        std::fs::create_dir_all(&old).unwrap();
        let game = SaveGame::capture(&atlas_world::generator::WorldGen::default(), crate::terrain::window::WORLD_CHUNKS, Default::default(), Default::default(), &Default::default(), &[], 0.0);
        game.write(&old.join("world.bvs")).unwrap();
        copy_all(&old, &root.join("new"), |_| {}).unwrap();
        let text = std::fs::read_to_string(root.join("new/world/world.yaml")).unwrap();
        assert!(text.contains("name: \"world\"\n"), "{text}");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_new_world_of_the_same_name_stays() {
        let root = test_dir("taken");
        let (old, new) = (old_saves(&root, &["world", "world-2"]), root.join("data/saves"));
        std::fs::create_dir_all(new.join("world")).unwrap();
        std::fs::write(new.join("world/world.bvs"), "the new one").unwrap();
        let (kept, before) = (files(&new), files(&old));
        let out = copy_all(&old, &new, |_| {}).unwrap();
        assert_eq!(out[0], ("world".into(), Outcome::Taken));
        whole(&new, "world-2");
        for (path, bytes) in kept {
            assert_eq!(std::fs::read(&path).unwrap(), bytes, "{}", path.display());
        }
        assert_eq!(files(&old), before);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_copy_that_fails_leaves_no_world_and_is_tried_again() {
        let root = test_dir("fails");
        let (old, new) = (old_saves(&root, &["world"]), root.join("data/saves"));
        // A folder where a region file should be can't be read as one.
        std::fs::create_dir_all(old.join("world.regions/r.1.1.bvr")).unwrap();
        let out = copy_all(&old, &new, |_| {}).unwrap();
        assert!(matches!(out[..], [(_, Outcome::Failed(_))]), "{out:?}");
        assert!(!new.join("world").exists());
        std::fs::remove_dir(old.join("world.regions/r.1.1.bvr")).unwrap();
        assert!(matches!(copy_all(&old, &new, |_| {}).unwrap()[..], [(_, Outcome::Copied { .. })]));
        whole(&new, "world");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn chunks_an_interrupted_old_save_moved_aside_are_found() {
        let root = test_dir("recover");
        let (old, new) = (old_saves(&root, &["world"]), root.join("data/saves"));
        std::fs::rename(old.join("world.regions"), old.join("world.regions.old")).unwrap();
        let before = files(&old);
        copy_all(&old, &new, |_| {}).unwrap();
        whole(&new, "world");
        assert_eq!(files(&old), before);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn no_old_folder_is_nothing_to_do() {
        let root = test_dir("none");
        assert_eq!(copy_all(&root.join("saves"), &root.join("data/saves"), |_| {}), Ok(vec![]));
        assert!(!root.join("data").exists());
    }
}
