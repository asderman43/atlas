use std::collections::BTreeMap;

use atlas_world::generator::WorldGen;

use super::*;
use crate::persist::{files::FORMAT, start, test_dir};

/// Every file and folder under `dir`, by its place there, a file with what it holds.
fn tree(dir: &Path) -> BTreeMap<PathBuf, Option<Vec<u8>>> {
    fn walk(root: &Path, dir: &Path, out: &mut BTreeMap<PathBuf, Option<Vec<u8>>>) {
        for path in std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()) {
            let name = path.strip_prefix(root).unwrap().to_path_buf();
            if path.is_dir() {
                out.insert(name, None);
                walk(root, &path, out);
            } else {
                out.insert(name, Some(std::fs::read(&path).unwrap()));
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(dir, dir, &mut out);
    out
}

/// A world of the old resolution at `files` (`regions/before/tests.rs` says what is in it).
fn old_world(files: &WorldFiles) {
    let from = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/crates/world/tests-data/before-half"));
    std::fs::create_dir_all(files.chunks().dir).unwrap();
    std::fs::copy(from.join("world.bvs"), files.state()).unwrap();
    std::fs::copy(from.join("v2/r.0.-1.bvr"), files.chunks().dir.join("r.0.-1.bvr")).unwrap();
    if let WorldFiles::Folder(dir) = files {
        std::fs::write(dir.join("world.yaml"), "name: \"w\"\nformat: 1\n").unwrap();
    }
}

/// Saves the world at `files` back whole, as the first save after loading it does.
fn load_and_save(files: &WorldFiles) -> Result<(), String> {
    let (save, loaded) = start::read(files, &WorldGen::default())?;
    let saved = loaded.edits.saved();
    let chunks = saved.keys().map(|c| (c, saved.get(c).unwrap().clone())).collect();
    write_world(files, &save, chunks, true)
}

#[test]
fn an_old_world_is_copied_before_the_first_save_over_it() {
    let root = test_dir("before-half");
    for (files, copy) in [
        (WorldFiles::Folder(root.join("w")), root.join("w/before-half")),
        (WorldFiles::Beside(root.join("f.bvs")), root.join("f.before-half")),
    ] {
        old_world(&files);
        let old = [std::fs::read(files.state()).unwrap(), std::fs::read(files.chunks().dir.join("r.0.-1.bvr")).unwrap()];
        let yaml = std::fs::read(files.path().join("world.yaml")).ok();
        let (_, before) = start::read(&files, &WorldGen::default()).unwrap();
        assert!(before.upgraded);
        load_and_save(&files).unwrap();

        let (state, chunks) = match &files {
            WorldFiles::Folder(_) => (copy.join("world.bvs"), copy.join("chunks")),
            WorldFiles::Beside(_) => (copy.join("f.bvs"), copy.join("f.regions")),
        };
        assert_eq!([std::fs::read(state).unwrap(), std::fs::read(chunks.join("r.0.-1.bvr")).unwrap()], old);
        assert_eq!(std::fs::read(copy.join("world.yaml")).ok(), yaml);
        assert_eq!(tree(&copy).len(), if yaml.is_some() { 4 } else { 3 }, "{:?}", tree(&copy).keys());

        // What was written loads, as today's.
        let (_, after) = start::read(&files, &WorldGen::default()).unwrap();
        assert!(!after.upgraded);
        assert!(!files.chunks().holds_before_half().unwrap());
        assert_eq!(after.edits.saved().len(), 1);
        for c in after.edits.saved().keys() {
            assert_eq!(after.edits.saved().get(c), before.edits.saved().get(c));
        }
        if let WorldFiles::Folder(dir) = &files {
            let yaml = std::fs::read_to_string(dir.join("world.yaml")).unwrap();
            assert!(yaml.contains(&format!("\nformat: {FORMAT}\n")), "{yaml}");
        }
        // Once.
        let kept = tree(&copy);
        load_and_save(&files).unwrap();
        assert_eq!(tree(&copy), kept);
        assert!(!with_suffix(&copy, "-2").exists());
    }
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_copy_that_fails_saves_nothing() {
    let root = test_dir("before-half-fails");
    let files = WorldFiles::Folder(root.join("w"));
    old_world(&files);
    // A file where the copy is to be made.
    std::fs::write(root.join(format!("w/before-half.copying-{}", std::process::id())), "in the way").unwrap();
    let before = tree(&root);
    let e = load_and_save(&files).unwrap_err();
    assert!(e.contains("nothing was saved"), "{e}");
    assert_eq!(tree(&root), before);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_cut_off_copy_and_one_made_before_are_left_whole() {
    let root = test_dir("before-half-cut");
    let files = WorldFiles::Folder(root.join("w"));
    old_world(&files);
    let old = std::fs::read(files.chunks().dir.join("r.0.-1.bvr")).unwrap();
    // Cut off: by this process, and by another.
    let ours = format!("w/before-half.copying-{}", std::process::id());
    for half in [ours.as_str(), "w/before-half.copying-0"] {
        std::fs::create_dir_all(root.join(half).join("chunks")).unwrap();
        std::fs::write(root.join(half).join("chunks/r.9.9.bvr"), "half").unwrap();
    }
    // And a save cut off with the chunks moved aside.
    std::fs::rename(files.chunks().dir, root.join("w/chunks.old")).unwrap();
    load_and_save(&files).unwrap();
    assert_eq!(tree(&root.join("w/before-half/chunks")), BTreeMap::from([(PathBuf::from("r.0.-1.bvr"), Some(old.clone()))]));
    assert!(!root.join(&ours).exists());

    // The same old world there again, as after a save that failed once the copy was made: that will do.
    let first = tree(&root.join("w/before-half"));
    old_world(&files);
    load_and_save(&files).unwrap();
    assert_eq!(tree(&root.join("w/before-half")), first);
    assert!(!root.join("w/before-half-2").exists());
    // Another: the first copy stays as it is.
    old_world(&files);
    std::fs::write(root.join("w/world.yaml"), "name: \"other\"\nformat: 1\n").unwrap();
    load_and_save(&files).unwrap();
    assert_eq!(tree(&root.join("w/before-half")), first);
    assert_eq!(std::fs::read(root.join("w/before-half-2/chunks/r.0.-1.bvr")).unwrap(), old);
    std::fs::remove_dir_all(root).unwrap();
}

/// A save from before `data/` copied there has files of the old resolution: its folder says so, or the
/// older game, which can read them, would refuse it, and the copy of it too.
#[test]
fn an_old_save_copied_says_it_is_old() {
    let root = test_dir("before-half-old");
    std::fs::create_dir_all(root.join("saves")).unwrap();
    old_world(&WorldFiles::Beside(root.join("saves/world.bvs")));
    old::copy_all(&root.join("saves"), &root.join("new"), |_| {}).unwrap();
    let files = WorldFiles::Folder(root.join("new/world"));
    let format = |dir: &str| std::fs::read_to_string(root.join(dir).join("world.yaml")).unwrap().lines().find_map(|l| l.strip_prefix("format: ").map(str::to_string)).unwrap();
    assert_eq!(format("new/world"), "1");
    load_and_save(&files).unwrap();
    assert_eq!((format("new/world"), format("new/world/before-half")), (FORMAT.to_string(), "1".into()));
    std::fs::remove_dir_all(root).unwrap();
}
