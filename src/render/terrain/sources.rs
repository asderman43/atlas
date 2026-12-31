//! The terrain's texture files, `assets/textures/terrain/`: which there are
//! (`materials.yaml`, read by `atlas_files::materials`), and one material's files read into texels.
//!
//! The README there is for whoever puts files in. What can't be read is said
//! once in the log, and the material drawn as the code makes it
//! (`textures.rs`): a file never stops the game.

use std::path::{Path, PathBuf};

use atlas_voxel::CHANNELS;

use atlas_files::materials::{self, Look, NAMES, UNITS};

use super::textures;

/// What a material's texture is made of.
#[derive(Clone, Debug, PartialEq)]
pub struct Source {
    pub look: Look,
    pub colour: Option<PathBuf>,
    pub height: Option<PathBuf>,
    pub normal: Option<PathBuf>,
}

/// Reads the list and looks for its files. Never fails: what is wrong is in the warnings.
pub fn find(dir: &Path) -> ([Source; CHANNELS], Vec<String>) {
    let (looks, mut warnings) = materials::read(&dir.join("materials.yaml"));
    let sources = std::array::from_fn(|channel| {
        let (name, look) = (NAMES[channel], looks[channel].clone());
        let file = |names: &[&str]| names.iter().flat_map(|n| ["png", "jpg", "jpeg"].map(|e| dir.join(&look.texture).join(format!("{n}.{e}")))).find(|p| p.is_file());
        let colour = file(&["colour", "color"]);
        if colour.is_none() {
            warnings.push(format!("{}: no colour.png or colour.jpg; {name} is drawn as the code makes it", dir.join(&look.texture).display()));
        }
        let (height, normal) = (file(&["height"]), file(&["normal"]));
        Source { look, colour, height, normal }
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
    let Some(mut out) = read(&source.colour) else {
        let mut out = made(channel, side);
        adjust(&mut out, &source.look);
        return (out, UNITS);
    };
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
    adjust(&mut out, &source.look);
    (out, source.look.units)
}

/// Works the list's tint, brightness and height into the texels: they cost nothing on a frame.
fn adjust(texels: &mut [u8], look: &Look) {
    let by = look.tint.map(|t| t * look.brightness);
    if by == [1.0; 3] && look.height == 0.0 {
        return;
    }
    // The light is multiplied, and the byte is its root (`array.rs`, `mipped`).
    let colours = by.map(|by| std::array::from_fn::<u8, 256, _>(|v| (v as f32 * by.powf(1.0 / 2.2)).round() as u8));
    for t in texels.as_chunks_mut::<4>().0 {
        for (v, colour) in t.iter_mut().zip(&colours) {
            *v = colour[*v as usize];
        }
        t[3] = (t[3] as f32 + look.height * 255.0).round() as u8;
    }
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
        assert_eq!(sources[0].look.units, 4.0);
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

    #[test]
    fn tint_brightness_and_height_are_worked_in() {
        let (looks, _) = materials::read(Path::new("no/such/list"));
        let look = Look { tint: [1.0, 0.0, 0.5], brightness: 2.0, height: 0.2, ..looks[0].clone() };
        let mut texels = vec![100, 100, 100, 100, 250, 9, 0, 230];
        adjust(&mut texels, &look);
        // Twice the light of 100 is 100 · 2^(1/2.2); half of twice is as it was.
        assert_eq!(texels, [137, 0, 100, 151, 255, 0, 0, 255]);
    }

    /// What the repository ships is whole.
    #[test]
    fn the_games_own_files_are_all_there() {
        let (_, warnings) = find(Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/textures/terrain")));
        assert!(warnings.is_empty(), "{warnings:?}");
    }
}
