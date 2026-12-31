//! The config files, `data/config/*.yaml`: written once with every option of
//! their group, its default and a comment, then only read.
//!
//! What a file says never stops the game: a value that won't do is a warning and
//! the default, a file that can't be read is a warning and the defaults for all
//! of it, and it is never written over.

use std::{io::Write, path::Path};

use saphyr_parser::{Event, Parser};

use super::options::{Group, Opt, OPTIONS};

/// One `name: value` line of a file.
#[derive(Debug, PartialEq)]
pub struct Line {
    pub at: usize,
    pub name: String,
    pub value: String,
}

/// The `name: value` pairs of a YAML text, with their lines; `Err` with the line where it breaks.
/// Only one level: a value that is itself a list or a table is an error too.
pub fn pairs(text: &str) -> Result<Vec<Line>, String> {
    // Notepad may put one there.
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut out = Vec::new();
    let mut name: Option<(usize, String)> = None;
    let mut inside = false;
    for event in Parser::new_from_str(text) {
        let (event, span) = event.map_err(|e| format!("line {}: {}", e.marker().line(), e.info()))?;
        let at = span.start.line();
        match event {
            Event::MappingStart(..) if !inside => inside = true,
            Event::Scalar(v, ..) if inside => match name.take() {
                None => name = Some((at, v.into_owned())),
                Some((at, name)) => out.push(Line { at, name, value: v.into_owned() }),
            },
            // An empty file is a lone empty scalar, or nothing.
            Event::Scalar(v, ..) if v.is_empty() => {}
            Event::Scalar(..) | Event::MappingStart(..) | Event::SequenceStart(..) | Event::Alias(..) => {
                return Err(format!("line {at}: expected lines of name: value"));
            }
            _ => {}
        }
    }
    Ok(out)
}

/// Reads the files of `dir`, writing those that are missing. Values by option name, and what to
/// tell: warnings, and which files were made.
pub fn read_all(dir: &Path) -> (Vec<(&'static str, String)>, Vec<String>) {
    let mut values = Vec::new();
    let mut warnings = Vec::new();
    for (group, name) in Group::ALL.into_iter().filter_map(|g| Some((g, g.file()?))) {
        let path = dir.join(name);
        match std::fs::read(&path) {
            Ok(bytes) => {
                let lines = String::from_utf8(bytes).map_err(|_| "it isn't UTF-8 text".to_string()).and_then(|t| pairs(&t));
                match lines {
                    Ok(lines) => read_group(group, &path, lines, &mut values, &mut warnings),
                    Err(e) => warnings.push(format!("{}: {e}. Using the defaults for all of it; the file is left as it is", path.display())),
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                if let Err(e) = write_new(&path, &default_text(group)) {
                    warnings.push(format!("{}: could not write it: {e}", path.display()));
                }
            }
            Err(e) => warnings.push(format!("{}: {e}. Using the defaults", path.display())),
        }
    }
    (values, warnings)
}

fn read_group(group: Group, path: &Path, lines: Vec<Line>, values: &mut Vec<(&'static str, String)>, warnings: &mut Vec<String>) {
    let known: Vec<&'static Opt> = OPTIONS.iter().filter(|o| o.group == group).collect();
    for Line { at, name, value } in lines {
        let place = format!("{} line {at}", path.display());
        let Some(option) = known.iter().find(|o| o.key() == name) else {
            let near = super::launch::nearest(&name, known.iter().map(|o| (o.key(), o.key())));
            warnings.push(format!("{place}: unknown option {name}{}", near.map_or(String::new(), |n| format!("; did you mean {n}?"))));
            continue;
        };
        if let Err(expected) = (option.check)(&value) {
            warnings.push(format!("{place}: {name}: \"{value}\" won't do: {expected}. Using {}", option.default));
            continue;
        }
        if values.iter().any(|(n, _)| *n == option.name) {
            warnings.push(format!("{place}: {name} is there twice; the first counts"));
            continue;
        }
        values.push((option.name, value));
    }
}

/// A group's file as first written.
fn default_text(group: Group) -> String {
    let mut out = String::from("# Read when atlas starts. A line left out takes the default; delete the file to get it back whole.\n");
    for o in OPTIONS.iter().filter(|o| o.group == group) {
        out += &format!("\n# {}\n{}: {}\n", o.help, o.key(), o.default);
    }
    out
}

/// Writes a file that isn't there yet; one that is stays (`create_new`).
fn write_new(path: &Path, text: &str) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::OpenOptions::new().write(true).create_new(true).open(path)?.write_all(text.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("atlas-config-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn missing_files_are_written_and_read_back_as_the_defaults() {
        let dir = dir("new");
        let (values, warnings) = read_all(&dir);
        assert_eq!((values.len(), warnings.len()), (0, 0), "{warnings:?}");
        let (values, warnings) = read_all(&dir);
        assert!(warnings.is_empty(), "{warnings:?}");
        let expected: Vec<(&str, String)> = OPTIONS.iter().filter(|o| o.group.file().is_some()).map(|o| (o.name, o.default.to_string())).collect();
        assert_eq!(values, expected);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_broken_file_is_left_as_it_is() {
        let dir = dir("broken");
        for (broken, line) in [("vsync: off\nfps_cap: [1, \n", "line"), ("fps_cap: 60\nfov: \"4\n", "line"), ("- a\n- b\n", "line 1"), ("fps_cap:\n  a: 1\n", "line 2"), ("just words\n", "line 1")] {
            std::fs::write(dir.join("graphics.yaml"), broken).unwrap();
            let (values, warnings) = read_all(&dir);
            assert!(values.iter().all(|(n, _)| *n != "fps-cap" && *n != "vsync"), "{broken:?} gave {values:?}");
            assert!(warnings.len() == 1 && warnings[0].contains(line), "{broken:?} gave {warnings:?}");
            assert_eq!(std::fs::read_to_string(dir.join("graphics.yaml")).unwrap(), broken);
        }
        std::fs::write(dir.join("graphics.yaml"), [0xff, 0xfe, 0x20]).unwrap();
        assert!(read_all(&dir).1[0].contains("UTF-8"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_bad_or_unknown_line_costs_only_itself() {
        let dir = dir("bad");
        std::fs::write(dir.join("graphics.yaml"), "\u{feff}fps_cap: fast\nfps_cpa: 60\nfov: 60\nvsync: no\nfov: 70\n").unwrap();
        let (values, warnings) = read_all(&dir);
        assert_eq!(values, vec![("fov", "60".to_string()), ("vsync", "no".to_string())]);
        assert_eq!(warnings.len(), 3, "{warnings:?}");
        assert!(warnings[0].contains("line 1") && warnings[0].contains("Using 80"), "{warnings:?}");
        assert!(warnings[1].contains("line 2") && warnings[1].contains("did you mean fps_cap?"), "{warnings:?}");
        assert!(warnings[2].contains("line 5") && warnings[2].contains("twice"), "{warnings:?}");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn an_empty_file_is_all_defaults() {
        for text in ["", "# only a comment\n", "---\n"] {
            assert_eq!(pairs(text), Ok(vec![]), "{text:?}");
        }
    }
}
