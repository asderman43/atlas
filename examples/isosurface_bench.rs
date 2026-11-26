//! Timing harness for the two extractors.
//!
//! ```bash
//! cargo run --release --example isosurface_bench
//! ```
//!
//! Each field is run four ways: every (method, pooled) pair. "cold" builds a
//! fresh [`ExtractionScratch`] per extraction, which is what allocating every
//! buffer per chunk costs; "pooled" reuses one, which is what the subsystem
//! actually does. The gap between them is the allocation bill.
//!
//! Release only. The dev profile builds this crate at `opt-level = 1`, which
//! makes the numbers meaningless.

use std::time::{Duration, Instant};

/// The app's allocator, so the numbers match what the app pays. See `main.rs`.
#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

use bevy_verse::voxel_terrain::isosurface::{
    extract_with, flying_edges, test_maps, ExtractionJob, ExtractionScratch, Method, VoxelBuffer,
};

/// Extractions per measurement. Small fields get more, to stay out of the
/// timer's noise floor.
fn runs_for(size: usize) -> usize {
    match size {
        0..=16 => 400,
        17..=32 => 100,
        _ => 25,
    }
}

struct Timing {
    mean: Duration,
    best: Duration,
    /// Mean time for `Surface::into_mesh` on the result, which is where the
    /// normals used to be computed.
    mesh: Duration,
    triangles: usize,
    vertices: usize,
}

/// Times `runs` extractions, after one warm-up that is not counted.
fn time(job: &ExtractionJob, pooled: bool, runs: usize) -> Timing {
    let mut scratch = ExtractionScratch::new();

    // Warm up: page in the field, and let a pooled run reach its high-water
    // mark so the measurement is of a steady-state pool, not of its first fill.
    let surface = extract_with(&mut scratch, job);

    let mut total = Duration::ZERO;
    let mut best = Duration::MAX;
    let mut mesh = Duration::ZERO;

    for _ in 0..runs {
        // A cold run pays for its buffers, including dropping the last set.
        let mut cold = ExtractionScratch::new();
        let scratch = if pooled { &mut scratch } else { &mut cold };

        let start = Instant::now();
        let surface = extract_with(scratch, job);
        let elapsed = start.elapsed();

        // Keep the result alive across the timer so the whole call cannot be
        // optimized out.
        std::hint::black_box(&surface);

        total += elapsed;
        best = best.min(elapsed);

        // The copy is not what is being measured, so it happens off the clock.
        let owned = surface.clone();
        let start = Instant::now();
        std::hint::black_box(owned.into_mesh());
        mesh += start.elapsed();
    }

    Timing {
        mean: total / runs as u32,
        best,
        mesh: mesh / runs as u32,
        triangles: surface.triangle_count(),
        vertices: surface.vertex_count(),
    }
}

fn bench(name: &str, buffer: VoxelBuffer) {
    let size = buffer.size();
    let runs = runs_for(size);

    println!("\n{name}  ({size}^3, {} cells, {runs} runs)", cells(&buffer));
    println!(
        "  {:<22} {:>10} {:>10} {:>10} {:>12} {:>10}",
        "", "mean", "best", "into_mesh", "triangles", "vertices",
    );

    for method in [Method::FlyingEdges, Method::MarchingCubes] {
        let job = ExtractionJob {
            buffer: buffer.clone(),
            method,
            interpolate: true,
            crease: true,
        };

        let cold = time(&job, false, runs);
        let warm = time(&job, true, runs);

        for (label, t) in [("cold", &cold), ("pooled", &warm)] {
            println!(
                "  {:<22} {:>10} {:>10} {:>10} {:>12} {:>10}",
                format!("{method:?}/{label}"),
                format!("{:.3}ms", t.mean.as_secs_f64() * 1000.0),
                format!("{:.3}ms", t.best.as_secs_f64() * 1000.0),
                format!("{:.3}ms", t.mesh.as_secs_f64() * 1000.0),
                t.triangles,
                t.vertices,
            );
        }

        let saved = cold.mean.as_secs_f64() / warm.mean.as_secs_f64();
        println!("  {:<22} pooling is {saved:.2}x", "");
    }

    // Flying edges before its crease pass, to show what the hard edges cost:
    // the time, and the vertices they add.
    let mut scratch = ExtractionScratch::new();
    let welded = flying_edges::extract_into(&mut scratch, &buffer, true);
    let mut total = Duration::ZERO;
    for _ in 0..runs {
        let start = Instant::now();
        std::hint::black_box(flying_edges::extract_into(&mut scratch, &buffer, true));
        total += start.elapsed();
    }
    let creased = extract_with(
        &mut scratch,
        &ExtractionJob {
            buffer,
            method: Method::FlyingEdges,
            interpolate: true,
            crease: true,
        },
    );
    println!(
        "  {:<22} {:>10} {:>10} {:>10} {:>12} {:>10}   crease adds {} vertices",
        "FlyingEdges/no crease",
        format!("{:.3}ms", (total / runs as u32).as_secs_f64() * 1000.0),
        "",
        "",
        welded.triangle_count(),
        welded.vertex_count(),
        creased.vertex_count() - welded.vertex_count(),
    );
}

fn cells(buffer: &VoxelBuffer) -> usize {
    buffer.cells_per_axis().pow(3)
}

fn main() {
    println!("isosurface extraction, {} ", std::env::consts::ARCH);

    // Mostly-empty with a solid core: what the trim exists for, and the shape
    // real terrain chunks are closest to.
    bench("sphere", test_maps::sphere(64, 24.0));
    bench("sphere", test_maps::sphere(32, 12.0));
    // Dense noise: near-worst case, a surface through almost every cell.
    bench("pseudo_random", test_maps::pseudo_random(32, 0x1234_5678));
    // A slab, and a small chunk of the size the terrain system uses.
    bench("flat_slab", test_maps::flat_slab(32));
    bench("solid_cube", test_maps::solid_cube(16));
    // Sharp edges: what crease splitting is for.
    bench("box_sdf", test_maps::box_sdf(32, 9.3));
}
