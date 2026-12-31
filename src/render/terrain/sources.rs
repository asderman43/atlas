//! The terrain's texture files, `assets/textures/terrain/`: which there are
//! (`materials.yaml`), and one material's files read into texels.
//!
//! The README there is for whoever puts files in. What can't be read is said
//! once in the log, and the material drawn as the code makes it
//! (`textures.rs`): a file never stops the game.

use std::path::{Path, PathBuf};

use atlas_voxel::CHANNELS;

use super::textures;

/// The materials' names, by channel: the lines of `materials.yaml`.
pub const NAMES: [&str; CHANNELS] = ["grass", "dirt", "sand", "stone", "deep_stone", "snow", "gravel", "moss"];

/// World units a copy covers where the list doesn't say.
const UNITS: f32 = 32.0;

/// What a material's texture is made of.
#[derive(Clone, Debug, PartialEq)]
pub struct Source {
    /// World units one copy covers.
    pub units: f32,
    pub colour: Option<PathBuf>,
    pub height: Option<PathBuf>,
    pub normal: Option<PathBuf>,
}

/// Reads the list and looks for its files. Never fails: what is wrong is in the warnings.
pub fn find(dir: &Path) -> ([Source; CHANNELS], Vec<String>) {
    let mut warnings = Vec::new();
    let list = dir.join("materials.yaml");
    let lines = std::fs::read_to_string(&list).map_err(|e| e.to_string()).and_then(|t| crate::settings::files::pairs(&t)).unwrap_or_else(|e| {
        warnings.push(format!("{}: {e}. Each material is looked for in the folder of its name", list.display()));
        Vec::new()
    });
    for line in lines.iter().filter(|l| !NAMES.contains(&l.name.as_str())) {
        warnings.push(format!("{} line {}: no material {}; there are {}", list.display(), line.at, line.name, NAMES.join(", ")));
    }
    let sources = NAMES.map(|name| {
        let (mut folder, mut units) = (name.to_string(), UNITS);
        if let Some(line) = lines.iter().find(|l| l.name == name) {
            // `folder` or `folder, units`.
            let (f, u) = line.value.split_once(',').unwrap_or((&line.value, "32"));
            folder = f.trim().into();
            match u.trim().parse::<f32>() {
                Ok(u) if (0.5..=1024.0).contains(&u) => units = u,
                _ => warnings.push(format!("{} line {}: {name}: expected a folder and how many units a copy covers, 0.5 to 1024, such as: {name}, 32", list.display(), line.at)),
            }
        }
        let file = |names: &[&str]| names.iter().flat_map(|n| ["png", "jpg", "jpeg"].map(|e| dir.join(&folder).join(format!("{n}.{e}")))).find(|p| p.is_file());
        let colour = file(&["colour", "color"]);
        if colour.is_none() {
            warnings.push(format!("{}: no colour.png or colour.jpg; {name} is drawn as the code makes it", dir.join(&folder).display()));
        }
        Source { units, colour, height: file(&["height"]), normal: file(&["normal"]) }
    });
    (sources, warnings)
}

/// A material's texels, `side`² of RGBA8: colour (sRGB) and height.
///
/// With them the units a copy covers: the file's, or those of the code's own.
pub fn texels(channel: usize, source: &Source, side: usize, warnings: &mut Vec<String>) -> (Vec<u8>, f32) {
    let mut read = |path: &Option<PathBuf>| {
        let path = path.as_ref()?;
        match open(path, side) {
            Ok(texels) => Some(texels),
            Err(e) => {
                warnings.push(format!("{}: {e}", path.display()));
                None
            }
        }
    };
    let Some(mut out) = read(&source.colour) else { return (made(channel, side), UNITS) };
    let (height, normal) = (read(&source.height), read(&source.normal));
    for (i, t) in out.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        // Without a height, bright stands above dark.
        t[3] = height.as_ref().map_or_else(|| ((t[0] as u32 * 30 + t[1] as u32 * 59 + t[2] as u32 * 11) / 100) as u8, |h| h[i * 4]);
        // Nothing lights the terrain (`render/light/mod.rs`), so a normal map is
        // drawn into the colour, lit from the upper left.
        if let Some(n) = &normal {
            let [x, y] = [n[i * 4], n[i * 4 + 1]].map(|v| v as f32 / 127.5 - 1.0);
            let light = (1.0 + 0.45 * (0.7 * y - 0.7 * x)).clamp(0.4, 1.6);
            t[..3].iter_mut().for_each(|v| *v = (*v as f32 * light).min(255.0) as u8);
        }
    }
    (out, source.units)
}

/// An image file as `side`² texels of RGBA8.
fn open(path: &Path, side: usize) -> Result<Vec<u8>, String> {
    let mut reader = image::ImageReader::open(path).map_err(|e| e.to_string())?.with_guessed_format().map_err(|e| e.to_string())?;
    // Four are read at once: 8192² of colour is 200 MB for that moment.
    let mut limits = image::Limits::default();
    (limits.max_image_width, limits.max_image_height, limits.max_alloc) = (Some(8192), Some(8192), Some(512 << 20));
    reader.limits(limits);
    // A decoder that panics on a strange file is a file that can't be read.
    let image = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| reader.decode())).map_err(|_| "it can't be read".to_string())?;
    Ok(sized(image.map_err(|e| e.to_string())?.into_rgba8(), side))
}

/// `image` as `side`² texels.
fn sized(image: image::RgbaImage, side: usize) -> Vec<u8> {
    let side = side as u32;
    if image.dimensions() == (side, side) {
        return image.into_raw();
    }
    image::imageops::resize(&image, side, side, image::imageops::FilterType::Triangle).into_raw()
}

/// The material as the code makes it, its first variant repeated to fill `side`.
fn made(channel: usize, side: usize) -> Vec<u8> {
    let tile = textures::tile(channel as u32);
    let small = textures::SIZE;
    // 16 texels a unit in code: a copy covers 2 units, `UNITS` here.
    let whole = small * (UNITS / 2.0) as u32;
    let whole = image::RgbaImage::from_fn(whole, whole, |x, y| {
        let t = ((y % small * small + x % small) * 4) as usize;
        image::Rgba([tile[t], tile[t + 1], tile[t + 2], tile[t + 3]])
    });
    sized(whole, side)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("atlas-textures-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("grass")).unwrap();
        dir
    }

    #[test]
    fn a_missing_folder_is_warnings_and_the_codes_own_textures() {
        let (sources, warnings) = find(Path::new("no/such/folder"));
        assert_eq!(warnings.len(), 1 + CHANNELS, "{warnings:?}");
        let mut more = Vec::new();
        assert_eq!(texels(0, &sources[0], 64, &mut more).0.len(), 64 * 64 * 4);
        assert!(more.is_empty(), "said once: {more:?}");
    }

    #[test]
    fn a_broken_file_falls_back_and_says_which() {
        let dir = dir("broken");
        std::fs::write(dir.join("grass/colour.png"), b"no picture").unwrap();
        std::fs::write(dir.join("materials.yaml"), "grass: grass, 4\ndirt: dirt, many\nlava: lava\n").unwrap();
        let (sources, warnings) = find(&dir);
        assert_eq!(sources[0].units, 4.0);
        assert!(warnings.iter().any(|w| w.contains("line 2")) && warnings.iter().any(|w| w.contains("lava")), "{warnings:?}");
        let mut more = Vec::new();
        // Drawn at the code's own size, not the 4 units of the list.
        assert_eq!(texels(0, &sources[0], 32, &mut more), (made(0, 32), UNITS));
        assert!(more.len() == 1 && more[0].contains("colour.png"), "{more:?}");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn any_size_is_brought_to_the_layers() {
        let dir = dir("size");
        image::RgbaImage::from_pixel(50, 50, image::Rgba([90, 160, 60, 255])).save(dir.join("grass/colour.png")).unwrap();
        image::RgbaImage::from_pixel(16, 16, image::Rgba([200, 200, 200, 255])).save(dir.join("grass/height.png")).unwrap();
        let (sources, _) = find(&dir);
        let (texels, _) = texels(0, &sources[0], 32, &mut Vec::new());
        assert_eq!(texels.len(), 32 * 32 * 4);
        assert!(texels.as_chunks::<4>().0.iter().all(|t| *t == [90, 160, 60, 200]));
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// What the repository ships is whole.
    #[test]
    fn the_games_own_files_are_all_there() {
        let (_, warnings) = find(Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/textures/terrain")));
        assert!(warnings.is_empty(), "{warnings:?}");
    }
}
