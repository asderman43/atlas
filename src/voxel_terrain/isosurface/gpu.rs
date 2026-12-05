//! The mesher on the GPU: [`dual::mesh`](super::dual::mesh) as a compute
//! shader (`dual.wgsl`).
//!
//! One chunk at a time, synchronously:
//!
//! 1. upload the samples (two per word) and the options;
//! 2. `place`: one thread per cell writes its patch vertices;
//! 3. `quads`: one thread per owned edge writes its triangles, copying sharp
//!    corners once per triangle with the face normal;
//! 4. read back the three counters, then only the used part of each output;
//! 5. compact on the CPU: keep the patch vertices a triangle uses.
//!
//! The output buffers have fixed capacities. A chunk that overflows them (the
//! worst-case noise does) returns `None`, and the caller meshes it on the
//! CPU instead: [`GpuMesher::mesh_or_cpu`].
//!
//! The result matches the CPU mesher's triangles and vertices, in another
//! order; float operations on the GPU may differ in the last bit, which
//! snapping hides almost everywhere.

use std::sync::mpsc;

use bevy::prelude::*;
use wgpu::util::DeviceExt;

use super::{
    dual,
    material::{Material, CHANNELS},
    tables::{EDGE_FROM_CORNER, EDGE_VERTEX_INDICES, PATCHES},
    MeshOptions, Surface, VoxelBuffer, Weights,
};

/// Capacities, in vertices and indices.
const PATCH_CAP: u32 = 1 << 18;
const FLAT_CAP: u32 = 3 << 17;
const INDEX_CAP: u32 = 3 << 19;

/// Bytes per output vertex: position, normal, two weights as `vec4<f32>`s.
const VERT_BYTES: u64 = 64;

/// Index bit marking a flat (per-triangle) vertex.
const FLAT: u32 = 0x8000_0000;

#[repr(C)]
#[derive(Clone, Copy)]
struct Params {
    size: u32,
    snap: u32,
    patch_cap: u32,
    flat_cap: u32,
    index_cap: u32,
    _pad: [u32; 3],
    owned_lo: [u32; 4],
    owned_hi: [u32; 4],
    bias: [f32; 12],
}

impl Params {
    fn bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(112);
        for w in [self.size, self.snap, self.patch_cap, self.flat_cap, self.index_cap]
            .into_iter()
            .chain(self._pad)
            .chain(self.owned_lo)
            .chain(self.owned_hi)
        {
            out.extend_from_slice(&w.to_le_bytes());
        }
        for b in self.bias {
            out.extend_from_slice(&b.to_le_bytes());
        }
        out
    }
}

/// The tables the shader reads: `PATCHES` (count and 12 edge patches per
/// case), `EDGE_VERTEX_INDICES`, `EDGE_FROM_CORNER`.
fn table_words() -> Vec<u32> {
    let mut out = Vec::with_capacity(256 * 13 + 24 + 24);
    for p in PATCHES.iter() {
        out.push(p.count as u32);
        out.extend(p.edge_patch.iter().map(|&e| e as u32));
    }
    for (a, b) in EDGE_VERTEX_INDICES {
        out.push(a as u32);
        out.push(b as u32);
    }
    for row in EDGE_FROM_CORNER {
        out.extend(row.iter().map(|&e| e as u32));
    }
    out
}

/// A GPU mesher for chunk buffers of one size.
pub struct GpuMesher {
    device: wgpu::Device,
    queue: wgpu::Queue,
    size: usize,
    place: wgpu::ComputePipeline,
    quads: wgpu::ComputePipeline,
    bind_group: wgpu::BindGroup,
    params: wgpu::Buffer,
    samples: wgpu::Buffer,
    counters: wgpu::Buffer,
    cell_first: wgpu::Buffer,
    patch_verts: wgpu::Buffer,
    flat_verts: wgpu::Buffer,
    indices: wgpu::Buffer,
    staging_counters: wgpu::Buffer,
    staging: wgpu::Buffer,
}

impl GpuMesher {
    /// A mesher for buffers of `size`³ samples.
    pub fn new(device: wgpu::Device, queue: wgpu::Queue, size: usize) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("dual mesher"),
            source: wgpu::ShaderSource::Wgsl(include_str!("dual.wgsl").into()),
        });
        let storage = |binding: u32, read_only: bool| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Storage { read_only },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("dual mesher"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                storage(1, true),
                storage(2, true),
                storage(3, false),
                storage(4, false),
                storage(5, false),
                storage(6, false),
                storage(7, false),
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("dual mesher"),
            bind_group_layouts: &[&layout],
            push_constant_ranges: &[],
        });
        let pipeline = |entry: &str| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(entry),
                layout: Some(&pipeline_layout),
                module: &module,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        let (place, quads) = (pipeline("place"), pipeline("quads"));

        let buffer = |label: &str, size: u64, usage: wgpu::BufferUsages| {
            device.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size, usage, mapped_at_creation: false })
        };
        use wgpu::BufferUsages as U;
        let cells = (size as u64 - 1).pow(3);
        let params = buffer("params", 112, U::UNIFORM | U::COPY_DST);
        let samples = buffer("samples", (size as u64).pow(3).div_ceil(2) * 4, U::STORAGE | U::COPY_DST);
        let tables = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("tables"),
            contents: &table_words().iter().flat_map(|w| w.to_le_bytes()).collect::<Vec<_>>(),
            usage: U::STORAGE,
        });
        let counters = buffer("counters", 16, U::STORAGE | U::COPY_SRC | U::COPY_DST);
        let cell_first = buffer("cell first", cells * 4, U::STORAGE | U::COPY_DST);
        let out = U::STORAGE | U::COPY_SRC;
        let patch_verts = buffer("patch verts", PATCH_CAP as u64 * VERT_BYTES, out);
        let flat_verts = buffer("flat verts", FLAT_CAP as u64 * VERT_BYTES, out);
        let indices = buffer("indices", INDEX_CAP as u64 * 4, out);
        let staging_counters = buffer("staging counters", 16, U::MAP_READ | U::COPY_DST);
        let staging_size = (PATCH_CAP as u64 + FLAT_CAP as u64) * VERT_BYTES + INDEX_CAP as u64 * 4;
        let staging = buffer("staging", staging_size, U::MAP_READ | U::COPY_DST);

        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("dual mesher"),
            layout: &layout,
            entries: &[&params, &samples, &tables, &counters, &cell_first, &patch_verts, &flat_verts, &indices]
                .iter()
                .enumerate()
                .map(|(i, b)| wgpu::BindGroupEntry { binding: i as u32, resource: b.as_entire_binding() })
                .collect::<Vec<_>>(),
        });

        GpuMesher {
            device,
            queue,
            size,
            place,
            quads,
            bind_group,
            params,
            samples,
            counters,
            cell_first,
            patch_verts,
            flat_verts,
            indices,
            staging_counters,
            staging,
        }
    }

    /// A mesher on a fresh headless device, or `None` without a GPU.
    pub fn headless(size: usize) -> Option<Self> {
        let instance = wgpu::Instance::default();
        // The discrete GPU: the default may pick an integrated one, which is
        // several times slower here.
        let adapter = bevy::tasks::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            ..Default::default()
        }))?;
        let (device, queue) = bevy::tasks::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default(), None)).ok()?;
        Some(GpuMesher::new(device, queue, size))
    }

    /// Buffer size this mesher takes.
    pub fn size(&self) -> usize {
        self.size
    }

    /// Meshes `buffer` on the GPU, or on the CPU if it doesn't fit.
    pub fn mesh_or_cpu(&self, buffer: &VoxelBuffer, options: &MeshOptions) -> Surface {
        self.mesh(buffer, options).unwrap_or_else(|| dual::mesh(buffer, options))
    }

    /// Meshes `buffer`; `None` when the output overflows the GPU buffers.
    ///
    /// # Panics
    /// If the buffer's size isn't [`GpuMesher::size`].
    pub fn mesh(&self, buffer: &VoxelBuffer, options: &MeshOptions) -> Option<Surface> {
        let n = buffer.size();
        assert_eq!(n, self.size, "a {}³ mesher got a {n}³ buffer", self.size);
        let owned = options.owned.clone().unwrap_or([0..n, 0..n, 0..n]);
        let lo = owned.clone().map(|r| r.start as u32);
        let hi = owned.map(|r| r.end as u32);
        let mut bias = [0.0f32; 12];
        for (id, b) in bias.iter_mut().enumerate().take(CHANNELS + 1) {
            *b = Material::from_id(id as u8).sharpness_bias();
        }
        let params = Params {
            size: n as u32,
            snap: options.snap,
            patch_cap: PATCH_CAP,
            flat_cap: FLAT_CAP,
            index_cap: INDEX_CAP,
            _pad: [0; 3],
            owned_lo: [lo[0], lo[1], lo[2], 0],
            owned_hi: [hi[0], hi[1], hi[2], 0],
            bias,
        };
        self.queue.write_buffer(&self.params, 0, &params.bytes());
        let mut words = vec![0u8; (n.pow(3)).div_ceil(2) * 4];
        for (i, s) in buffer.samples().iter().enumerate() {
            words[i * 2..i * 2 + 2].copy_from_slice(&s.0.to_le_bytes());
        }
        self.queue.write_buffer(&self.samples, 0, &words);

        let mut encoder = self.device.create_command_encoder(&Default::default());
        encoder.clear_buffer(&self.counters, 0, None);
        encoder.clear_buffer(&self.cell_first, 0, None);
        {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_bind_group(0, &self.bind_group, &[]);
            let cells = n as u32 - 1;
            let groups = |v: u32| v.div_ceil(4).max(1);
            // Place over [lo - 1, min(hi, cells)).
            let extent: [u32; 3] = std::array::from_fn(|a| hi[a].min(cells).saturating_sub(lo[a].saturating_sub(1)));
            pass.set_pipeline(&self.place);
            pass.dispatch_workgroups(groups(extent[0]), groups(extent[1]), groups(extent[2]));
            // Quads over [lo, min(hi, n - 1)), three axes stacked along z.
            let extent: [u32; 3] = std::array::from_fn(|a| hi[a].min(n as u32 - 1).saturating_sub(lo[a]));
            pass.set_pipeline(&self.quads);
            pass.dispatch_workgroups(groups(extent[0]), groups(extent[1]), groups(3 * extent[2]));
        }
        encoder.copy_buffer_to_buffer(&self.counters, 0, &self.staging_counters, 0, 16);
        self.queue.submit([encoder.finish()]);
        let counts = self.read(&self.staging_counters, 16);
        let [patches, flats, index_count, overflow] = std::array::from_fn(|i| u32::from_le_bytes(counts[i * 4..i * 4 + 4].try_into().unwrap()));
        if overflow != 0 || patches > PATCH_CAP || flats > FLAT_CAP || index_count > INDEX_CAP {
            return None;
        }

        let (pb, fb, ib) = (patches as u64 * VERT_BYTES, flats as u64 * VERT_BYTES, index_count as u64 * 4);
        let total = pb + fb + ib;
        if total == 0 {
            return Some(Surface::default());
        }
        let mut encoder = self.device.create_command_encoder(&Default::default());
        if pb > 0 {
            encoder.copy_buffer_to_buffer(&self.patch_verts, 0, &self.staging, 0, pb);
        }
        if fb > 0 {
            encoder.copy_buffer_to_buffer(&self.flat_verts, 0, &self.staging, pb, fb);
        }
        if ib > 0 {
            encoder.copy_buffer_to_buffer(&self.indices, 0, &self.staging, pb + fb, ib);
        }
        self.queue.submit([encoder.finish()]);
        let data = self.read(&self.staging, total);
        Some(compact(&data[..pb as usize], &data[pb as usize..(pb + fb) as usize], &data[(pb + fb) as usize..]))
    }

    /// Maps the first `len` bytes of `buffer`, copies them out and unmaps.
    fn read(&self, buffer: &wgpu::Buffer, len: u64) -> Vec<u8> {
        let slice = buffer.slice(..len);
        let (tx, rx) = mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        let _ = self.device.poll(wgpu::Maintain::Wait);
        rx.recv().expect("map callback dropped").expect("mapping the readback buffer failed");
        let out = slice.get_mapped_range().to_vec();
        buffer.unmap();
        out
    }
}

fn read_vert(bytes: &[u8], i: usize) -> (Vec3, Vec3, Weights) {
    let n = VERT_BYTES as usize;
    let f = |k: usize| f32::from_le_bytes(bytes[i * n + k * 4..i * n + k * 4 + 4].try_into().unwrap());
    (Vec3::new(f(0), f(1), f(2)), Vec3::new(f(4), f(5), f(6)), std::array::from_fn(|c| f(8 + c)))
}

/// Builds the surface: every flat vertex, then the patch vertices the
/// triangles use, in order of first use.
fn compact(patches: &[u8], flats: &[u8], indices: &[u8]) -> Surface {
    let flat_count = flats.len() / VERT_BYTES as usize;
    let mut surface = Surface::default();
    let push = |s: &mut Surface, (p, n, w): (Vec3, Vec3, Weights)| {
        s.positions.push(p);
        s.normals.push(n);
        s.weights.push(w);
    };
    for i in 0..flat_count {
        push(&mut surface, read_vert(flats, i));
    }
    let mut remap = vec![u32::MAX; patches.len() / VERT_BYTES as usize];
    surface.indices.reserve(indices.len() / 4);
    for chunk in indices.as_chunks::<4>().0 {
        let index = u32::from_le_bytes(*chunk);
        let out = if index & FLAT != 0 {
            index & !FLAT
        } else {
            let slot = &mut remap[index as usize];
            if *slot == u32::MAX {
                *slot = surface.positions.len() as u32;
                push(&mut surface, read_vert(patches, index as usize));
            }
            *slot
        };
        surface.indices.push(out);
    }
    surface
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::voxel_terrain::isosurface::test_maps;

    /// Triangles as corner positions rounded to 1/1024, rotated so the
    /// smallest corner comes first (keeping the winding), sorted.
    fn triangle_set(s: &Surface) -> Vec<[[i32; 3]; 3]> {
        let q = |v: Vec3| (v * 1024.0).round().as_ivec3().to_array();
        let mut out: Vec<_> = s
            .triangles()
            .map(|t| {
                let t = t.map(q);
                let first = (0..3).min_by_key(|&i| t[i]).unwrap();
                [t[first], t[(first + 1) % 3], t[(first + 2) % 3]]
            })
            .collect();
        out.sort();
        out
    }

    /// How many of `a` have no partner in `b` (as multisets).
    fn unmatched<T: Ord + Clone>(a: &[T], b: &[T]) -> usize {
        let mut b = b.to_vec();
        b.sort();
        a.iter().filter(|t| b.binary_search(t).map(|i| { b.remove(i); }).is_err()).count()
    }

    #[test]
    fn the_gpu_mesher_matches_the_cpu_mesher() {
        let Some(gpu) = GpuMesher::headless(32) else {
            eprintln!("no GPU adapter; skipping");
            return;
        };
        let maps = [
            ("sphere grass", test_maps::sphere(32, 11.3, Material::Grass)),
            ("box stone", test_maps::tilted_box(32, 8.4, Material::Stone)),
            ("hills", test_maps::hills(32, Material::Stone)),
            ("noise", test_maps::pseudo_random(32, 3)),
        ];
        for (name, buffer) in maps {
            for options in [MeshOptions::default(), MeshOptions::chunk(32, 4), MeshOptions { snap: 8, owned: None }] {
                let cpu = dual::mesh(&buffer, &options);
                let on_gpu = gpu.mesh(&buffer, &options).expect("overflowed");
                assert_eq!(on_gpu.triangle_count(), cpu.triangle_count(), "{name} {options:?}: triangle count");
                let dv = on_gpu.vertex_count().abs_diff(cpu.vertex_count());
                assert!(dv * 200 <= cpu.vertex_count().max(1), "{name} {options:?}: {} vertices vs {}", on_gpu.vertex_count(), cpu.vertex_count());
                // Snapped, the triangles are the same; a last-bit
                // difference may still flip the odd near-tie.
                let differ = unmatched(&triangle_set(&cpu), &triangle_set(&on_gpu));
                assert!(differ * 200 <= cpu.triangle_count().max(1), "{name} {options:?}: {differ} of {} triangles differ", cpu.triangle_count());
                // Every material channel carries the same weight overall.
                let totals = |s: &Surface| s.weights.iter().fold([0.0f32; CHANNELS], |mut t, w| {
                    for (t, w) in t.iter_mut().zip(w) {
                        *t += w;
                    }
                    t
                });
                let (a, b) = (totals(&cpu), totals(&on_gpu));
                for c in 0..CHANNELS {
                    assert!((a[c] - b[c]).abs() <= 0.01 * a[c].max(1.0), "{name} {options:?}: channel {c} {} vs {}", a[c], b[c]);
                }
            }
            // Unsnapped, smooth positions agree to float precision; sharp
            // ones can move further where the QEF is near its truncation
            // threshold (GPU sqrt and fused multiply-adds differ in the last
            // bits), and ties between diagonals can go either way.
            let options = MeshOptions { snap: 0, owned: None };
            let cpu = dual::mesh(&buffer, &options);
            let on_gpu = gpu.mesh(&buffer, &options).expect("overflowed");
            assert_eq!(on_gpu.triangle_count(), cpu.triangle_count(), "{name} unsnapped: triangle count");
            let q = |s: &Surface| s.positions.iter().map(|v| (*v * 64.0).round().as_ivec3().to_array()).collect::<Vec<_>>();
            let differ = unmatched(&q(&cpu), &q(&on_gpu));
            assert!(differ * 33 <= cpu.vertex_count().max(1), "{name} unsnapped: {differ} of {} vertices differ", cpu.vertex_count());
        }
    }

    #[test]
    fn an_overflowing_buffer_falls_back_to_the_cpu() {
        let Some(gpu) = GpuMesher::headless(64) else {
            eprintln!("no GPU adapter; skipping");
            return;
        };
        let buffer = test_maps::pseudo_random(64, 3);
        let options = MeshOptions::default();
        assert!(gpu.mesh(&buffer, &options).is_none(), "worst-case noise should overflow");
        assert_eq!(gpu.mesh_or_cpu(&buffer, &options), dual::mesh(&buffer, &options));
    }
}
