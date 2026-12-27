//! The world's making, `assets/world/generation.yaml` or the file of `--generation`: read into the
//! generator's [`Params`], and written from them. The values, their ranges and defaults are a table in
//! `atlas_world::generator::params`; a new one there needs its line in the file
//! (`cargo test writes_the_generation_file -- --ignored`).
//!
//! As with the config files, what the file says never stops the game.

use std::path::Path;

use atlas_world::generator::params::{Params, ROWS, SECTIONS};

use super::{nearest, nested, Line};

/// The values of the file at `path`, the default for each it doesn't say, and what to warn of.
pub fn read(path: &Path) -> (Params, Vec<String>) {
    match nested::read(path) {
        Ok(lines) => {
            let (params, warnings) = params(lines);
            (params, warnings.into_iter().map(|w| format!("{} {w}", path.display())).collect())
        }
        Err(e) => (Params::default(), vec![format!("{}: {e}. The world is made by the defaults", path.display())]),
    }
}

/// The values a file's text says, and what to warn of; `Err` if it isn't YAML of this kind.
pub fn parse(text: &str) -> Result<(Params, Vec<String>), String> {
    nested::lines(text).map(params)
}

fn params(lines: Vec<Line>) -> (Params, Vec<String>) {
    let (mut params, mut warnings, mut said) = (Params::default(), Vec::new(), Vec::new());
    let name = |r: &atlas_world::generator::params::Row| format!("{}.{}", r.section, r.name);
    for line in lines {
        let Some(row) = ROWS.iter().find(|r| name(r) == line.name) else {
            // `caves:` with nothing in it is all of its defaults.
            let empty = matches!(line.value.as_str(), "" | "~" | "null") && ROWS.iter().any(|r| r.section == line.name);
            if !empty {
                let near = nearest(&line.name, ROWS.iter().map(|r| (name(r), name(r))));
                warnings.push(format!("line {}: unknown value {}{}", line.at, line.name, near.map_or(String::new(), |n| format!("; did you mean {n}?"))));
            }
            continue;
        };
        if said.contains(&line.name) {
            warnings.push(format!("line {}: {} is there twice; the first counts", line.at, line.name));
            continue;
        }
        if let Err(expected) = (row.set)(&mut params, &line.value) {
            warnings.push(format!("line {}: {}: \"{}\" won't do: {expected}. Using {}", line.at, line.name, line.value, (row.get)(&params)));
        }
        said.push(line.name);
    }
    (params, warnings)
}

/// The file with the values of `params`: every line, with what the table says of it.
pub fn text(params: &Params) -> String {
    let mut out = String::from(
        "# How the world is made. Read when atlas starts; another file for one run: --generation FILE.\n\
         # A line left out takes its default, and one that won't do is said in the log.\n\
         # Lengths are in units: a tree is about 8 tall. In brackets: the least and the most a line takes.\n\
         #\n\
         # A change shows in a world you have too, wherever you haven't been yet: chunks you have\n\
         # visited stay as they are saved, with a step at their edge. `cargo run -- --fresh` shows\n\
         # it all new, and saves nothing.\n",
    );
    for (section, about) in SECTIONS {
        out += "\n";
        about.lines().for_each(|l| out += &format!("#{l}\n"));
        out += &format!("{section}:\n");
        for r in ROWS.iter().filter(|r| r.section == *section) {
            let value = (r.get)(params);
            let value = if value.contains(',') { format!("[{value}]") } else { value };
            out += &format!("  #{} ({})\n  {}: {value}\n", r.help, r.range.replace(".0 ", " ").trim_end_matches(".0"), r.name);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/world/generation.yaml");

    fn of(text: &str) -> (Params, Vec<String>) {
        params(nested::lines(text).unwrap())
    }

    /// Every value is in the game's own file with what the table says of it, and will do. What
    /// the values are is the file's own business.
    #[test]
    fn the_games_file_has_every_value_and_no_mistake() {
        let shipped = std::fs::read_to_string(FILE).unwrap();
        let (params, warnings) = of(&shipped);
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(shipped.replace('\r', ""), text(&params), "run: cargo test writes_the_generation_file -- --ignored");
    }

    /// Writes the file anew, with the values it has now.
    #[test]
    #[ignore = "writes assets/world/generation.yaml"]
    fn writes_the_generation_file() {
        let (params, warnings) = std::fs::read_to_string(FILE).map_or((Params::default(), Vec::new()), |t| of(&t));
        assert!(warnings.iter().all(|w| w.contains("unknown")), "a value would be lost: {warnings:?}");
        std::fs::create_dir_all(Path::new(FILE).parent().unwrap()).unwrap();
        std::fs::write(FILE, text(&params)).unwrap();
    }

    #[test]
    fn values_reach_the_generator() {
        let (params, warnings) = of("world: { seed: 12 }\nland:\n  hill_height: 20\n  roughness: [0.5, 2]\ncaves:\n");
        assert!(warnings.is_empty(), "{warnings:?}");
        let mut expected = Params::default();
        (expected.world.seed, expected.land.hill_height, expected.land.roughness) = (12, 20.0, (0.5, 2.0));
        assert_eq!(params, expected);
    }

    #[test]
    fn a_bad_line_costs_only_itself() {
        let (params, warnings) = of("land:\n  hill_height: high\n  hill_hieght: 9\n  hill_size: 100\n  hill_size: 200\n  roughness: [2, 1]\n  warp: 1e9\nlava: 3\n");
        let mut expected = Params::default();
        expected.land.hill_size = 100.0;
        assert_eq!(params, expected);
        assert_eq!(warnings.len(), 6, "{warnings:#?}");
        assert!(warnings[0].starts_with("line 2") && warnings[0].contains("0 to 40") && warnings[0].contains("Using 8"), "{warnings:#?}");
        assert!(warnings[1].contains("did you mean land.hill_height?") && warnings[2].contains("twice"), "{warnings:#?}");
        assert!(warnings[3].contains("the smaller first") && warnings[5].contains("line 8"), "{warnings:#?}");
    }

    #[test]
    fn no_file_and_a_broken_one_are_the_defaults() {
        let (params, warnings) = read(Path::new("no/such/file.yaml"));
        assert_eq!((params, warnings.len()), (Params::default(), 1));
    }
}
