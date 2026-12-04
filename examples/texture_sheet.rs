//! Writes every terrain texture layer (mip 0) side by side, each tiled 3×3
//! and scaled up, as a PPM: to look at the textures without the game.
//!
//! ```bash
//! cargo run --release --example texture_sheet -- sheet.ppm
//! ```

use bevy_verse::voxel_terrain::render::textures::{terrain_textures, LAYERS, SIZE, VARIANTS};

fn main() {
    let path = std::env::args().nth(1).unwrap_or_else(|| "sheet.ppm".into());
    let image = terrain_textures();
    let data = image.data.expect("texture data");
    // Each layer's mips follow it; mip 0 is first.
    let per_layer: usize = (0..=SIZE.ilog2()).map(|m| ((SIZE >> m) * (SIZE >> m) * 4) as usize).sum();
    let (scale, tiles) = (4, 3);
    let side = SIZE as usize * tiles * scale;
    let (cols, rows) = (VARIANTS as usize, (LAYERS / VARIANTS) as usize);
    let (w, h) = (cols * (side + 8), rows * (side + 8));
    let mut out = vec![255u8; w * h * 3];
    for layer in 0..LAYERS as usize {
        let base = layer * per_layer;
        let (ox, oy) = (layer % cols * (side + 8), layer / cols * (side + 8));
        for y in 0..side {
            for x in 0..side {
                let (tx, ty) = (x / scale % SIZE as usize, y / scale % SIZE as usize);
                let t = base + (ty * SIZE as usize + tx) * 4;
                let o = ((oy + y) * w + ox + x) * 3;
                out[o..o + 3].copy_from_slice(&data[t..t + 3]);
            }
        }
    }
    let mut file = format!("P6\n{w} {h}\n255\n").into_bytes();
    file.extend_from_slice(&out);
    std::fs::write(&path, file).expect("write");
    println!("wrote {path} ({w}×{h})");
}
