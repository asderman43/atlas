//! Draws the terrain's own textures and writes them where the game reads them:
//! `assets/textures/terrain/<material>/colour.png` and `height.png`.
//!
//! ```bash
//! cargo run --release --example make_textures -- assets/textures/terrain [grass]
//! ```
//!
//! It writes over what is there; name materials to draw only those. Each picture
//! covers 32 units, wraps round on both axes, and keeps the palette its material
//! had when the game drew it in code (`docs/design/art-direction.md`: colour
//! first, detail second). None has a feature large enough to be known again.

mod canvas;
mod materials;

fn main() {
    let mut args = std::env::args().skip(1);
    let dir = std::path::PathBuf::from(args.next().unwrap_or_else(|| "assets/textures/terrain".into()));
    let only: Vec<String> = args.collect();
    for (name, draw) in materials::ALL {
        if !only.is_empty() && !only.iter().any(|n| n == name) {
            continue;
        }
        let canvas = draw();
        let folder = dir.join(name);
        std::fs::create_dir_all(&folder).expect("make the folder");
        write(&folder.join("colour.png"), canvas.colour().into());
        write(&folder.join("height.png"), canvas.height().into());
        println!("drew {}", folder.display());
    }
}

/// As small as PNG gets: these files are in the repository.
fn write(path: &std::path::Path, picture: image::DynamicImage) {
    use image::codecs::png::{CompressionType, FilterType, PngEncoder};
    let file = std::io::BufWriter::new(std::fs::File::create(path).expect("make the file"));
    picture.write_with_encoder(PngEncoder::new_with_quality(file, CompressionType::Best, FilterType::Adaptive)).expect("write the picture");
}
