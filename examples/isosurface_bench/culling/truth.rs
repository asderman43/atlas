//! What is really in sight: a line per pixel of a cube round the eye, through the
//! chunks' own triangles, a cell at a time.
//!
//! It shares no code with any method, the baseline's line test included: it reads
//! the buffer's samples and the mesh that is drawn, and nothing of
//! `atlas_visibility`. A line ends at the first triangle it meets. Where levels meet
//! the game closes the crack with a patch; here a line that gets into a cell of
//! rock without meeting a triangle came by a crack, and ends there.

use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

use bevy::{math::{IVec3, Vec3}, platform::collections::HashMap};
use atlas_mesh::Surface;
use atlas_voxel::{VoxelBuffer, APRON};
use atlas_world::{lod::{NodeKey, LEVELS}, terrain::STRIDE};

use super::world::{Known, World, THREADS};

/// Cells a side, and the first owned one.
const N: usize = STRIDE;
const A: usize = APRON;

/// A chunk's triangles, found by cell.
pub struct Mesh {
    /// Per row of owned cells (`y + N z`), those the surface passes through, and those
    /// all rock.
    cut: Box<[u64]>,
    rock: Box<[u64]>,
    /// Per row, how many cut cells lie before it; per cut cell, its first triangle.
    before: Box<[u32]>,
    first: Box<[u32]>,
    triangles: Box<[[u32; 3]]>,
    positions: Box<[Vec3]>,
}

impl Mesh {
    pub fn new(buffer: &VoxelBuffer, surface: &Surface) -> Mesh {
        let (mut cut, mut rock) = (vec![0u64; N * N], vec![0u64; N * N]);
        for z in 0..N {
            for y in 0..N {
                for x in 0..N {
                    let solid = (0..8).filter(|i| buffer.get(A + x + (i & 1), A + y + (i >> 1 & 1), A + z + (i >> 2)).is_solid()).count();
                    cut[y + N * z] |= ((1..8).contains(&solid) as u64) << x;
                    rock[y + N * z] |= ((solid == 8) as u64) << x;
                }
            }
        }
        let mut before = Vec::with_capacity(N * N + 1);
        let mut count = 0;
        for row in &cut {
            before.push(count);
            count += row.count_ones();
        }
        let rank = |c: IVec3| {
            let inside = c.cmpge(IVec3::ZERO).all() && c.cmplt(IVec3::splat(N as i32)).all();
            let row = (c.y + N as i32 * c.z) as usize;
            (inside && cut[row] >> c.x & 1 != 0).then(|| before[row] + (cut[row] & ((1 << c.x) - 1)).count_ones())
        };
        let mut of: Vec<(u32, [u32; 3])> = surface
            .indices
            .chunks_exact(3)
            .map(|t| {
                let p = t.iter().map(|&i| surface.positions[i as usize]).sum::<Vec3>() / 3.0 - A as f32;
                // One lying in the wall between two cells is of the one that is cut.
                let cell = [Vec3::ZERO, Vec3::splat(-1e-3), Vec3::splat(1e-3)].iter().find_map(|d| rank((p + *d).floor().as_ivec3()));
                (cell.expect("a triangle in no cut cell"), [t[0], t[1], t[2]])
            })
            .collect();
        of.sort_unstable_by_key(|t| t.0);
        let mut first = vec![0u32; count as usize + 1];
        for t in &of {
            first[t.0 as usize + 1] += 1;
        }
        for i in 1..first.len() {
            first[i] += first[i - 1];
        }
        Mesh { cut: cut.into(), rock: rock.into(), before: before.into(), first: first.into(), triangles: of.into_iter().map(|t| t.1).collect(), positions: surface.positions.iter().map(|p| *p - A as f32).collect() }
    }

    /// Follows a line (`o + d t`, in owned cells) from `t` to `end`: whether it meets a
    /// triangle, or gets into rock.
    fn stops(&self, o: Vec3, d: Vec3, t: f32, end: f32) -> bool {
        let p = o + d * t;
        let mut c = p.floor().as_ivec3().clamp(IVec3::ZERO, IVec3::splat(N as i32 - 1));
        let step = d.signum().as_ivec3();
        let each = d.abs().recip();
        let mut next = Vec3::ZERO;
        for i in 0..3 {
            next[i] = if d[i] == 0.0 { f32::INFINITY } else { ((c[i] + (d[i] > 0.0) as i32) as f32 - o[i]) / d[i] };
        }
        loop {
            let row = (c.y + N as i32 * c.z) as usize;
            if self.rock[row] >> c.x & 1 != 0 {
                return true;
            }
            if self.cut[row] >> c.x & 1 != 0 {
                let i = (self.before[row] + (self.cut[row] & ((1 << c.x) - 1)).count_ones()) as usize;
                if self.triangles[self.first[i] as usize..self.first[i + 1] as usize].iter().any(|t| meets(o, d, t.map(|v| self.positions[v as usize]))) {
                    return true;
                }
            }
            let axis = if next.x <= next.y && next.x <= next.z { 0 } else if next.y <= next.z { 1 } else { 2 };
            if next[axis] >= end {
                return false;
            }
            c[axis] += step[axis];
            if c[axis] < 0 || c[axis] >= N as i32 {
                return false;
            }
            next[axis] += each[axis];
        }
    }
}

/// Whether a line meets a triangle, its edges counted in.
fn meets(o: Vec3, d: Vec3, [a, b, c]: [Vec3; 3]) -> bool {
    let (e, f) = (b - a, c - a);
    let p = d.cross(f);
    let det = e.dot(p);
    if det.abs() < 1e-12 {
        return false;
    }
    let s = (o - a) / det;
    let u = s.dot(p);
    let q = s.cross(e);
    let v = d.dot(q);
    u >= -1e-5 && v >= -1e-5 && u + v <= 1.00001 && f.dot(q) > 0.0
}

/// Pixels in which each chunk is in sight.
pub type InSight = HashMap<NodeKey, u32>;

/// The direction of pixel `i` of a cube of `side` pixels.
fn pixel(i: usize, side: usize) -> Vec3 {
    let (face, i) = (i / (side * side), i % (side * side));
    let at = |v: usize| 2.0 * (v as f32 + 0.5) / side as f32 - 1.0;
    let (u, v) = (at(i % side), at(i / side));
    let s = if face % 2 == 0 { 1.0 } else { -1.0 };
    match face / 2 {
        0 => Vec3::new(s, u, v),
        1 => Vec3::new(u, s, v),
        _ => Vec3::new(u, v, s),
    }
    .normalize()
}

/// What a line from `eye` along `d` meets first.
pub fn first(chunks: &HashMap<NodeKey, (u32, &Known)>, eye: Vec3, d: Vec3) -> Option<u32> {
    let mut t = 0.0f32;
    let mut level = 0u8;
    let mut last: Option<(u8, u32)> = None;
    while t < 6000.0 {
        let p = (eye + d * (t + 1e-3)).floor().as_ivec3();
        // Most often as fine as the one before, or one off.
        let found = [level, level + 1, level.wrapping_sub(1)].into_iter().chain(0..LEVELS).filter(|l| *l < LEVELS).find_map(|l| chunks.get_key_value(&NodeKey::holding(p, l)));
        let Some((key, (id, known))) = found else {
            // Over the world, or past the view.
            if p.y > 900 || p.y < -4000 || t > 5000.0 {
                return None;
            }
            t += 8.0;
            continue;
        };
        level = key.level;
        let (lo, hi) = (key.min().as_vec3(), key.max().as_vec3());
        let out = (0..3).map(|i| if d[i] == 0.0 { f32::INFINITY } else { ((if d[i] > 0.0 { hi[i] } else { lo[i] }) - eye[i]) / d[i] }).fold(f32::INFINITY, f32::min);
        let stops = match known {
            Err(solid) => *solid,
            Ok(n) => {
                let s = key.step() as f32;
                n.mesh.stops((eye - lo) / s, d / s, t, out)
            }
        };
        if stops {
            // A crack is closed by the finer chunk's patch.
            let crack = known.is_err() || last.is_some_and(|(l, _)| l < key.level) && {
                let s = key.step() as f32;
                let c = ((p.as_vec3() - lo) / s).floor().as_ivec3().clamp(IVec3::ZERO, IVec3::splat(N as i32 - 1));
                known.as_ref().is_ok_and(|n| n.mesh.rock[(c.y + N as i32 * c.z) as usize] >> c.x & 1 != 0)
            };
            return if crack { last.map(|l| l.1) } else { Some(*id) };
        }
        last = known.is_ok().then_some((level, *id)).or(last);
        t = out.max(t + 1e-3);
    }
    None
}

/// The chunks of `leaves` in sight from `eye`, by a cube of `side` pixels a face.
pub fn in_sight(world: &World, leaves: &[NodeKey], eye: Vec3, side: usize) -> InSight {
    let chunks: HashMap<NodeKey, (u32, &Known)> = leaves.iter().enumerate().map(|(i, k)| (*k, (i as u32, &world.nodes[k]))).collect();
    let counts: Vec<AtomicU32> = leaves.iter().map(|_| AtomicU32::new(0)).collect();
    let rows = AtomicUsize::new(0);
    std::thread::scope(|s| {
        for _ in 0..THREADS {
            s.spawn(|| loop {
                let row = rows.fetch_add(1, Ordering::Relaxed);
                if row >= 6 * side {
                    break;
                }
                for i in row * side..(row + 1) * side {
                    if let Some(id) = first(&chunks, eye, pixel(i, side)) {
                        counts[id as usize].fetch_add(1, Ordering::Relaxed);
                    }
                }
            });
        }
    });
    leaves.iter().zip(counts).map(|(k, c)| (*k, c.into_inner())).filter(|c| c.1 > 0).collect()
}
