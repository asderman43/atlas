//! Compares two screenshots pixel by pixel: how many differ, by how much,
//! and where (the box round them). For checking that culling changes
//! nothing on screen.
//!
//! ```bash
//! cargo run --release --example image_diff -- a.png b.png [threshold] [y0-y1] [r,g,b]
//! ```
//!
//! With a sky colour, also the holes: pixels of `b` that are sky where `a` has ground. While
//! moving, detail levels swap a frame sooner or later, which differs and is no hole.

use bevy::{
    asset::RenderAssetUsages,
    image::{CompressedImageFormats, Image, ImageSampler, ImageType},
};

fn load(path: &str) -> Image {
    let bytes = std::fs::read(path).unwrap_or_else(|e| panic!("{path}: {e}"));
    Image::from_buffer(&bytes, ImageType::Extension("png"), CompressedImageFormats::NONE, true, ImageSampler::Default, RenderAssetUsages::default())
        .unwrap_or_else(|e| panic!("{path}: {e}"))
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let (a, b) = (load(&args[1]), load(&args[2]));
    let threshold: u8 = args.get(3).and_then(|t| t.parse().ok()).unwrap_or(8);
    let (w, h) = (a.width() as usize, a.height() as usize);
    // Only rows y0..y1 (to leave out text drawn over the view).
    let rows = args.get(4).and_then(|r| r.split_once('-')).and_then(|(a, b)| Some((a.parse().ok()?, b.parse::<usize>().ok()?.min(h)))).unwrap_or((0, h));
    assert_eq!((w, h), (b.width() as usize, b.height() as usize), "sizes differ");
    let (da, db) = (a.data.as_ref().unwrap(), b.data.as_ref().unwrap());
    let channels = da.len() / (w * h);
    let sky: Option<Vec<u8>> = args.get(5).map(|s| s.split(',').map(|v| v.parse().expect("r,g,b")).collect());
    let mut holes = 0usize;
    let (mut count, mut worst) = (0usize, 0u8);
    let (mut lo, mut hi) = ((usize::MAX, usize::MAX), (0, 0));
    for y in rows.0..rows.1 {
        for x in 0..w {
            let i = (x + w * y) * channels;
            let d = (0..3.min(channels)).map(|c| da[i + c].abs_diff(db[i + c])).max().unwrap();
            worst = worst.max(d);
            if d > threshold {
                let is_sky = |d: &[u8]| sky.as_ref().is_some_and(|s| s.iter().zip(&d[i..]).all(|(a, b)| a.abs_diff(*b) <= 1));
                holes += (is_sky(db) && !is_sky(da)) as usize;
                count += 1;
                lo = (lo.0.min(x), lo.1.min(y));
                hi = (hi.0.max(x), hi.1.max(y));
            }
        }
    }
    println!("{count} of {} pixels differ by more than {threshold} (worst {worst})", w * h);
    if sky.is_some() {
        println!("{holes} holes: sky in the second, ground in the first");
    }
    if count > 0 {
        println!("within x {}..={}, y {}..={}", lo.0, hi.0, lo.1, hi.1);
    }
}
