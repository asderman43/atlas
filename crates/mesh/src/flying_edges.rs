//! Marching cubes, walked the flying-edges way.
//!
//! After Schroeder, Maynard & Geveci, *Flying Edges* (2015): the field is
//! read one x-row at a time, and only the cells a surface can be in are
//! visited. Here a row is one `u64` of solid bits (a buffer is at most
//! [`MAX_SIZE`] samples a side), so a row of cells is four rows' bits: a
//! cell is cut unless its eight corner bits agree, and the cut cells of a row
//! are the set bits of one mask, walked with `trailing_zeros`. That is the
//! paper's trim (skip to the first and past the last crossing) taken to
//! every gap in the row.
//!
//! # Triangles
//!
//! Each cut cell emits [`TRIANGLE_TABLE`]'s triangles for its case (bit `i`
//! set when corner `i` is empty). The table keeps empty corners apart, so
//! solid joins diagonally (`docs/design/transvoxel-face-ambiguity.md`); the mesh
//! is closed and wound toward the empty side.
//!
//! # Vertices
//!
//! One vertex per cut grid edge, shared by the cells around it (a welded
//! mesh). It sits where the density crosses [`CROSSING`](atlas_voxel::CROSSING)
//! on the edge, linearly ([`crossing_t`]), and its normal is the density
//! gradient (central differences at the two ends, interpolated). Its
//! material is the solid end's, as a one-hot blend weight.
//!
//! Flat-shaded materials ([`Material::flat_shaded`](atlas_voxel::Material::flat_shaded):
//! stone) are emitted per triangle with its face normal where all three
//! corners are flat, so rock reads as facets and grass stays smooth. A
//! vertex only ever moves along its edge, so where it lies is a pure
//! function of the edge's two samples.
//!
//! # Chunks
//!
//! [`MeshOptions::owned`] is the range of cell bases meshed. Chunk buffers
//! of `size` samples laid out at a stride of [`chunk_stride`](atlas_voxel::chunk_stride) each own the
//! cells based at
//! `APRON..size-APRON` and tile space exactly. A vertex reads only its
//! edge's two samples and their direct neighbours (the normal), all inside
//! the buffer, so a vertex two chunks share along their seam is computed
//! from the same samples in both.

use std::ops::Range;

use bevy_math::Vec3;

use atlas_voxel::{Sample, VoxelBuffer, Weights, CHANNELS, ISO};

use crate::{
    masks::Masks,
    tables::{EDGE_VERTEX_INDICES, TRIANGLE_TABLE},
    Surface,
};

use atlas_voxel::{crossing_t, sample_gradient, APRON};

/// How to mesh a buffer.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MeshOptions {
    /// Buffer-local base-sample range, per axis, of the cells that are
    /// meshed. `None`: every cell.
    pub owned: Option<[Range<usize>; 3]>,
    /// Of those, the cells wanted: per sample row (`y + size · z`), a bit
    /// per x base (`docs/visibility.md`: a node meshes only the pieces it
    /// wants). `None`: all of them. A cell left out emits nothing; the rest
    /// are meshed as they would be anyway, vertex for vertex.
    pub wanted: Option<Vec<u64>>,
}

impl MeshOptions {
    /// The ownership for a chunk buffer in a grid laid out at
    /// [`chunk_stride`](atlas_voxel::chunk_stride): cells based at `APRON..size-APRON` along every axis.
    pub fn chunk(size: usize) -> Self {
        let r = APRON..size - APRON;
        MeshOptions { owned: Some([r.clone(), r.clone(), r]), wanted: None }
    }
}

/// The case index of a cell: bit `i` set when corner `i` is empty.
pub fn case_index(corners: &[Sample; 8]) -> usize {
    let mut case = 0;
    for (i, c) in corners.iter().enumerate() {
        if c.density() <= ISO {
            case |= 1 << i;
        }
    }
    case
}

/// Meshes a chunk buffer: the cells it owns ([`MeshOptions::chunk`]).
pub fn mesh_chunk(buffer: &VoxelBuffer) -> Surface {
    mesh(buffer, &MeshOptions::chunk(buffer.size()))
}

/// [`mesh_chunk`] from the buffer's masks, made already.
pub fn mesh_chunk_masked(buffer: &VoxelBuffer, masks: &Masks) -> Surface {
    mesh_masked(buffer, masks, &MeshOptions::chunk(buffer.size()))
}

/// The largest buffer [`mesh`] takes: a row of solid bits is one `u64`.
pub const MAX_SIZE: usize = 64;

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

    /// The id slot of `axis`'s edge at base (x, y) in plane `dz` (z-edges:
    /// the slab's own).
    /// Plane `dz`'s x- and y-edges (`axis · n² + x + n · y`): the output
    /// index of each one's vertex, if a smooth triangle emitted it.
    fn emitted(&self, dz: usize, verts: &[Vertex]) -> Vec<u32> {
        self.planes[dz].iter().flatten().map(|&id| if id == u32::MAX { u32::MAX } else { verts[id as usize].emitted }).collect()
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

/// Meshes `buffer`.
///
/// # Panics
/// If `buffer.size()` exceeds [`MAX_SIZE`].
pub fn mesh(buffer: &VoxelBuffer, options: &MeshOptions) -> Surface {
    mesh_masked(buffer, &Masks::of_buffer(buffer), options)
}

/// [`mesh`] from the buffer's masks ([`Masks::of_buffer`]), made already:
/// a build makes them once, for the mesher and the culling alike.
pub fn mesh_masked(buffer: &VoxelBuffer, masks: &Masks, options: &MeshOptions) -> Surface {
    match Plan::new(masks, options) {
        Some(plan) => mesh_band(buffer, &plan, plan.rz.clone()).surface,
        None => Surface::default(),
    }
}

/// The fewest cut cells worth a band of their own in [`mesh_parallel`]:
/// below that, waking a thread and joining cost more than the band saves.
pub const BAND_CELLS: usize = 1500;

/// Meshes `buffer` in up to `bands` slabs of cells along z at once, on
/// whatever threads `run` uses: `run(f, k)` must call each of `f(0)`..`f(k
/// − 1)` once (in any order, on any threads) and return when all are done.
/// It is called twice: to mesh the bands, then to join them. The result is
/// exactly [`mesh`]'s, vertex for vertex.
///
/// The cut cells are counted first (a popcount per row of the solid
/// masks) and the bands cut at equal shares of them, at least
/// [`BAND_CELLS`] each, so a light chunk stays one band and a sphere's
/// crowded middle isn't one thread's. Each band walks its own cells into
/// its own [`Surface`], as [`mesh`] does; the only vertices two bands share
/// are those on the x- and y-edges of the plane between them. Joining, a
/// band's vertex on its lower plane that the band below already emitted
/// takes that one's index, as the sequential walk would have reused it,
/// and is dropped. Which are dropped, and so where each band's vertices
/// start, is known from those planes alone; then every band copies its own
/// into its own part of the output, at once.
///
/// # Panics
/// If `buffer.size()` exceeds [`MAX_SIZE`].
pub fn mesh_parallel(buffer: &VoxelBuffer, masks: &Masks, options: &MeshOptions, bands: usize, run: impl Fn(&(dyn Fn(usize) + Sync), usize)) -> Surface {
    mesh_bands(buffer, masks, options, bands, BAND_CELLS, run)
}

/// [`mesh_parallel`] with bands of at least `min_cells` cut cells (the
/// tests split small maps finely).
pub(crate) fn mesh_bands(buffer: &VoxelBuffer, masks: &Masks, options: &MeshOptions, bands: usize, min_cells: usize, run: impl Fn(&(dyn Fn(usize) + Sync), usize)) -> Surface {
    let Some(plan) = Plan::new(masks, options) else { return Surface::default() };
    // Cut cells per slab, and the slab where each band starts.
    let per_slab: Vec<usize> = plan.rz.clone().map(|z| plan.ry.clone().map(|y| plan.cut(y, z, plan.masks.quad(y, z)).count_ones() as usize).sum()).collect();
    let total: usize = per_slab.iter().sum();
    let k = bands.min(total / min_cells.max(1)).clamp(1, plan.rz.len());
    if k == 1 {
        return mesh_band(buffer, &plan, plan.rz.clone()).surface;
    }
    let mut starts = vec![plan.rz.start];
    let mut sum = 0;
    for (i, &c) in per_slab.iter().enumerate() {
        sum += c;
        let z = plan.rz.start + i + 1;
        if starts.len() < k && sum * k >= total * starts.len() && z < plan.rz.end {
            starts.push(z);
        }
    }
    starts.push(plan.rz.end);
    let k = starts.len() - 1;
    let slots: Vec<std::sync::OnceLock<Band>> = (0..k).map(|_| std::sync::OnceLock::new()).collect();
    run(&|i| drop(slots[i].set(mesh_band(buffer, &plan, starts[i]..starts[i + 1]))), k);
    let bands: Vec<Band> = slots.into_iter().map(|b| b.into_inner().expect("run skipped a band")).collect();
    join(&bands, &run)
}

/// One slab of cells along z, meshed by itself ([`mesh_parallel`]).
pub struct Band {
    surface: Surface,
    /// Per x- and y-edge (`axis · n² + x + n · y`) of the band's lowest
    /// and highest planes: the output index of its shared vertex, if a
    /// smooth triangle emitted one.
    lower: Vec<u32>,
    upper: Vec<u32>,
}

/// What every band reads: the cell ranges and the solid bits ([`Masks`]).
struct Plan<'a> {
    masks: &'a Masks,
    wanted: Option<&'a [u64]>,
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
        if let Some(wanted) = &options.wanted {
            assert_eq!(wanted.len(), n * n, "a wanted row per sample row");
        }
        Some(Plan { masks, wanted: options.wanted.as_deref(), ry, rz, x_cells })
    }

    /// The cut cells of row (y, z) walked, as bits by x, from its four
    /// sample rows `r` ([`Masks::quad`]): a cell is uncut when all eight
    /// corners are solid, or all empty.
    fn cut(&self, y: usize, z: usize, r: [u64; 4]) -> u64 {
        let wanted = self.wanted.map_or(u64::MAX, |w| w[y + self.masks.size() * z]);
        self.masks.cut_of(r) & self.x_cells & wanted
    }
}

/// Meshes the plan's cells based in `rz`.
fn mesh_band(buffer: &VoxelBuffer, plan: &Plan, rz: Range<usize>) -> Band {
    let mut verts: Vec<Vertex> = Vec::new();
    let mut slab = Slab::new(plan.masks.size());
    let mut surface = Surface::default();
    let mut lower = Vec::new();
    for z in rz.clone() {
        if z != rz.start {
            if z == rz.start + 1 {
                lower = slab.emitted(0, &verts);
            }
            slab.advance();
        }
        for y in plan.ry.clone() {
            let r = plan.masks.quad(y, z);
            let mut cut = plan.cut(y, z, r);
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
                let table = &TRIANGLE_TABLE[case];
                for t in table.as_chunks::<3>().0.iter().take_while(|t| t[0] >= 0) {
                    let ids = [0, 1, 2].map(|k| {
                        let (axis, o) = EDGES[t[k] as usize];
                        let slot = slab.slot(axis, x + o[0], y + o[1], o[2]);
                        if *slot == u32::MAX {
                            *slot = verts.len() as u32;
                            verts.push(edge_vertex(buffer, axis, [x + o[0], y + o[1], z + o[2]]));
                        }
                        *slot
                    });
                    emit(&mut surface, &mut verts, ids);
                }
            }
        }
    }
    if rz.len() == 1 {
        lower = slab.emitted(0, &verts);
    }
    let upper = slab.emitted(1, &verts);
    Band { surface, lower, upper }
}

/// Joins bands meshed in order up z into one surface, as [`mesh`] would
/// have built it, copying each band's part on `run`'s threads.
fn join(bands: &[Band], run: &impl Fn(&(dyn Fn(usize) + Sync), usize)) -> Surface {
    // Per band: its vertices the band below already emitted (ascending,
    // with the output index each takes), and where its own start.
    let mut dropped: Vec<Vec<(u32, u32)>> = Vec::with_capacity(bands.len());
    let mut base = vec![0u32; bands.len() + 1];
    let mut index_base = vec![0usize; bands.len() + 1];
    for (j, band) in bands.iter().enumerate() {
        let mut d = Vec::new();
        if j > 0 {
            let (below, below_dropped) = (&bands[j - 1], &dropped[j - 1]);
            for (&local, &up) in band.lower.iter().zip(&below.upper) {
                if local != u32::MAX && up != u32::MAX {
                    // The band below drops only vertices on its own lower plane,
                    // never one on its upper one.
                    let shift = below_dropped.partition_point(|&(l, _)| l < up) as u32;
                    d.push((local, base[j - 1] + up - shift));
                }
            }
            d.sort_unstable();
        }
        base[j + 1] = base[j] + (band.surface.positions.len() - d.len()) as u32;
        index_base[j + 1] = index_base[j] + band.surface.indices.len();
        dropped.push(d);
    }
    let (v, i) = (base[bands.len()] as usize, index_base[bands.len()]);
    let mut out = Surface {
        positions: vec![Vec3::ZERO; v],
        normals: vec![Vec3::ZERO; v],
        weights: vec![[0.0; CHANNELS]; v],
        indices: vec![0; i],
    };
    // Each band's part of the output, taken by the one job that fills it.
    type Part<'a> = (&'a mut [Vec3], &'a mut [Vec3], &'a mut [Weights], &'a mut [u32]);
    let mut parts: Vec<std::sync::Mutex<Option<Part>>> = Vec::with_capacity(bands.len());
    let (mut p, mut n, mut w, mut x) = (&mut out.positions[..], &mut out.normals[..], &mut out.weights[..], &mut out.indices[..]);
    for j in 0..bands.len() {
        let kept = (base[j + 1] - base[j]) as usize;
        let (p0, p1) = std::mem::take(&mut p).split_at_mut(kept);
        let (n0, n1) = std::mem::take(&mut n).split_at_mut(kept);
        let (w0, w1) = std::mem::take(&mut w).split_at_mut(kept);
        let (x0, x1) = std::mem::take(&mut x).split_at_mut(index_base[j + 1] - index_base[j]);
        (p, n, w, x) = (p1, n1, w1, x1);
        parts.push(std::sync::Mutex::new(Some((p0, n0, w0, x0))));
    }
    run(
        &|j| {
            let (p, n, w, x) = parts[j].lock().unwrap().take().expect("run joined a band twice");
            let (s, d) = (&bands[j].surface, &dropped[j]);
            let mut remap = vec![0u32; s.positions.len()];
            let (mut next, mut k) = (0usize, 0usize);
            for (local, r) in remap.iter_mut().enumerate() {
                if d.get(k).is_some_and(|&(l, _)| l as usize == local) {
                    *r = d[k].1;
                    k += 1;
                    continue;
                }
                *r = base[j] + next as u32;
                p[next] = s.positions[local];
                n[next] = s.normals[local];
                w[next] = s.weights[local];
                next += 1;
            }
            for (o, &local) in x.iter_mut().zip(&s.indices) {
                *o = remap[local as usize];
            }
        },
        bands.len(),
    );
    out
}

/// The vertex on `axis`'s edge from sample `base`.
fn edge_vertex(buffer: &VoxelBuffer, axis: usize, base: [usize; 3]) -> Vertex {
    let mut far = base;
    far[axis] += 1;
    let (a, b) = (buffer.get(base[0], base[1], base[2]), buffer.get(far[0], far[1], far[2]));
    let t = crossing_t(a.density(), b.density());
    let mut position = Vec3::new(base[0] as f32, base[1] as f32, base[2] as f32);
    position[axis] += t;
    let ga = sample_gradient(buffer, base[0], base[1], base[2]);
    let gb = sample_gradient(buffer, far[0], far[1], far[2]);
    // Density rises into the solid, so the outward normal is −∇.
    let mut toward_empty = Vec3::ZERO;
    toward_empty[axis] = if a.is_solid() { 1.0 } else { -1.0 };
    let normal = (-ga.lerp(gb, t)).try_normalize().unwrap_or(toward_empty);
    let material = if a.is_solid() { a.material() } else { b.material() };
    let mut weights = [0.0; CHANNELS];
    if let Some(ch) = material.channel() {
        weights[ch] = 1.0;
    }
    Vertex { position, normal, weights, sharp: material.flat_shaded(), emitted: u32::MAX }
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
