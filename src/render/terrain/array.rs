//! The terrain's texture array: a layer per material, from its files
//! (`sources.rs`), with mips, compressed.
//!
//! Decoding, mips and compression take a second, so the result is kept in
//! `data/cache/`, and read back as it is while the files are the same ones
//! (name, size, time changed). Nothing here runs on the frame's threads.
//!
//! Memory: BC7 is a byte a texel, a third more with the mips: 11 MB at 1024²,
//! whatever files are put in. The copy in RAM goes when the GPU has its own.

use std::{
    io::{Read, Write},
    path::Path,
};

use bevy::{
    asset::RenderAssetUsages,
    image::{ImageAddressMode, ImageFilterMode, ImageSampler, ImageSamplerDescriptor},
    prelude::*,
    render::render_resource::{Extent3d, TextureDimension, TextureFormat, TextureViewDescriptor, TextureViewDimension},
};

use atlas_voxel::CHANNELS;

use super::{bc7, broad, sources};

/// Raised when what is made of the same files changes.
const VERSION: u32 = 5;

/// How the array is made.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape {
    /// Texels a side: a power of two.
    pub side: usize,
    /// BC7, or plain RGBA8 at half the side where the graphics card has none (the same memory).
    pub compressed: bool,
}

/// The array's texels, and copies of each layer per world unit.
#[derive(Debug, PartialEq)]
pub struct Layers {
    pub shape: Shape,
    pub repeats: [f32; CHANNELS],
    /// The broad noise (`broad.rs`), kept with them.
    pub broad: Vec<u8>,
    pub data: Vec<u8>,
}

impl Shape {
    pub fn new(side: usize, compressed: bool) -> Self {
        Shape { side: if compressed { side } else { side / 2 }, compressed }
    }

    pub fn mips(self) -> u32 {
        self.side.ilog2() + 1
    }

    /// Bytes of the whole array.
    pub fn bytes(self) -> usize {
        let level = |m: u32| {
            let side = self.side >> m;
            if self.compressed { side.div_ceil(4).pow(2) * 16 } else { side * side * 4 }
        };
        (0..self.mips()).map(level).sum::<usize>() * CHANNELS
    }
}

/// The array, from the cache if it is of these files, else made and kept there.
pub fn load(dir: &Path, cache: &Path, shape: Shape) -> Layers {
    let (sources, mut warnings) = sources::find(dir);
    let key = key(&sources, shape);
    clear_unfinished(cache);
    if let Some(layers) = read(cache, &key, shape) {
        warnings.iter().for_each(|w| warn!("{w}"));
        return layers;
    }
    let layers = make(&sources, shape, &mut warnings);
    warnings.iter().for_each(|w| warn!("{w}"));
    // With something wrong it is made again each start, and said again.
    if warnings.is_empty() {
        if let Err(e) = write(cache, &key, &layers) {
            warn!("{}: {e}. The textures are made again at the next start", cache.display());
        }
    }
    layers
}

/// What the array was made from: another key, another array.
fn key(sources: &[sources::Source; CHANNELS], shape: Shape) -> String {
    let mut key = format!("{VERSION} {shape:?} {}\n", crate::dev::exp("t16"));
    for s in sources {
        key += &format!("{}", s.units);
        for file in [&s.colour, &s.height, &s.normal].into_iter().flatten() {
            let about = std::fs::metadata(file).ok().map(|m| (m.len(), m.modified().ok()));
            key += &format!(" {} {about:?}", file.display());
        }
        key.push('\n');
    }
    key
}

/// Makes the layers, a few at once.
pub fn make(sources: &[sources::Source; CHANNELS], shape: Shape, warnings: &mut Vec<String>) -> Layers {
    let mut layers: [(Vec<u8>, f32, Vec<String>); CHANNELS] = Default::default();
    let threads = std::thread::available_parallelism().map_or(2, |n| n.get() / 2).clamp(1, 4);
    let mut jobs: Vec<Vec<_>> = (0..threads).map(|_| Vec::new()).collect();
    for (channel, layer) in layers.iter_mut().enumerate() {
        jobs[channel % threads].push((channel, layer));
    }
    std::thread::scope(|scope| {
        for job in jobs {
            scope.spawn(move || {
                for (channel, (data, units, warnings)) in job {
                    let (texels, covers) = sources::texels(channel, &sources[channel], shape.side, warnings);
                    *units = covers;
                    let mut texels = texels;
                    // Experiment: 16 texels a unit, as blocks of 2x2 in the same array.
                    if crate::dev::exp("t16") && shape.side as f32 / covers > 24.0 {
                        halved(&mut texels, shape.side);
                    }
                    mipped(texels, shape, data);
                }
            });
        }
    });
    let mut data = Vec::with_capacity(shape.bytes());
    let mut repeats = [0.0; CHANNELS];
    for ((layer, units, said), repeat) in layers.into_iter().zip(&mut repeats) {
        *repeat = 1.0 / units;
        data.extend_from_slice(&layer);
        warnings.extend(said);
    }
    Layers { shape, repeats, broad: broad::make(), data }
}

/// Each 2x2 block its mean.
fn halved(texels: &mut [u8], side: usize) {
    for y in (0..side).step_by(2) {
        for x in (0..side).step_by(2) {
            let at = [(y * side + x) * 4, (y * side + x + 1) * 4, ((y + 1) * side + x) * 4, ((y + 1) * side + x + 1) * 4];
            for c in 0..4 {
                let mean = (at.iter().map(|&a| texels[a + c] as u32).sum::<u32>() / 4) as u8;
                at.iter().for_each(|&a| texels[a + c] = mean);
            }
        }
    }
}

/// `texels` and its mips after one another, each averaged from the one before in linear light.
fn mipped(mut texels: Vec<u8>, shape: Shape, out: &mut Vec<u8>) {
    let linear: [f32; 256] = std::array::from_fn(|v| (v as f32 / 255.0).powf(2.2));
    let mut side = shape.side;
    loop {
        if shape.compressed {
            bc7::encode(&texels, side, out);
        } else {
            out.extend_from_slice(&texels);
        }
        if side == 1 {
            return;
        }
        let half = side / 2;
        texels = (0..half * half)
            .flat_map(|i| {
                let at = (i / half * 2 * side + i % half * 2) * 4;
                let four = [at, at + 4, at + side * 4, at + side * 4 + 4];
                std::array::from_fn::<u8, 4, _>(|c| {
                    if c == 3 {
                        return (four.iter().map(|t| texels[t + 3] as u32).sum::<u32>() / 4) as u8;
                    }
                    let mean = four.iter().map(|t| linear[texels[t + c] as usize]).sum::<f32>() / 4.0;
                    (mean.powf(1.0 / 2.2) * 255.0).round() as u8
                })
            })
            .collect();
        side = half;
    }
}

const MAGIC: &[u8; 8] = b"atlastex";

/// Removes files [`write`] was cut off at: those a day old, as another start may be writing one now.
fn clear_unfinished(cache: &Path) {
    let start = format!("{}.", cache.file_stem().unwrap_or_default().to_string_lossy());
    for entry in cache.parent().and_then(|dir| std::fs::read_dir(dir).ok()).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let process = name.strip_prefix(&start).and_then(|n| n.strip_suffix(".tmp"));
        let age = entry.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok());
        if process.is_some_and(|p| p.parse::<u32>().is_ok()) && age.is_some_and(|a| a.as_secs() > 24 * 3600) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// Tells damaged bytes from those written: as FNV-1a, but eight bytes at a time.
fn checksum(parts: [&[u8]; 3]) -> [u8; 8] {
    let mix = |h: u64, v: u64| (h ^ v).wrapping_mul(0x0100_0000_01b3).rotate_left(23);
    let mut h = 0xcbf2_9ce4_8422_2325;
    for part in parts {
        let (words, rest) = part.as_chunks::<8>();
        h = words.iter().fold(h, |h, w| mix(h, u64::from_le_bytes(*w)));
        h = rest.iter().fold(h, |h, b| mix(h, *b as u64));
    }
    h.to_le_bytes()
}

fn read(path: &Path, key: &str, shape: Shape) -> Option<Layers> {
    let mut file = std::fs::File::open(path).ok()?;
    let mut head = vec![0; MAGIC.len() + 4 + key.len() + 8 + CHANNELS * 4 + broad::BYTES];
    file.read_exact(&mut head).ok()?;
    let (magic, rest) = head.split_at(MAGIC.len());
    let (length, rest) = rest.split_at(4);
    let (said, rest) = rest.split_at(key.len());
    let (sum, rest) = rest.split_at(8);
    let (repeats, broad) = rest.split_at(CHANNELS * 4);
    if magic != MAGIC || length != (key.len() as u32).to_le_bytes() || said != key.as_bytes() {
        return None;
    }
    if file.metadata().ok()?.len() != (head.len() + shape.bytes()) as u64 {
        return None;
    }
    let mut data = Vec::with_capacity(shape.bytes());
    file.read_to_end(&mut data).ok()?;
    if sum != checksum([repeats, broad, &data]) {
        return None;
    }
    let repeats = std::array::from_fn(|i| f32::from_le_bytes(std::array::from_fn(|b| repeats[i * 4 + b])));
    (data.len() == shape.bytes()).then_some(Layers { shape, repeats, broad: broad.to_vec(), data })
}

/// Written beside and then renamed, so another start never reads half of it.
fn write(path: &Path, key: &str, layers: &Layers) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let beside = path.with_extension(format!("{}.tmp", std::process::id()));
    let repeats = layers.repeats.map(f32::to_le_bytes);
    let repeats = repeats.as_flattened();
    let (length, sum) = ((key.len() as u32).to_le_bytes(), checksum([repeats, &layers.broad, &layers.data]));
    let written = || {
        let mut file = std::fs::File::create(&beside)?;
        for part in [&MAGIC[..], &length, key.as_bytes(), &sum, repeats, &layers.broad, &layers.data] {
            file.write_all(part)?;
        }
        drop(file);
        std::fs::rename(&beside, path)
    };
    written().inspect_err(|_| _ = std::fs::remove_file(&beside))
}

impl Layers {
    /// The array's image and the broad noise's, for the GPU alone: Bevy drops the bytes once
    /// they are there.
    pub fn images(self) -> [Image; 2] {
        let side = self.shape.side as u32;
        let mut image = Image::new_fill(
            Extent3d { width: 4, height: 4, depth_or_array_layers: 1 },
            TextureDimension::D2,
            &[0; 4],
            TextureFormat::Rgba8UnormSrgb,
            RenderAssetUsages::RENDER_WORLD,
        );
        let about = &mut image.texture_descriptor;
        about.size = Extent3d { width: side, height: side, depth_or_array_layers: CHANNELS as u32 };
        about.mip_level_count = self.shape.mips();
        if self.shape.compressed {
            about.format = TextureFormat::Bc7RgbaUnormSrgb;
        }
        image.data = Some(self.data);
        image.texture_view_descriptor = Some(TextureViewDescriptor { dimension: Some(TextureViewDimension::D2Array), ..default() });
        image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
            address_mode_u: ImageAddressMode::Repeat,
            address_mode_v: ImageAddressMode::Repeat,
            // Experiments: `nearmip` hard texels with blended mips, `nomip` no mips.
            mag_filter: hard_or_smooth(),
            min_filter: hard_or_smooth(),
            mipmap_filter: ImageFilterMode::Linear,
            lod_max_clamp: if crate::dev::exp("nomip") { 0.0 } else { 32.0 },
            ..default()
        });
        [image, broad::image(self.broad)]
    }
}

fn hard_or_smooth() -> ImageFilterMode {
    if crate::dev::exp("nearmip") || crate::dev::exp("nomip") { ImageFilterMode::Nearest } else { ImageFilterMode::Linear }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The cache gives back what was made, and only for the same files and shape.
    #[test]
    fn the_cache_holds_what_was_made() {
        let dir = std::env::temp_dir().join(format!("atlas-array-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for name in sources::NAMES {
            std::fs::create_dir_all(dir.join(name)).unwrap();
            image::RgbaImage::from_fn(16, 16, |x, y| image::Rgba([x as u8 * 9, y as u8 * 7, 80, 255])).save(dir.join(name).join("colour.png")).unwrap();
        }
        std::fs::write(dir.join("materials.yaml"), "grass: grass, 16\n").unwrap();
        let cache = dir.join("cache/terrain.bin");
        for shape in [Shape::new(16, true), Shape::new(32, false)] {
            let made = load(&dir, &cache, shape);
            assert_eq!(made.data.len(), shape.bytes());
            assert_eq!((made.repeats[0], made.repeats[1]), (1.0 / 16.0, 1.0 / 32.0));
            let (sources, _) = sources::find(&dir);
            assert_eq!(read(&cache, &key(&sources, shape), shape).as_ref(), Some(&made));
            assert_eq!(read(&cache, &key(&sources, Shape::new(8, true)), Shape::new(8, true)), None);
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// A flipped bit anywhere in it is found, and the array made again.
    #[test]
    fn a_damaged_cache_is_not_used() {
        let dir = std::env::temp_dir().join(format!("atlas-array-damaged-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (cache, shape) = (dir.join("terrain.bin"), Shape::new(16, true));
        let layers = Layers { shape, repeats: [0.5; CHANNELS], broad: vec![7; broad::BYTES], data: (0..shape.bytes()).map(|i| i as u8).collect() };
        write(&cache, "key", &layers).unwrap();
        assert_eq!(read(&cache, "key", shape).as_ref(), Some(&layers));
        let whole = std::fs::read(&cache).unwrap();
        let head = MAGIC.len() + 4 + 3 + 8;
        for at in [head, head + CHANNELS * 4 + 5, whole.len() - shape.bytes(), whole.len() - 1] {
            let mut damaged = whole.clone();
            damaged[at] ^= 4;
            std::fs::write(&cache, damaged).unwrap();
            assert_eq!(read(&cache, "key", shape), None, "byte {at}");
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// What another start may still be writing stays, and what isn't ours.
    #[test]
    fn unfinished_files_go_after_a_day() {
        let dir = std::env::temp_dir().join(format!("atlas-array-left-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let old = std::time::SystemTime::now() - std::time::Duration::from_secs(25 * 3600);
        for (name, aged) in [("terrain.1.tmp", true), ("terrain.2.tmp", false), ("terrain.bin", true), ("terrain.mine.tmp", true), ("other.1.tmp", true)] {
            let file = std::fs::File::create(dir.join(name)).unwrap();
            if aged {
                file.set_modified(old).unwrap();
            }
        }
        clear_unfinished(&dir.join("terrain.bin"));
        let mut left: Vec<String> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        left.sort();
        assert_eq!(left, ["other.1.tmp", "terrain.2.tmp", "terrain.bin", "terrain.mine.tmp"]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// The limit on memory: what is shipped is 11 MB, and the plain format no more.
    #[test]
    fn the_array_stays_small() {
        assert!(Shape::new(1024, true).bytes() < 11_200_000);
        assert!(Shape::new(1024, false).bytes() <= Shape::new(1024, true).bytes() + 1024);
    }
}
