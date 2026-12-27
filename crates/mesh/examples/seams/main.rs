//! Ways to close the seam between chunks of two levels, on real chunks: what each costs, what it
//! writes, and how well the two levels' samples agree. `docs/research/seam-alternative.md`.
//!
//! ```bash
//! cargo run --release -p atlas-mesh --example seams
//! ```

mod bent;
#[path = "../mesh_speed/places.rs"]
mod places;
mod strip;

use std::{hint::black_box, time::Instant};

use atlas_mesh::{caps, chunk, sky::Sky, sun::Sun, transition::{packed_patch, patch, Sheet}, Masks, Packed};
use atlas_world::{edits::Overlay, generator::WorldGen, lod::{coarse_face, node_buffer, BoundsCache}};
use places::{Chunk, KINDS};

/// The app's allocator, so the numbers match what the app pays.
#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

/// The middle time of nine runs, in microseconds.
fn time<T>(mut f: impl FnMut() -> T) -> f64 {
    black_box(f());
    let mut t: Vec<f64> = (0..9)
        .map(|_| {
            let start = Instant::now();
            black_box(f());
            start.elapsed().as_nanos() as f64 / 1000.0
        })
        .collect();
    t.sort_by(f64::total_cmp);
    t[4]
}

const WAYS: [&str; 9] = ["coarse samples", "patches (now)", "tables", "tables, dark", "outlines", "caps", "bend + mesh", "mesh", "samples"];

fn size(meshes: &[Packed]) -> [f64; 2] {
    let bytes = |m: &Packed| 24 * m.positions.len() + 2 * m.indexes.len();
    [meshes.iter().map(|m| m.triangle_count()).sum::<usize>() as f64, meshes.iter().map(bytes).sum::<usize>() as f64 / 1024.0]
}

/// The area a flat mesh covers, seen from the side `face` points to less from the other.
fn area(m: &Packed, face: usize) -> f64 {
    let at: Vec<_> = m.indexes.iter().map(|i| bevy_math::Vec3::from(m.positions[i]).as_dvec3()).collect();
    let sum: f64 = at.as_chunks::<3>().0.iter().map(|[a, b, c]| (b - a).cross(c - a)[face / 2] / 2.0).sum();
    if face.is_multiple_of(2) { -sum } else { sum }
}

/// How the shared samples and the contours of two levels agree.
#[derive(Default)]
struct Agree {
    shared: usize,
    /// Of those, by a cell of the coarse contour.
    near: usize,
    differ: usize,
    cells: usize,
    odd: usize,
    /// Cut cells a side of which the fine contour crosses twice and the coarse one doesn't: no
    /// vertex to move there.
    lone: usize,
    bent: (usize, usize, f32),
}

impl Agree {
    fn add(&mut self, fine: &Sheet, coarse: &Sheet) {
        let c = |i, j| coarse.get(i, j).is_solid();
        let f = |u, v| fine.get(u, v).is_solid();
        for j in 0..coarse.n {
            for i in 0..coarse.n {
                self.shared += 1;
                self.differ += (c(i, j) != f(2 * i, 2 * j)) as usize;
                let near = (i.saturating_sub(1)..(i + 2).min(coarse.n)).any(|a| (j.saturating_sub(1)..(j + 2).min(coarse.n)).any(|b| c(a, b) != c(i, j)));
                self.near += near as usize;
            }
        }
        for j in 0..coarse.n - 1 {
            for i in 0..coarse.n - 1 {
                let nine: Vec<bool> = (0..9).map(|k| f(2 * i + k % 3, 2 * j + k / 3)).collect();
                let four = [c(i, j), c(i + 1, j), c(i, j + 1), c(i + 1, j + 1)];
                if nine.iter().chain(&four).all(|s| *s == nine[0]) {
                    continue;
                }
                self.cells += 1;
                self.odd += ([nine[0], nine[2], nine[6], nine[8]] != four) as usize;
                self.lone += [(0, 1, 2), (6, 7, 8), (0, 3, 6), (2, 5, 8)].iter().any(|&(a, m, b)| nine[a] == nine[b] && nine[m] != nine[a]) as usize;
            }
        }
        let b = bent::off(coarse);
        self.bent = (self.bent.0 + b.0, self.bent.1 + b.1, self.bent.2.max(b.2));
    }

    fn show(&self, what: &str) {
        let share = |a: usize, b: usize| 100.0 * a as f64 / b.max(1) as f64;
        println!("{what:<12}{:>9} shared, {} differ ({:.4} %; {:.3} % of the {} by the contour); {} cut cells, {} odd ({:.3} %), {} with a lone fine bulge ({:.1} %); bent: {} crossings, {} off ({:.0} %), worst {:.3} cells",
            self.shared, self.differ, share(self.differ, self.shared), share(self.differ, self.near), self.near, self.cells, self.odd, share(self.odd, self.cells), self.lone, share(self.lone, self.cells), self.bent.0, self.bent.1, share(self.bent.1, self.bent.0), self.bent.2);
    }
}

fn main() {
    let gen = WorldGen::default();
    let chunks: Vec<Chunk> = places::chunks().into_iter().filter(|c| !c.coarse.is_empty()).collect();
    let mut sizes = Vec::new();
    println!("us a chunk, all six faces, middle of 9");
    print!("{:<12}{:>7}", "", "chunks");
    WAYS.iter().for_each(|w| print!("{w:>16}"));
    println!();
    for kind in KINDS {
        let of: Vec<&Chunk> = chunks.iter().filter(|c| c.kind == kind).collect();
        let (mut us, mut bytes) = ([0.0; WAYS.len()], [[0.0; 2]; 4]);
        let mut outline_bytes = 0.0;
        for c in &of {
            let masks = Masks::of_buffer(&c.buffer);
            let sky = Sky::of(&masks, c.open_top);
            // No land: the chunk's own shadows only.
            let land = |_| 1.0;
            let sun = Sun::of(&masks, &land);
            let faces = || c.coarse.iter().enumerate();
            let now = || faces().filter_map(|(f, s)| { let mut p = packed_patch(&c.buffer, f, s)?; p.light(&masks, &sky); Some(p) }).collect::<Vec<_>>();
            let tables = || faces().filter_map(|(f, s)| { let mut p = strip::strip(&Sheet::of_face(&c.buffer, f), s, f)?.0; p.light(&masks, &sky); Some(p) }).collect::<Vec<_>>();
            let dark = || faces().filter_map(|(f, s)| strip::strip(&Sheet::of_face(&c.buffer, f), s, f)).collect::<Vec<_>>();
            let outlines = || (0..6).filter_map(|f| caps::Outline::of(&c.buffer, &masks, &sky, &sun, f)).collect::<Vec<_>>();
            let kept = outlines();
            outline_bytes += kept.iter().map(|o| o.bytes()).sum::<usize>() as f64 / of.len() as f64;
            let capped = || kept.iter().map(|o| o.cap()).collect::<Vec<_>>();
            for (f, s) in faces() {
                let fine = Sheet::of_face(&c.buffer, f);
                let want: f64 = patch(&fine, s).iter().map(|p| {
                    let k = &p.corners;
                    let a: f32 = (0..k.len()).map(|i| k[i].perp_dot(k[(i + 1) % k.len()])).sum::<f32>() / 2.0;
                    if p.fine_solid { a as f64 } else { -a as f64 }
                }).sum();
                let got = strip::strip(&fine, s, f).map_or(0.0, |(p, _)| area(&p, f));
                assert!((want - got).abs() < 0.05, "{:?} face {f}: the tables cover {got}, the patch {want}", c.key);
            }
            let mut buffer = c.buffer.clone();
            let mut bent = || {
                faces().for_each(|(f, s)| bent::bend(&mut buffer, f, s));
                let masks = Masks::of_buffer(&buffer);
                chunk::mesh(&buffer, &masks, &Sky::of(&masks, c.open_top), &Sun::of(&masks, &land))
            };
            let mesh = || { let masks = Masks::of_buffer(&c.buffer); chunk::mesh(&c.buffer, &masks, &Sky::of(&masks, c.open_top), &Sun::of(&masks, &land)) };
            let none = Overlay::default();
            let times = [
                time(|| (0..6).map(|f| coarse_face(c.key, f, &gen, &none)).collect::<Vec<_>>()),
                time(now), time(tables), time(dark), time(outlines), time(capped), time(&mut bent), time(mesh),
                time(|| node_buffer(c.key, &gen, &none, &BoundsCache::default())),
            ];
            us.iter_mut().zip(times).for_each(|(s, t)| *s += t / of.len() as f64);
            for (sum, s) in bytes.iter_mut().zip([size(&now()), size(&tables()), size(&capped()), size(&mesh().into_iter().collect::<Vec<_>>())]) {
                (0..2).for_each(|i| sum[i] += s[i] / of.len() as f64);
            }
        }
        print!("{kind:<12}{:>7}", of.len());
        us.iter().for_each(|t| print!("{t:>16.1}"));
        println!();
        sizes.push((kind, bytes, outline_bytes / 1024.0));
    }
    println!("\ntriangles / KB a chunk, six faces: now, tables, caps; the chunk's own");
    for (kind, s, kept) in sizes {
        println!("{kind:<12}{}", s.map(|[t, kb]| format!("{:>16}", format!("{t:.0} / {kb:.0}"))).concat() + &format!("   outlines {kept:.1} KB"));
    }
    println!("\nhow two levels agree on their shared faces");
    let of = |keep: &dyn Fn(&Chunk) -> bool| {
        let mut a = Agree::default();
        for c in chunks.iter().filter(|c| c.kind != "edited" && keep(c)) {
            c.coarse.iter().enumerate().for_each(|(f, s)| a.add(&Sheet::of_face(&c.buffer, f), s));
        }
        a
    };
    for level in 0..6 {
        of(&|c| c.key.level == level).show(&format!("level {level}"));
    }
    for kind in &KINDS[1..5] {
        of(&|c| c.kind == *kind).show(kind);
    }
}
