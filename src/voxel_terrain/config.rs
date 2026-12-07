//! `bevy-verse.cfg`: settings read once at start-up, from the working
//! directory.
//!
//! One `key = value` per line; `#` starts a comment. A missing file, or a
//! missing key, keeps the default; an unknown key or a bad value is warned
//! about and ignored.
//!
//! ```text
//! water_spread = 7   # how far flowing water runs from its source, in cells (1-15)
//! water_hz = 20      # water updates per second (1-60)
//! ```

use bevy::{log::warn, prelude::Resource};

/// Where the file is read from.
pub const PATH: &str = "bevy-verse.cfg";

/// The settings the file holds.
#[derive(Resource, Clone, Copy, Debug, PartialEq)]
pub struct Config {
    /// How many cells flowing water runs sideways from its source.
    pub water_spread: u8,
    /// Water updates per second.
    pub water_hz: f32,
}

impl Default for Config {
    fn default() -> Self {
        Config { water_spread: 7, water_hz: 20.0 }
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
                "water_spread" => match value.parse() {
                    Ok(s @ 1..=15) => config.water_spread = s,
                    _ => warn!("{name}:{}: water_spread is 1 to 15, not {value}", n + 1),
                },
                "water_hz" => match value.parse::<f32>() {
                    Ok(h) if (1.0..=60.0).contains(&h) => config.water_hz = h,
                    _ => warn!("{name}:{}: water_hz is 1 to 60, not {value}", n + 1),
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
        let c = Config::parse("# a comment\nwater_spread = 9  # trailing\n\nwater_hz=10\n", "test");
        assert_eq!(c, Config { water_spread: 9, water_hz: 10.0 });
        let c = Config::parse("water_spread = 40\nwater_hz = 0\nmesher = dual\nnonsense\n", "test");
        assert_eq!(c, Config::default());
        assert_eq!(Config::parse("", "test"), Config::default());
    }
}
