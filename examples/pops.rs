//! Finds pops in a run of frames (`BEVY_VERSE_FRAMES`): pixels that change
//! in one frame and change back in the next (something vanishing for a
//! frame or a few), as against steady motion. Prints the worst frames.
//!
//! ```bash
//! cargo run --release --example pops -- dir/f 150 [y0-y1] [span]
//! ```
//! reads `dir/f_000.png` .. `dir/f_149.png`; `span` (default 1) is how many
//! frames a pop may last.

use bevy::{
    asset::RenderAssetUsages,
    image::{CompressedImageFormats, Image, ImageSampler, ImageType},
};

/// Downsampled to this many pixels a side's step, as grey.
const STEP: usize = 4;

fn load(path: &str) -> (usize, usize, Vec<[u8; 3]>) {
    let bytes = std::fs::read(path).unwrap_or_else(|e| panic!("{path}: {e}"));
    let image = Image::from_buffer(&bytes, ImageType::Extension("png"), CompressedImageFormats::NONE, true, ImageSampler::Default, RenderAssetUsages::default())
        .unwrap_or_else(|e| panic!("{path}: {e}"));
    let (w, h) = (image.width() as usize, image.height() as usize);
    let data = image.data.as_ref().unwrap();
    let c = data.len() / (w * h);
    let (sw, sh) = (w / STEP, h / STEP);
    let mut out = Vec::with_capacity(sw * sh);
    for y in 0..sh {
        for x in 0..sw {
            let i = ((y * STEP) * w + x * STEP) * c;
            out.push([data[i], data[i + 1], data[i + 2]]);
        }
    }
    (sw, sh, out)
}

fn differs(a: [u8; 3], b: [u8; 3]) -> bool {
    (0..3).any(|i| a[i].abs_diff(b[i]) > 40)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let stem = &args[1];
    let n: usize = args[2].parse().unwrap();
    let frames: Vec<_> = (0..n).map(|i| load(&format!("{stem}_{i:03}.png"))).collect();
    let (w, h) = (frames[0].0, frames[0].1);
    let (y0, y1) = args
        .get(3)
        .and_then(|r| r.split_once('-'))
        .map(|(a, b)| (a.parse::<usize>().unwrap() / STEP, (b.parse::<usize>().unwrap() / STEP).min(h)))
        .unwrap_or((0, h));
    let span: usize = args.get(4).and_then(|s| s.parse().ok()).unwrap_or(1);
    let mut pops = Vec::new();
    for i in 1..n.saturating_sub(span) {
        let (a, c) = (&frames[i - 1].2, &frames[i + span].2);
        let mut count = 0;
        for y in y0..y1 {
            for x in 0..w {
                let p = y * w + x;
                // Changed in every frame of the span, back after it.
                if !differs(a[p], c[p]) && (i..i + span).all(|k| differs(a[p], frames[k].2[p])) {
                    count += 1;
                }
            }
        }
        pops.push((count as f32 / (w * (y1 - y0)) as f32, i));
    }
    pops.sort_by(|a, b| b.0.total_cmp(&a.0));
    for (share, i) in pops.iter().take(8) {
        println!("frame {i:3}: {:.2}% popped", share * 100.0);
    }
}
