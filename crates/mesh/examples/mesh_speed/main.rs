//! What meshing a chunk costs, step by step, on real chunks of every kind.
//!
//! ```bash
//! cargo run --release -p atlas-mesh --example mesh_speed            # the steps, by kind
//! ```

mod before;
mod places;

use std::{hint::black_box, time::Instant};

use atlas_mesh::{transition::add_patch, Masks, Surface};
use places::{Chunk, KINDS};

/// The app's allocator, so the numbers match what the app pays.
#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

const RUNS: usize = 9;

/// The best and the middle time of some runs, in microseconds.
fn time<T>(mut f: impl FnMut() -> T) -> [f64; 2] {
    black_box(f());
    let mut t: Vec<f64> = (0..RUNS)
        .map(|_| {
            let start = Instant::now();
            black_box(f());
            start.elapsed().as_nanos() as f64 / 1000.0
        })
        .collect();
    t.sort_by(f64::total_cmp);
    [t[0], t[RUNS / 2]]
}

const STEPS: [&str; 11] = ["masks", "find cells", "edges, ids", "positions", "normals", "emit", "bounds", "sky light", "pack", "seams", "ALL"];

fn steps(c: &Chunk) -> [[f64; 2]; STEPS.len()] {
    let b = &c.buffer;
    let masks = Masks::of_buffer(b);
    let walk = [
        time(|| before::surface::<{ before::CELLS }>(b, &masks)),
        time(|| before::surface::<{ before::EDGES_FOUND }>(b, &masks)),
        time(|| before::surface::<{ before::POSITIONS }>(b, &masks)),
        time(|| before::surface::<{ before::NORMALS }>(b, &masks)),
        time(|| before::surface::<{ before::ALL }>(b, &masks)),
    ];
    let more = |i: usize| [0, 1].map(|k| walk[i][k] - walk[i - 1][k]);
    let surface = before::surface::<{ before::ALL }>(b, &masks);
    let light = before::sky_light(b, c.open_top);
    let copy = time(|| surface.clone());
    let pack = time(|| before::pack(surface.clone(), |p| before::light_at(&light, b, p)));
    let seams = time(|| {
        for (face, sheet) in c.coarse.iter().enumerate() {
            let mut s = Surface::default();
            add_patch(&mut s, b, face, sheet);
            black_box(before::pack(s, |p| before::light_at(&light, b, p)));
        }
    });
    let mut out = [time(|| before::masks(b)), walk[0], more(1), more(2), more(3), more(4), time(|| before::bounds(&surface)), time(|| before::sky_light(b, c.open_top)), [0, 1].map(|k| pack[k] - copy[k]), seams, [0.0; 2]];
    out[STEPS.len() - 1] = [0, 1].map(|k| out.iter().map(|s| s[k]).sum());
    out
}

fn main() {
    let chunks = places::chunks();
    for kind in KINDS {
        let of: Vec<&Chunk> = chunks.iter().filter(|c| c.kind == kind).collect();
        let mut levels = [0; 7];
        of.iter().for_each(|c| levels[c.key.level as usize] += 1);
        println!("{kind}: {} chunks, by level {levels:?}", of.len());
    }
    print!("{:<12}", "us a chunk");
    KINDS.iter().for_each(|k| print!("{k:>16}"));
    println!("   (best / middle)");
    let mut sums = vec![[[0.0; 2]; STEPS.len()]; KINDS.len()];
    let mut size = vec![[0usize; 2]; KINDS.len()];
    for c in &chunks {
        let k = KINDS.iter().position(|k| *k == c.kind).unwrap();
        let n = chunks.iter().filter(|o| o.kind == c.kind).count() as f64;
        for (sum, t) in sums[k].iter_mut().zip(steps(c)) {
            *sum = [sum[0] + t[0] / n, sum[1] + t[1] / n];
        }
        let s = before::surface::<{ before::ALL }>(&c.buffer, &Masks::of_buffer(&c.buffer));
        size[k][0] += s.triangle_count() / n as usize;
        size[k][1] += s.vertex_count() / n as usize;
    }
    for (i, step) in STEPS.iter().enumerate() {
        print!("{step:<12}");
        sums.iter().for_each(|s| print!("{:>16}", format!("{:.0} / {:.0}", s[i][0], s[i][1])));
        println!();
    }
    for (i, what) in ["triangles", "vertices"].iter().enumerate() {
        print!("{what:<12}");
        size.iter().for_each(|s| print!("{:>16}", s[i]));
        println!();
    }
}
