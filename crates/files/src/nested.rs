//! Reads the YAML files that have a table in each line, such as `assets/world/generation.yaml`:
//! deeper than the config files (`src/settings/files.rs`), and with lists.

use saphyr_parser::{Event, Parser};

use super::Line;

/// How deep tables go, the file itself the first.
const DEEPEST: usize = 3;

/// The values of a YAML text by `table.name`, or by `name` where there is no table; a table in a
/// table goes before that, `layers.crags.size`. A list is
/// its values with `, ` between. A table with nothing in it is left out. `Err` with the line
/// where it breaks.
pub fn lines(text: &str) -> Result<Vec<Line>, String> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut out = Vec::new();
    // Tables open now, the file itself the first, by what goes before their names.
    let mut tables: Vec<String> = Vec::new();
    let mut name: Option<(usize, String)> = None;
    let mut list: Option<Vec<String>> = None;
    for event in Parser::new_from_str(text) {
        let (event, span) = event.map_err(|e| format!("line {}: {}", e.marker().line(), e.info()))?;
        let at = span.start.line();
        match event {
            Event::Scalar(v, ..) if list.is_some() => list.as_mut().into_iter().for_each(|l| l.push(v.to_string())),
            Event::Scalar(v, ..) if !tables.is_empty() => match name.take() {
                None => name = Some((at, format!("{}{v}", tables[tables.len() - 1]))),
                Some((at, name)) => out.push(Line { at, name, value: v.into_owned() }),
            },
            // An empty file is a lone empty scalar, or nothing.
            Event::Scalar(v, ..) if v.is_empty() => {}
            Event::MappingStart(..) if tables.is_empty() => tables.push(String::new()),
            Event::MappingStart(..) if (1..DEEPEST).contains(&tables.len()) && list.is_none() && name.is_some() => tables.extend(name.take().map(|(_, n)| n + ".")),
            Event::MappingEnd => _ = tables.pop(),
            Event::SequenceStart(..) if name.is_some() && list.is_none() => list = Some(Vec::new()),
            Event::SequenceEnd => {
                let values = list.take().unwrap_or_default().join(", ");
                out.extend(name.take().map(|(at, name)| Line { at, name, value: values }));
            }
            Event::Scalar(..) | Event::MappingStart(..) | Event::SequenceStart(..) | Event::Alias(..) => {
                return Err(format!("line {at}: expected lines of name: value, in tables of a name each"));
            }
            _ => {}
        }
    }
    Ok(out)
}

/// The file's text read so, or why not.
pub fn read(path: &std::path::Path) -> Result<Vec<Line>, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    lines(&String::from_utf8(bytes).map_err(|_| "it isn't UTF-8 text")?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> Vec<(usize, String, String)> {
        lines(text).unwrap().into_iter().map(|l| (l.at, l.name, l.value)).collect()
    }

    #[test]
    fn tables_and_lists_become_lines() {
        let said = |v: &[(usize, &str, &str)]| v.iter().map(|(at, n, v)| (*at, n.to_string(), v.to_string())).collect::<Vec<_>>();
        assert_eq!(read("\u{feff}a: 1 # one\nland:\n  hill: 8\n  rough: [0.4, 1.7]\n\nb: x, 2\n"), said(&[(1, "a", "1"), (3, "land.hill", "8"), (4, "land.rough", "0.4, 1.7"), (6, "b", "x, 2")]));
        assert_eq!(read("s: { t: m, tint: [1, 1, 1] }\nl:\n  - 1\n  - 2\n"), said(&[(1, "s.t", "m"), (1, "s.tint", "1, 1, 1"), (2, "l", "1, 2")]));
        assert_eq!(read("l:\n  a: { b: 1, c: [2, 3] }\n  d: 4\n"), said(&[(2, "l.a.b", "1"), (2, "l.a.c", "2, 3"), (3, "l.d", "4")]));
        assert!(read("").is_empty() && read("# nothing\n").is_empty() && read("{}").is_empty());
    }

    #[test]
    fn what_goes_deeper_or_breaks_is_an_error_with_its_line() {
        for (text, line) in [("- 1\n", "line 1"), ("a:\n  b:\n    c:\n      d: 1\n", "line 4"), ("a: [1, [2]]\n", "line 1"), ("a:\n  - b: 1\n", "line 2"), ("words\n", "line 1"), ("a: 1\nb: [1,\n", "line"), ("? [a]\n: 1\n", "line 1")] {
            let error = lines(text).unwrap_err();
            assert!(error.contains(line), "{text:?} gave {error}");
        }
    }
}
