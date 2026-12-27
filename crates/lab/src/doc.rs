//! A YAML file being worked on: what it says, what was changed since, and what happens on disk
//! meanwhile. It is written only when asked.

use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime},
};

/// The values of a text and what to warn of, or why it can't be read at all.
type Read<T> = Result<(T, Vec<String>), String>;

/// How a kind of file is read and written.
pub struct Format<T> {
    pub parse: fn(&str) -> Read<T>,
    pub write: fn(&T) -> String,
}

pub struct Doc<T> {
    pub value: T,
    /// As the file has it.
    pub saved: T,
    pub path: PathBuf,
    /// What there is to tell of the file.
    pub said: Vec<String>,
    /// The file was changed by something else while there were changes here.
    pub clash: bool,
    format: Format<T>,
    /// The file's text and its time and size when last looked at.
    text: Option<String>,
    seen: Option<(SystemTime, u64)>,
    looked: Instant,
}

/// How often the file is looked at.
const EVERY: Duration = Duration::from_millis(400);

impl<T: Clone + PartialEq> Doc<T> {
    /// The file at `path`, or `default` if it can't be read.
    pub fn open(path: &Path, format: Format<T>, default: T) -> Doc<T> {
        let mut doc = Doc { value: default.clone(), saved: default, path: path.into(), said: Vec::new(), clash: false, format, text: None, seen: None, looked: Instant::now() };
        doc.reload();
        doc
    }

    pub fn changed(&self) -> bool {
        self.value != self.saved
    }

    /// Reads the file again; changes made here are lost. One that can't be read changes nothing.
    pub fn reload(&mut self) {
        self.clash = false;
        self.seen = stamp(&self.path);
        let text = std::fs::read_to_string(&self.path).map_err(|e| e.to_string());
        self.text = text.clone().ok();
        let read = text.and_then(|t| (self.format.parse)(&t));
        match read {
            Ok((value, warnings)) => {
                (self.value, self.saved) = (value.clone(), value);
                self.said = warnings;
            }
            Err(e) => self.said = vec![format!("{}: {e}. The values here are as they were", self.path.display())],
        }
    }

    /// Another file instead, if it can be read.
    pub fn load(&mut self, path: &Path) {
        match std::fs::read_to_string(path).map_err(|e| e.to_string()).and_then(|t| (self.format.parse)(&t)) {
            Ok(_) => {
                self.path = path.into();
                self.reload();
            }
            Err(e) => self.said = vec![format!("{}: {e}", path.display())],
        }
    }

    /// Writes the values to `path`, which is the file from then on.
    pub fn save(&mut self, path: &Path) {
        let text = (self.format.write)(&self.value);
        // Whole or not at all: the game may be reading it.
        let beside = path.with_extension("yaml.new");
        let written = std::fs::write(&beside, &text).and_then(|()| std::fs::rename(&beside, path));
        if let Err(e) = written {
            let _ = std::fs::remove_file(&beside);
            self.said = vec![format!("{}: could not be written: {e}", path.display())];
            return;
        }
        self.path = path.into();
        self.saved = self.value.clone();
        (self.text, self.seen, self.clash) = (Some(text), stamp(path), false);
        self.said = vec![format!("Saved {}", path.display())];
    }

    /// Looks whether the file was changed by something else: reads it again if nothing is lost
    /// by that, else says so by `clash`. Whether the values changed.
    pub fn look(&mut self) -> bool {
        if self.looked.elapsed() < EVERY {
            return false;
        }
        self.looked = Instant::now();
        let stamp = stamp(&self.path);
        // (While an editor writes it, it may be gone for a moment.)
        if stamp == self.seen || stamp.is_none() {
            return false;
        }
        self.seen = stamp;
        let text = std::fs::read_to_string(&self.path).ok();
        if text == self.text {
            return false;
        }
        if self.changed() {
            self.text = text;
            self.clash = true;
            return false;
        }
        self.reload();
        true
    }
}

fn stamp(path: &Path) -> Option<(SystemTime, u64)> {
    let about = std::fs::metadata(path).ok()?;
    Some((about.modified().ok()?, about.len()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use atlas_files::generation;
    use atlas_world::generator::Params;

    const FORMAT: Format<Params> = Format { parse: generation::parse, write: generation::text };

    fn file(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("atlas-lab-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("world.yaml")
    }

    fn look(doc: &mut Doc<Params>) -> bool {
        doc.looked = Instant::now().checked_sub(EVERY * 2).unwrap();
        doc.look()
    }

    #[test]
    fn a_file_changed_on_disk_is_read_again_unless_that_loses_something() {
        let path = file("disk");
        std::fs::write(&path, "world: { seed: 5 }\n").unwrap();
        let mut doc = Doc::open(&path, FORMAT, Params::default());
        assert_eq!((doc.value.world.seed, doc.changed(), look(&mut doc)), (5, false, false));
        std::fs::write(&path, "world: { seed: 77 }\n").unwrap();
        assert!(look(&mut doc));
        assert_eq!(doc.value.world.seed, 77);
        // With a change here it is only said.
        doc.value.land.hill_height = 20.0;
        std::fs::write(&path, "world: { seed: 888 }\n").unwrap();
        assert!(!look(&mut doc) && doc.clash);
        assert_eq!((doc.value.world.seed, doc.value.land.hill_height), (77, 20.0));
        doc.reload();
        assert_eq!((doc.value.world.seed, doc.clash, doc.changed()), (888, false, false));
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn nothing_is_written_but_by_saving_and_the_game_reads_that() {
        let path = file("save");
        let shipped = concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/world/generation.yaml");
        let before = std::fs::read_to_string(shipped).unwrap();
        let mut doc = Doc::open(Path::new(shipped), FORMAT, Params::default());
        assert!(doc.said.is_empty(), "{:?}", doc.said);
        doc.value.world.seed = 4242;
        doc.value.land.roughness = (0.5, 2.25);
        doc.save(&path);
        assert!(!doc.changed() && !look(&mut doc) && doc.path == path);
        let (read, warnings) = generation::read(&path);
        assert_eq!((read, warnings), (doc.value, vec![]));
        assert_eq!(std::fs::read_to_string(shipped).unwrap(), before);
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_broken_file_changes_nothing() {
        let path = file("broken");
        std::fs::write(&path, "world: { seed: 5 }\n").unwrap();
        let mut doc = Doc::open(&path, FORMAT, Params::default());
        std::fs::write(&path, "world: { seed: \n - [").unwrap();
        look(&mut doc);
        assert_eq!((doc.value.world.seed, doc.said.len()), (5, 1));
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }
}
