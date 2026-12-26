//! The mesher, the light and the packing as they were at `c7250e7`, on one thread: what the
//! new way is measured against, and what it must equal. Copied, not to be changed.
//!
//! [`surface`] is the mesher cut off after a [`Step`], to see what each costs.

use std::{collections::VecDeque, ops::Range};

use atlas_mesh::{packed::{Indexes, Packed}, tables::{EDGE_VERTEX_INDICES, TRIANGLE_TABLE}, MeshOptions, Surface};
use atlas_voxel::{crossing_t, sample_gradient, VoxelBuffer, Weights, CHANNELS};
use bevy_math::Vec3;
use bevy_platform::collections::HashMap;

/// How far [`surface`] goes: each step does what those before it do, too.
pub const CELLS: u8 = 0;
pub const EDGES_FOUND: u8 = 1;
pub const POSITIONS: u8 = 2;
pub const NORMALS: u8 = 3;
pub const ALL: u8 = 4;

/// The solid samples' bits, row by row.
pub struct Masks {
    n: usize,
    rows: Box<[u64]>,
    cells: u64,
}

impl Masks {
    pub fn of_buffer(buffer: &VoxelBuffer) -> Masks {
        let n = buffer.size();
        let rows = buffer.samples().chunks_exact(n.max(1)).map(|line| line.iter().enumerate().fold(0u64, |b, (i, s)| b | (s.is_solid() as u64) << i)).collect();
        let cells = if n < 2 { 0 } else { u64::MAX >> (65 - n) };
        Masks { n, rows, cells }
    }

    fn size(&self) -> usize {
        self.n
    }

    fn row(&self, y: usize, z: usize) -> u64 {
        self.rows[y + self.n * z]
    }

    fn quad(&self, y: usize, z: usize) -> [u64; 4] {
        [self.row(y, z), self.row(y + 1, z), self.row(y, z + 1), self.row(y + 1, z + 1)]
    }

    fn cut_of(&self, r: [u64; 4]) -> u64 {
        let (all, any) = (r[0] & r[1] & r[2] & r[3], r[0] | r[1] | r[2] | r[3]);
        !(all & all >> 1 | !any & !(any >> 1)) & self.cells
    }
}

/// Per table edge: its axis and the offset of its low corner in the cell.
const EDGES: [(usize, [usize; 3]); 12] = {
    let mut out = [(0, [0; 3]); 12];
    let mut e = 0;
    while e < 12 {
        let (a, b) = EDGE_VERTEX_INDICES[e];
        let lo = if a < b { a } else { b };
        let bit = a ^ b;
        let axis = if bit == 1 {
            0
        } else if bit == 2 {
            1
        } else {
            2
        };
        out[e] = (axis, [lo & 1, lo >> 1 & 1, lo >> 2 & 1]);
        e += 1;
    }
    out
};

/// A welded vertex, before emission.
#[derive(Clone, Copy)]
struct Vertex {
    position: Vec3,
    normal: Vec3,
    weights: Weights,
    sharp: bool,
    /// Its index in the output, once a smooth triangle has used it.
    emitted: u32,
}

/// Vertex ids of the edges of one slab of cells (`z..z+1`), by base sample:
/// x- and y-edges in the slab's lower and upper planes, and z-edges between.
struct Slab {
    n: usize,
    planes: [[Vec<u32>; 2]; 2],
    z_edges: Vec<u32>,
}

impl Slab {
    fn new(n: usize) -> Self {
        let plane = || vec![u32::MAX; n * n];
        Slab { n, planes: [[plane(), plane()], [plane(), plane()]], z_edges: plane() }
    }

    /// Moves up a slab: the upper plane becomes the lower one.
    fn advance(&mut self) {
        self.planes.swap(0, 1);
        for v in self.planes[1].iter_mut().chain([&mut self.z_edges]) {
            v.fill(u32::MAX);
        }
    }

    fn slot(&mut self, axis: usize, x: usize, y: usize, dz: usize) -> &mut u32 {
        let i = x + self.n * y;
        if axis == 2 {
            &mut self.z_edges[i]
        } else {
            &mut self.planes[dz][axis][i]
        }
    }
}

/// What every band reads: the cell ranges and the solid bits ([`Masks`]).
struct Plan<'a> {
    masks: &'a Masks,
    ry: Range<usize>,
    rz: Range<usize>,
    /// The bits of the x cell bases walked.
    x_cells: u64,
}

impl<'a> Plan<'a> {
    /// `None` if there are no cells to walk.
    fn new(masks: &'a Masks, options: &'a MeshOptions) -> Option<Plan<'a>> {
        let n = masks.size();
        if n < 2 {
            return None;
        }
        let cells = n - 1;
        let owned = options.owned.clone().unwrap_or([0..cells, 0..cells, 0..cells]);
        let range = |a: usize| owned[a].start.min(cells)..owned[a].end.min(cells);
        let (rx, ry, rz) = (range(0), range(1), range(2));
        if rx.is_empty() || ry.is_empty() || rz.is_empty() {
            return None;
        }
        let x_cells = (u64::MAX >> (64 - rx.len())) << rx.start;
        Some(Plan { masks, ry, rz, x_cells })
    }

    /// The cut cells of a row walked, as bits by x, from its four
    /// sample rows `r` ([`Masks::quad`]): a cell is uncut when all eight
    /// corners are solid, or all empty.
    fn cut(&self, r: [u64; 4]) -> u64 {
        self.masks.cut_of(r) & self.x_cells
    }
}

/// Emits a triangle of welded vertices `ids`: shared, or per triangle with
/// its face normal when all three are sharp.
fn emit(surface: &mut Surface, verts: &mut [Vertex], ids: [u32; 3]) {
    let [a, b, c] = ids.map(|i| verts[i as usize]);
    if a.sharp && b.sharp && c.sharp {
        let face = (b.position - a.position).cross(c.position - a.position).try_normalize().unwrap_or(a.normal);
        for v in [a, b, c] {
            let index = push_vertex(surface, v.position, face, v.weights);
            surface.indices.push(index);
        }
        return;
    }
    for i in ids {
        let v = &mut verts[i as usize];
        if v.emitted == u32::MAX {
            v.emitted = push_vertex(surface, v.position, v.normal, v.weights);
        }
        surface.indices.push(v.emitted);
    }
}

fn push_vertex(surface: &mut Surface, position: Vec3, normal: Vec3, weights: Weights) -> u32 {
    let index = surface.positions.len() as u32;
    surface.positions.push(position);
    surface.normals.push(normal);
    surface.weights.push(weights);
    index
}

/// The mesh of a chunk's cells, or as much of the work as `STEP` says.
pub fn surface<const STEP: u8>(buffer: &VoxelBuffer, masks: &Masks) -> Surface {
    let options = MeshOptions::chunk(buffer.size());
    let Some(plan) = Plan::new(masks, &options) else { return Surface::default() };
    let mut verts: Vec<Vertex> = Vec::new();
    let mut slab = Slab::new(plan.masks.size());
    let mut surface = Surface::default();
    let mut cells = 0;
    for z in plan.rz.clone() {
        if z != plan.rz.start {
            slab.advance();
        }
        for y in plan.ry.clone() {
            let r = plan.masks.quad(y, z);
            let mut cut = plan.cut(r);
            while cut != 0 {
                let x = cut.trailing_zeros() as usize;
                cut &= cut - 1;
                let mut case = 0;
                for i in 0..8 {
                    let bits = r[(i >> 1 & 1) | (i >> 2 & 1) << 1];
                    if bits >> (x + (i & 1)) & 1 == 0 {
                        case |= 1 << i;
                    }
                }
                if STEP == CELLS {
                    cells += case;
                    continue;
                }
                let table = &TRIANGLE_TABLE[case];
                for t in table.as_chunks::<3>().0.iter().take_while(|t| t[0] >= 0) {
                    let ids = [0, 1, 2].map(|k| {
                        let (axis, o) = EDGES[t[k] as usize];
                        let slot = slab.slot(axis, x + o[0], y + o[1], o[2]);
                        if *slot == u32::MAX {
                            *slot = verts.len() as u32;
                            verts.push(edge_vertex::<STEP>(buffer, axis, [x + o[0], y + o[1], z + o[2]]));
                        }
                        *slot
                    });
                    if STEP < ALL {
                        cells += ids[0] as usize;
                        continue;
                    }
                    emit(&mut surface, &mut verts, ids);
                }
            }
        }
    }
    std::hint::black_box((cells, verts.len()));
    surface
}

/// The vertex on `axis`'s edge from sample `base`.
fn edge_vertex<const STEP: u8>(buffer: &VoxelBuffer, axis: usize, base: [usize; 3]) -> Vertex {
    if STEP < POSITIONS {
        return Vertex { position: Vec3::ZERO, normal: Vec3::ZERO, weights: [0.0; CHANNELS], sharp: false, emitted: 0 };
    }
    let mut far = base;
    far[axis] += 1;
    let (a, b) = (buffer.get(base[0], base[1], base[2]), buffer.get(far[0], far[1], far[2]));
    let t = crossing_t(a.density(), b.density());
    let mut position = Vec3::new(base[0] as f32, base[1] as f32, base[2] as f32);
    position[axis] += t;
    let (mut ga, mut gb) = (Vec3::X, Vec3::X);
    if STEP >= NORMALS {
        ga = sample_gradient(buffer, base[0], base[1], base[2]);
        gb = sample_gradient(buffer, far[0], far[1], far[2]);
    }
    // Density rises into the solid, so the outward normal is −∇.
    let mut toward_empty = Vec3::ZERO;
    toward_empty[axis] = if a.is_solid() { 1.0 } else { -1.0 };
    let normal = if STEP >= NORMALS { (-ga.lerp(gb, t)).try_normalize().unwrap_or(toward_empty) } else { toward_empty };
    let material = if a.is_solid() { a.material() } else { b.material() };
    let mut weights = [0.0; CHANNELS];
    if let Some(ch) = material.channel() {
        weights[ch] = 1.0;
    }
    Vertex { position, normal, weights, sharp: material.flat_shaded(), emitted: u32::MAX }
}

/// Full sky light; a level less per sample it spreads.
pub const FULL: u8 = 15;

/// Light per sample of `buffer` (X-major, as its samples): [`FULL`] in open
/// samples with open sky above them, spread from there through open
/// samples, 0 in rock. `open_top`: whether an open sample on the buffer's
/// top face has sky above it (false for a node wholly under the ground).
pub fn sky_light(buffer: &VoxelBuffer, open_top: bool) -> Vec<u8> {
    let n = buffer.size();
    let index = |x: usize, y: usize, z: usize| x + n * (y + n * z);
    let mut light = vec![0u8; n * n * n];
    // The queue's memory is kept per thread: a build a frame would grow a
    // new one by doubling to a few MB each time.
    thread_local!(static QUEUE: std::cell::RefCell<VecDeque<u32>> = const { std::cell::RefCell::new(VecDeque::new()) });
    let mut queue = QUEUE.with(|q| std::mem::take(&mut *q.borrow_mut()));
    queue.clear();
    let samples = buffer.samples();
    if open_top {
        for z in 0..n {
            for x in 0..n {
                for y in (0..n).rev() {
                    let i = index(x, y, z);
                    if samples[i].is_solid() {
                        break;
                    }
                    light[i] = FULL;
                    queue.push_back(i as u32);
                }
            }
        }
    }
    // Spread, breadth first: each step one level dimmer.
    let (sy, sz) = (n, n * n);
    while let Some(i) = queue.pop_front() {
        let i = i as usize;
        let l = light[i];
        if l <= 1 {
            continue;
        }
        let (x, y, z) = (i % n, i / n % n, i / sz);
        let mut visit = |j: usize| {
            if light[j] < l - 1 && !samples[j].is_solid() {
                light[j] = l - 1;
                queue.push_back(j as u32);
            }
        };
        if x > 0 {
            visit(i - 1);
        }
        if x + 1 < n {
            visit(i + 1);
        }
        if y > 0 {
            visit(i - sy);
        }
        if y + 1 < n {
            visit(i + sy);
        }
        if z > 0 {
            visit(i - sz);
        }
        if z + 1 < n {
            visit(i + sz);
        }
    }
    QUEUE.with(|q| *q.borrow_mut() = queue);
    light
}

/// The light at buffer point `p` (in samples), 0 to 1: the open corners of
/// its cell, weighted trilinearly (rock corners don't count, so a surface
/// vertex takes the light of the air beside it).
pub fn light_at(light: &[u8], buffer: &VoxelBuffer, p: Vec3) -> f32 {
    let n = buffer.size();
    let top = (n - 2) as f32;
    let q = p.clamp(Vec3::ZERO, Vec3::splat(top));
    let c = q.floor();
    let f = q - c;
    let (x, y, z) = (c.x as usize, c.y as usize, c.z as usize);
    let (mut sum, mut weight) = (0.0, 0.0);
    for k in 0..8 {
        let (dx, dy, dz) = (k & 1, k >> 1 & 1, k >> 2 & 1);
        let (sx, sy, sz) = (x + dx, y + dy, z + dz);
        if buffer.get(sx, sy, sz).is_solid() {
            continue;
        }
        let w = (if dx == 1 { f.x } else { 1.0 - f.x }) * (if dy == 1 { f.y } else { 1.0 - f.y }) * (if dz == 1 { f.z } else { 1.0 - f.z });
        let w = w.max(1e-4);
        sum += w * light[sx + n * (sy + n * sz)] as f32;
        weight += w;
    }
    if weight == 0.0 {
        return 0.0;
    }
    sum / weight / FULL as f32
}

/// The boxes a build took of the mesh, one for the chunk and one for the part drawn.
pub fn bounds(surface: &Surface) -> Option<(Vec3, Vec3)> {
    let world = surface.positions.iter().fold(None, |b: Option<(Vec3, Vec3)>, &p| Some(b.map_or((p, p), |(lo, hi)| (lo.min(p), hi.max(p)))));
    std::hint::black_box(world);
    Some((surface.positions.iter().copied().reduce(Vec3::min)?, surface.positions.iter().copied().reduce(Vec3::max)?))
}

/// The mesh in the graphics card's format, without its box.
pub fn pack(surface: Surface, light: impl Fn(Vec3) -> f32) -> Packed {
    let Surface { positions, normals, weights, indices, .. } = surface;
    let face = |t: &[u32]| {
        let [a, b, c] = [0, 1, 2].map(|i| positions[t[i] as usize]);
        (b - a).cross(c - a).normalize_or_zero()
    };
    let mut flat = vec![true; positions.len()];
    for t in indices.as_chunks::<3>().0 {
        let f = face(t);
        for &v in t {
            flat[v as usize] &= normals[v as usize].dot(f) > 0.9999;
        }
    }
    let snorm = |v: f32| (v.clamp(-1.0, 1.0) * 127.0).round() as i8;
    let unorm = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    let mut remap = vec![u32::MAX; positions.len()];
    let mut welded: HashMap<([u32; 3], [u8; 8]), u32> = HashMap::default();
    let (mut pos, mut nor, mut wei, mut wei2) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for v in 0..positions.len() {
        let w = weights[v].map(unorm);
        if flat[v] {
            let key = (positions[v].to_array().map(f32::to_bits), w);
            if let Some(&i) = welded.get(&key) {
                remap[v] = i;
                continue;
            }
            welded.insert(key, pos.len() as u32);
        }
        remap[v] = pos.len() as u32;
        pos.push(positions[v].to_array());
        // w: the sky light as 1–127, negative when flat.
        let l = 1 + (light(positions[v]).clamp(0.0, 1.0) * 126.0).round() as i8;
        let n = if flat[v] { [0, 0, 0, -l] } else { [snorm(normals[v].x), snorm(normals[v].y), snorm(normals[v].z), l] };
        nor.push(n);
        wei.push([w[0], w[1], w[2], w[3]]);
        wei2.push([w[4], w[5], w[6], w[7]]);
    }
    let indexes = if pos.len() <= u16::MAX as usize + 1 {
        Indexes::U16(indices.iter().map(|&i| remap[i as usize] as u16).collect())
    } else {
        Indexes::U32(indices.iter().map(|&i| remap[i as usize]).collect())
    };
    Packed { positions: pos, normals: nor, weights: [wei, wei2], indexes, bounds: (Vec3::ZERO, Vec3::ZERO) }
}
