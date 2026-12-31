//! The terrain's texture folders, for the lab: a small picture of each, and its mean colour.

use std::{collections::BTreeMap, path::{Path, PathBuf}};

use atlas_files::materials::{Look, NAMES};
use atlas_voxel::{Material, CHANNELS};

/// Texels a side of the small pictures.
pub const SIDE: usize = 48;

/// The folders under `assets/textures/terrain` with a picture in them, by name.
pub struct Textures {
    pub folders: BTreeMap<String, Texture>,
}

pub struct Texture {
    /// Its mean, in linear light, 0 to 1.
    pub mean: [f32; 3],
    /// `SIDE`² texels, sRGB.
    pub small: Vec<[u8; 3]>,
}

/// The game's light and byte: a byte is the root of the light (`src/render/terrain/array.rs`).
fn light(byte: u8) -> f32 {
    (byte as f32 / 255.0).powf(2.2)
}

fn byte(light: f32) -> u8 {
    (light.clamp(0.0, 1.0).powf(1.0 / 2.2) * 255.0).round() as u8
}

impl Textures {
    pub fn load(dir: &Path) -> Textures {
        let folders = std::fs::read_dir(dir).into_iter().flatten().flatten();
        let one = |folder: std::fs::DirEntry| {
            let names = ["colour.png", "colour.jpg", "colour.jpeg", "color.png", "color.jpg", "color.jpeg"];
            let file: PathBuf = names.iter().map(|n| folder.path().join(n)).find(|p| p.is_file())?;
            let image = image::open(file).ok()?.into_rgb8();
            // (Linear light would be right for the shrinking too; at this size nobody sees it.)
            let small = image::imageops::resize(&image, SIDE as u32, SIDE as u32, image::imageops::FilterType::Triangle);
            let mut mean = [0.0f64; 3];
            image.pixels().for_each(|p| (0..3).for_each(|c| mean[c] += light(p.0[c]) as f64));
            let texels = image.pixels().len().max(1) as f64;
            Some((folder.file_name().to_string_lossy().into_owned(), Texture { mean: mean.map(|v| (v / texels) as f32), small: small.pixels().map(|p| p.0).collect() }))
        };
        Textures { folders: folders.filter_map(one).collect() }
    }

    /// Each material's colour from afar, by its id: its texture's mean, with tint and brightness.
    /// A folder without a picture is drawn by the game's code: here a plain colour stands for it.
    pub fn palette(&self, looks: &[Look; CHANNELS]) -> Palette {
        const PLAIN: [[u8; 3]; CHANNELS] = [[104, 140, 62], [122, 92, 62], [214, 190, 136], [140, 138, 134], [74, 74, 82], [236, 240, 246], [126, 120, 112], [82, 110, 58]];
        let mut out = [[0; 3]; CHANNELS + 1];
        for (i, look) in looks.iter().enumerate() {
            let mean = self.folders.get(&look.texture).map_or(PLAIN[i].map(light), |t| t.mean);
            out[i + 1] = std::array::from_fn(|c| byte(mean[c] * look.tint[c] * look.brightness));
        }
        Palette(out)
    }

    /// The small picture of `look`, as the game would tint it.
    pub fn tinted(&self, look: &Look) -> Option<Vec<[u8; 3]>> {
        let texture = self.folders.get(&look.texture)?;
        Some(texture.small.iter().map(|t| std::array::from_fn(|c| byte(light(t[c]) * look.tint[c] * look.brightness))).collect())
    }
}

/// A colour for each material, by its id.
#[derive(Clone, Copy, PartialEq)]
pub struct Palette(pub [[u8; 3]; CHANNELS + 1]);

impl Palette {
    pub fn of(&self, m: Material) -> [u8; 3] {
        self.0[m as usize]
    }
}

/// A material's name in the files.
pub fn name(m: Material) -> &'static str {
    m.channel().map_or("air", |c| NAMES[c])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tint_is_seen_in_the_map() {
        let textures = Textures::load(Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/textures/terrain")));
        let mut looks = NAMES.map(Look::of);
        assert!(NAMES.iter().all(|n| textures.folders.contains_key(*n)));
        let plain = textures.palette(&looks);
        looks[0].tint = [1.0, 0.0, 1.0];
        looks[2].brightness = 0.5;
        let changed = textures.palette(&looks);
        assert_eq!(changed.of(Material::Grass), [plain.of(Material::Grass)[0], 0, plain.of(Material::Grass)[2]]);
        assert!(changed.of(Material::Sand)[0] < plain.of(Material::Sand)[0]);
        assert_eq!(changed.of(Material::Stone), plain.of(Material::Stone));
    }
}
