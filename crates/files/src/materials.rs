//! The list of the terrain's materials, `assets/textures/terrain/materials.yaml`: a table each,
//! or `stone: marble, 64` for a folder and its units alone, as the texture maker writes it.
//!
//! A mistake costs only its own value: a warning with the line, and the default.

use std::path::Path;

use atlas_voxel::CHANNELS;

use super::{nearest, nested, on_off, Line};

/// The materials' names, by channel.
pub const NAMES: [&str; CHANNELS] = ["grass", "dirt", "sand", "stone", "deep_stone", "snow", "gravel", "moss"];
/// What a material's table can say.
const VALUES: [&str; 6] = ["texture", "units", "tint", "brightness", "height", "patches"];

/// World units a copy covers where the list doesn't say.
pub const UNITS: f32 = 32.0;

/// What the list says of a material.
#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    /// The folder of its files.
    pub texture: String,
    /// World units one copy covers.
    pub units: f32,
    /// What its red, green and blue light are multiplied by.
    pub tint: [f32; 3],
    /// And all three.
    pub brightness: f32,
    /// Added to its height, 0 to 1: what is higher covers the other where two materials meet.
    pub height: f32,
    /// Laid in patches, each the texture shifted elsewhere, so that its copies don't line up.
    pub patches: bool,
}

impl Look {
    /// The one a material has that the list leaves out.
    pub fn of(name: &str) -> Look {
        Look { texture: name.into(), units: UNITS, tint: [1.0; 3], brightness: 1.0, height: 0.0, patches: matches!(name, "stone" | "deep_stone") }
    }

    fn set(&mut self, value: &str, text: &str) -> Result<(), String> {
        let number = |text: &str, lo: f32, hi: f32| text.trim().parse::<f32>().ok().filter(|v| (lo..=hi).contains(v));
        let within = |lo, hi| number(text, lo, hi).ok_or_else(|| format!("expected a number from {lo} to {hi}"));
        match value {
            "texture" if text.trim().is_empty() => return Err("expected a folder's name".into()),
            "texture" => self.texture = text.trim().into(),
            "units" => self.units = within(0.5, 1024.0)?,
            "brightness" => self.brightness = within(0.0, 4.0)?,
            "height" => self.height = within(-1.0, 1.0)?,
            "patches" => self.patches = on_off(text).ok_or("expected on or off")?,
            _ => {
                let three: Option<Vec<f32>> = text.split(',').map(|t| number(t, 0.0, 4.0)).collect();
                self.tint = three.and_then(|t| t.try_into().ok()).ok_or("expected red, green and blue, each from 0 to 4, such as: [1, 0.9, 0.8]")?;
            }
        }
        Ok(())
    }
}

/// Reads the list. Never fails: what is wrong is in the warnings.
pub fn read(list: &Path) -> ([Look; CHANNELS], Vec<String>) {
    match nested::read(list) {
        Ok(lines) => {
            let (looks, warnings) = looks(lines);
            (looks, warnings.into_iter().map(|w| format!("{} {w}", list.display())).collect())
        }
        Err(e) => (NAMES.map(Look::of), vec![format!("{}: {e}. Each material is looked for in the folder of its name", list.display())]),
    }
}

/// The looks a list's text says, and what to warn of; `Err` if it isn't YAML of this kind.
pub fn parse(text: &str) -> Result<([Look; CHANNELS], Vec<String>), String> {
    nested::lines(text).map(looks)
}

fn looks(lines: Vec<Line>) -> ([Look; CHANNELS], Vec<String>) {
    let (mut looks, mut warnings, mut said) = (NAMES.map(Look::of), Vec::new(), Vec::new());
    for Line { at, name, value } in lines {
        let (material, what) = name.split_once('.').map_or((name.as_str(), None), |(m, w)| (m, Some(w)));
        let Some(channel) = NAMES.iter().position(|n| *n == material) else {
            warnings.push(format!("line {at}: no material {material}; there are {}", NAMES.join(", ")));
            continue;
        };
        if said.contains(&name) {
            warnings.push(format!("line {at}: {name} is there twice; the first counts"));
            continue;
        }
        let look = &mut looks[channel];
        let mut set = |what: &str, text: &str| {
            if let Err(expected) = look.set(what, text) {
                warnings.push(format!("line {at}: {material}: {what}: \"{}\" won't do: {expected}", text.trim()));
            }
        };
        match what {
            Some(what) if VALUES.contains(&what) => set(what, &value),
            Some(what) => {
                let near = nearest(what, VALUES.map(|v| (v.into(), v.into())));
                warnings.push(format!("line {at}: {material}: unknown value {what}{}", near.map_or(String::new(), |n| format!("; did you mean {n}?"))));
            }
            // `folder` or `folder, units`; nothing at all is all of the defaults.
            None if matches!(value.as_str(), "" | "~" | "null") => {}
            None => {
                let (folder, units) = value.split_once(',').map_or((value.as_str(), None), |(f, u)| (f, Some(u)));
                set("texture", folder);
                units.into_iter().for_each(|u| set("units", u));
            }
        }
        said.push(name);
    }
    (looks, warnings)
}

/// What the file starts with.
const ABOUT: &str = concat!(
    "# The terrain's materials. Read when atlas starts; what won't do is said in the log.\n",
    "# A value left out takes the one in brackets.\n",
    "#\n",
    "# texture     The folder here with its files (the material's name). README.md says which files.\n",
    "# units       How many units of the world one copy covers, 0.5 to 1024 (32). A tree is about 8 tall.\n",
    "# tint        What its red, green and blue are multiplied by, 0 to 4 each ([1, 1, 1]).\n",
    "# brightness  The same for all three (1).\n",
    "# height      Raises it, or sinks it, where it meets another: the higher one covers the other.\n",
    "#             -1 to 1 (0).\n",
    "# patches     on: laid in patches that each show another part of the texture, so that copies\n",
    "#             don't line up. For rock and the like: grain with a direction shows the edges.\n",
    "#             (on for stone and deep_stone, else off)\n",
    "#\n",
    "# In short, for a folder and its units alone:  stone: marble, 64\n",
);

/// The list that says `looks`: every value of every material.
pub fn text(looks: &[Look; CHANNELS]) -> String {
    let mut out = String::from(ABOUT);
    for (name, look) in NAMES.iter().zip(looks) {
        let Look { texture, units, tint: [r, g, b], brightness, height, patches } = look;
        // (A folder's name may hold what YAML reads as something else.)
        let plain = texture.chars().all(|c| c.is_ascii_alphanumeric() || "_-".contains(c)) && texture.starts_with(|c: char| c.is_ascii_alphabetic());
        let texture = if plain { texture.clone() } else { format!("\"{}\"", texture.replace('\\', "\\\\").replace('"', "\\\"")) };
        let patches = if *patches { "on" } else { "off" };
        let (name, texture) = (format!("{name}:"), format!("{texture},"));
        out += &format!("{name:<11} {{ texture: {texture:<12} units: {units}, tint: [{r}, {g}, {b}], brightness: {brightness}, height: {height}, patches: {patches} }}\n");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(text: &str) -> ([Look; CHANNELS], Vec<String>) {
        looks(nested::lines(text).unwrap())
    }

    #[test]
    fn a_table_and_the_short_form_say_the_same() {
        let (short, warnings) = of("stone: marble, 64\ngrass: lawn\n");
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!((short[3].texture.as_str(), short[3].units, short[3].patches), ("marble", 64.0, true));
        assert_eq!((short[0].texture.as_str(), short[0].units, short[0].patches), ("lawn", UNITS, false));
        assert_eq!(of("stone: { texture: marble, units: 64 }\ngrass:\n  texture: lawn\n"), (short, vec![]));
    }

    #[test]
    fn every_value_is_read() {
        let (looks, warnings) = of("sand: { texture: beach, units: 8, tint: [1, 0.5, 2], brightness: 1.5, height: -0.2, patches: on }\nstone: { patches: off }\nsnow:\n");
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(looks[2], Look { texture: "beach".into(), units: 8.0, tint: [1.0, 0.5, 2.0], brightness: 1.5, height: -0.2, patches: true });
        assert!(!looks[3].patches && looks[3].texture == "stone");
        assert_eq!(looks[5], Look::of("snow"));
    }

    #[test]
    fn a_mistake_costs_only_itself() {
        let (looks, warnings) = of("dirt: { texture: mud, unit: 4, tint: [1, 2], brightness: -1 }\nlava: x\nmoss: m, many\nmoss: n\n");
        assert_eq!(looks[1], Look { texture: "mud".into(), ..Look::of("dirt") });
        assert_eq!((looks[7].texture.as_str(), looks[7].units), ("m", UNITS));
        assert_eq!(warnings.len(), 6, "{warnings:#?}");
        for (warning, says) in warnings.iter().zip(["did you mean units?", "tint", "from 0 to 4", "no material lava", "line 3: moss: units: \"many\"", "line 4: moss is there twice"]) {
            assert!(warning.contains(says), "{warning} should say {says}");
        }
    }

    #[test]
    fn what_is_written_is_read_back() {
        let list = concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/textures/terrain/materials.yaml");
        let shipped = std::fs::read_to_string(list).unwrap().replace('\r', "");
        assert_eq!(text(&of(&shipped).0), shipped);
        let mut looks = NAMES.map(Look::of);
        looks[1] = Look { texture: "my \\ \"mud\": 2".into(), units: 0.7, tint: [0.1, 1.0, 3.9], brightness: 1.25, height: -0.3, patches: true };
        assert_eq!(of(&text(&looks)), (looks, vec![]));
    }

    /// The game's own list has every value of every material, and no mistake.
    #[test]
    fn the_games_list_is_whole() {
        let list = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/textures/terrain/materials.yaml"));
        let (_, warnings) = read(list);
        assert!(warnings.is_empty(), "{warnings:?}");
        let mut there: Vec<String> = nested::read(list).unwrap().into_iter().map(|l| l.name).collect();
        let mut all: Vec<String> = NAMES.iter().flat_map(|n| VALUES.map(|v| format!("{n}.{v}"))).collect();
        there.sort();
        all.sort();
        assert_eq!(there, all);
    }
}
