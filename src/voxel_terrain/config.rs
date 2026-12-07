//! `bevy-verse.cfg`: settings read once at start-up, from the working
//! directory.
//!
//! One `key = value` per line; `#` starts a comment. A missing file, or a
//! missing key, keeps the default; an unknown key or a bad value is warned
//! about and ignored.
//!
//! ```text
//! mesher = flying_edges   # or dual (G switches in game)
//! snap = 4                # dual marching cubes' snap slots per cell: 0, 2, 4 or 8 (T)
//! ```

use bevy::log::warn;

use super::isosurface::dual;

/// Where the file is read from.
pub const PATH: &str = "bevy-verse.cfg";

/// The settings the file holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Config {
    /// Dual marching cubes instead of flying edges.
    pub dual: bool,
    /// Dual marching cubes' snap slots per cell per axis, 0 for off.
    pub snap: u32,
}

impl Default for Config {
    fn default() -> Self {
        Config { dual: false, snap: dual::SNAP }
    }
}

impl Config {
    /// The file at [`PATH`], or the defaults without one.
    pub fn load() -> Self {
        match std::fs::read_to_string(PATH) {
            Ok(text) => Config::parse(&text, PATH),
            Err(_) => Config::default(),
        }
    }

    /// Reads `text` (named `name` in warnings).
    pub fn parse(text: &str, name: &str) -> Self {
        let mut config = Config::default();
        for (n, line) in text.lines().enumerate() {
            let line = line.split('#').next().unwrap_or("").trim();
            if line.is_empty() {
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                warn!("{name}:{}: not `key = value`: {line}", n + 1);
                continue;
            };
            let (key, value) = (key.trim(), value.trim());
            match key {
                "mesher" => match value {
                    "flying_edges" => config.dual = false,
                    "dual" => config.dual = true,
                    _ => warn!("{name}:{}: mesher is flying_edges or dual, not {value}", n + 1),
                },
                "snap" => match value.parse() {
                    Ok(s @ (0 | 2 | 4 | 8)) => config.snap = s,
                    _ => warn!("{name}:{}: snap is 0, 2, 4 or 8, not {value}", n + 1),
                },
                _ => warn!("{name}:{}: unknown setting {key}", n + 1),
            }
        }
        config
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_parse_and_bad_lines_keep_defaults() {
        let c = Config::parse("# a comment\nmesher = dual  # trailing\n\nsnap=8\n", "test");
        assert_eq!(c, Config { dual: true, snap: 8 });
        let c = Config::parse("mesher = marching\nsnap = 3\nwater = yes\nnonsense\n", "test");
        assert_eq!(c, Config::default());
        assert_eq!(Config::parse("", "test"), Config::default());
    }
}
