//! The water tick on the GPU (`sim.wgsl`): the same column model as
//! [`WaterSim::step`], run over every room at once.
//!
//! [`WaterSim`] stays the authority. It is what edits, the renderer and the
//! HUD read. [`GpuWaterSim::step`] uploads the sim when something outside the
//! tick changed it (its revision moved), runs one tick, reads the rooms and
//! waterfalls back into it, and returns the columns that changed, as
//! [`WaterSim::step`] does.
//!
//! Differences from the CPU tick:
//! - It is dense: every room runs every tick. There is no activity set, which
//!   on the GPU costs nothing.
//! - Each receiving room has one waterfall; the CPU keeps a list per column.
//! - Float rounding may differ in the last bit, so the two ticks agree on
//!   behaviour, not bit for bit. Water is integer and conserved exactly
//!   either way.
//!
//! Is it faster? No, at this world's size: see `docs/dual-contouring-and-water.md`.
//! The CPU tick takes about 0.1 ms; one GPU round trip takes about 1 ms. It is
//! here because the question was asked, and as the start for a world big
//! enough that the CPU's active set is no longer small.

use std::sync::mpsc;

use bevy::prelude::*;

use super::sim::{Waterfall, WaterSim, FULL};

const ROOM_BYTES: u64 = 32;
const FALL_BYTES: u64 = 32;
const SOURCE_BYTES: u64 = 16;

/// The GPU side of a [`WaterSim`].
pub struct GpuWaterSim {
    device: wgpu::Device,
    queue: wgpu::Queue,
    layout: wgpu::BindGroupLayout,
    sources_pass: wgpu::ComputePipeline,
    flow: wgpu::ComputePipeline,
    apply: wgpu::ComputePipeline,
    params: wgpu::Buffer,
    /// Everything sized by the room count, rebuilt when it changes.
    state: Option<State>,
    /// The sim revision last uploaded.
    revision: Option<u64>,
}

struct State {
    rooms: u32,
    col_start: wgpu::Buffer,
    rooms_buf: wgpu::Buffer,
    delta: wgpu::Buffer,
    moved: wgpu::Buffer,
    falls: wgpu::Buffer,
    sources: wgpu::Buffer,
    source_cap: u32,
    staging: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    /// Per room, its column, in the uploaded layout.
    room_column: Vec<u32>,
}

fn words(w: &[u32]) -> Vec<u8> {
    w.iter().flat_map(|v| v.to_le_bytes()).collect()
}

impl GpuWaterSim {
    pub fn new(device: wgpu::Device, queue: wgpu::Queue) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("water sim"),
            source: wgpu::ShaderSource::Wgsl(include_str!("sim.wgsl").into()),
        });
        let entry = |binding: u32, ty: wgpu::BufferBindingType| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Buffer { ty, has_dynamic_offset: false, min_binding_size: None },
            count: None,
        };
        use wgpu::BufferBindingType as B;
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("water sim"),
            entries: &[
                entry(0, B::Uniform),
                entry(1, B::Storage { read_only: true }),
                entry(2, B::Storage { read_only: false }),
                entry(3, B::Storage { read_only: false }),
                entry(4, B::Storage { read_only: false }),
                entry(5, B::Storage { read_only: false }),
                entry(6, B::Storage { read_only: true }),
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("water sim"),
            bind_group_layouts: &[&layout],
            push_constant_ranges: &[],
        });
        let pipeline = |name: &str| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(name),
                layout: Some(&pipeline_layout),
                module: &module,
                entry_point: Some(name),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        let (sources_pass, flow, apply) = (pipeline("add_sources"), pipeline("flow"), pipeline("apply"));
        let params = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("water params"),
            size: 32,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        GpuWaterSim { device, queue, layout, sources_pass, flow, apply, params, state: None, revision: None }
    }

    /// A GPU sim on a fresh headless device, or `None` without a GPU.
    pub fn headless() -> Option<Self> {
        let instance = wgpu::Instance::default();
        let adapter = bevy::tasks::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            ..Default::default()
        }))?;
        let (device, queue) = bevy::tasks::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default(), None)).ok()?;
        Some(GpuWaterSim::new(device, queue))
    }

    fn buffer(&self, label: &str, size: u64, usage: wgpu::BufferUsages) -> wgpu::Buffer {
        self.device.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size: size.max(16), usage, mapped_at_creation: false })
    }

    /// Uploads the whole sim: layout, water, flux and waterfalls.
    fn upload(&mut self, sim: &WaterSim) {
        let columns = &sim.columns;
        let mut col_start = Vec::with_capacity(columns.len() + 1);
        let mut room_column = Vec::new();
        let mut rooms = Vec::new();
        let mut falls = Vec::new();
        for (i, col) in columns.iter().enumerate() {
            col_start.push(room_column.len() as u32);
            let first = room_column.len();
            for r in &col.rooms {
                room_column.push(i as u32);
                rooms.extend(words(&[r.lo, r.hi, r.water, i as u32]));
                for f in r.flux {
                    rooms.extend(f.to_le_bytes());
                }
                let mut fall = [0u32; 8];
                fall[7] = sim.edge_level(i);
                falls.push(fall);
            }
            for f in &col.falls {
                if let Some(k) = col.room_at_or_below(f.bottom) {
                    let slot = &mut falls[first + k];
                    slot[3] = f.rate.to_bits();
                    slot[4] = f.top;
                    slot[5] = f.bottom;
                }
            }
        }
        col_start.push(room_column.len() as u32);
        let n = room_column.len() as u32;

        use wgpu::BufferUsages as U;
        let rebuild = self.state.as_ref().is_none_or(|s| s.rooms != n || s.room_column.len() != room_column.len() || s.col_start.size() < col_start.len() as u64 * 4);
        if rebuild {
            let col_start_buf = self.buffer("col start", col_start.len() as u64 * 4, U::STORAGE | U::COPY_DST);
            let rooms_buf = self.buffer("rooms", n as u64 * ROOM_BYTES, U::STORAGE | U::COPY_DST | U::COPY_SRC);
            let delta = self.buffer("delta", n as u64 * 4, U::STORAGE | U::COPY_DST);
            let moved = self.buffer("moved", n as u64 * 4, U::STORAGE | U::COPY_DST);
            let falls_buf = self.buffer("falls", n as u64 * FALL_BYTES, U::STORAGE | U::COPY_DST | U::COPY_SRC);
            let source_cap = 16;
            let sources = self.buffer("sources", source_cap as u64 * SOURCE_BYTES, U::STORAGE | U::COPY_DST);
            let staging = self.buffer("water staging", n as u64 * (ROOM_BYTES + FALL_BYTES), U::MAP_READ | U::COPY_DST);
            let bind_group = self.bind_group(&col_start_buf, &rooms_buf, &delta, &moved, &falls_buf, &sources);
            self.state = Some(State {
                rooms: n,
                col_start: col_start_buf,
                rooms_buf,
                delta,
                moved,
                falls: falls_buf,
                sources,
                source_cap,
                staging,
                bind_group,
                room_column: Vec::new(),
            });
        }
        let state = self.state.as_mut().unwrap();
        self.queue.write_buffer(&state.col_start, 0, &words(&col_start));
        self.queue.write_buffer(&state.rooms_buf, 0, &rooms);
        self.queue.write_buffer(&state.falls, 0, &falls.iter().flat_map(|f| words(f)).collect::<Vec<_>>());
        let zeros = vec![0u8; n as usize * 4];
        self.queue.write_buffer(&state.delta, 0, &zeros);
        self.queue.write_buffer(&state.moved, 0, &zeros);
        state.room_column = room_column;
        self.revision = Some(sim.revision);
    }

    fn bind_group(
        &self,
        col_start: &wgpu::Buffer,
        rooms: &wgpu::Buffer,
        delta: &wgpu::Buffer,
        moved: &wgpu::Buffer,
        falls: &wgpu::Buffer,
        sources: &wgpu::Buffer,
    ) -> wgpu::BindGroup {
        self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("water sim"),
            layout: &self.layout,
            entries: &[&self.params, col_start, rooms, delta, moved, falls, sources]
                .iter()
                .enumerate()
                .map(|(i, b)| wgpu::BindGroupEntry { binding: i as u32, resource: b.as_entire_binding() })
                .collect::<Vec<_>>(),
        })
    }

    /// One tick of `sim` on the GPU. Returns the columns that changed.
    pub fn step(&mut self, sim: &mut WaterSim) -> Vec<u32> {
        if self.revision != Some(sim.revision) || self.state.is_none() {
            self.upload(sim);
        }
        // Sources: each to the room at or below its cell, up to the cell top.
        let mut sources = Vec::new();
        {
            let state = self.state.as_ref().unwrap();
            let col_start = |i: usize| state.room_column.partition_point(|&c| (c as usize) < i);
            for s in sim.sources.iter().chain(&sim.inflows) {
                let i = sim.column_index(s.cell.x, s.cell.z);
                let h = (s.cell.y + 1) * FULL;
                let col = &sim.columns[i];
                let Some(r) = col.room_at_or_below(h - 1) else { continue };
                let limit = h.min(col.rooms[r].hi);
                sources.extend(words(&[(col_start(i) + r) as u32, limit, s.rate, 0]));
            }
        }
        let source_count = (sources.len() as u64 / SOURCE_BYTES) as u32;
        if source_count > self.state.as_ref().unwrap().source_cap {
            let cap = source_count.next_power_of_two();
            let buf = self.buffer("sources", cap as u64 * SOURCE_BYTES, wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST);
            let s = self.state.as_ref().unwrap();
            let bind_group = self.bind_group(&s.col_start, &s.rooms_buf, &s.delta, &s.moved, &s.falls, &buf);
            let s = self.state.as_mut().unwrap();
            s.sources = buf;
            s.source_cap = cap;
            s.bind_group = bind_group;
        }
        let state = self.state.as_ref().unwrap();
        let n = state.rooms;
        let dims = sim.dims();
        self.queue.write_buffer(
            &self.params,
            0,
            &words(&[dims.x, dims.z, n, source_count, sim.params.drain_edges as u32, sim.params.evaporate_at, sim.params.edge_level, sim.params.drain_floor as u32]),
        );
        if !sources.is_empty() {
            self.queue.write_buffer(&state.sources, 0, &sources);
        }

        let mut encoder = self.device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_bind_group(0, &state.bind_group, &[]);
            if source_count > 0 {
                pass.set_pipeline(&self.sources_pass);
                pass.dispatch_workgroups(source_count.div_ceil(64), 1, 1);
            }
            let groups = n.div_ceil(64).max(1);
            pass.set_pipeline(&self.flow);
            pass.dispatch_workgroups(groups, 1, 1);
            pass.set_pipeline(&self.apply);
            pass.dispatch_workgroups(groups, 1, 1);
        }
        let room_bytes = n as u64 * ROOM_BYTES;
        encoder.copy_buffer_to_buffer(&state.rooms_buf, 0, &state.staging, 0, room_bytes);
        encoder.copy_buffer_to_buffer(&state.falls, 0, &state.staging, room_bytes, n as u64 * FALL_BYTES);
        self.queue.submit([encoder.finish()]);

        let slice = state.staging.slice(..);
        let (tx, rx) = mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        let _ = self.device.poll(wgpu::Maintain::Wait);
        rx.recv().expect("map callback dropped").expect("mapping the water readback failed");
        let changed = {
            let data = slice.get_mapped_range();
            read_back(sim, &state.room_column, &data[..room_bytes as usize], &data[room_bytes as usize..])
        };
        state.staging.unmap();
        changed
    }
}

/// Writes the GPU's rooms and waterfalls into `sim`; returns the changed
/// columns and makes them the sim's active set.
fn read_back(sim: &mut WaterSim, room_column: &[u32], rooms: &[u8], falls: &[u8]) -> Vec<u32> {
    let word = |b: &[u8], i: usize| u32::from_le_bytes(b[i * 4..i * 4 + 4].try_into().unwrap());
    let mut changed: Vec<u32> = Vec::new();
    let mut drained_now = Vec::new();
    let mut k = 0usize;
    for i in 0..sim.columns.len() {
        let col = &mut sim.columns[i];
        let mut any = !col.falls.is_empty();
        let mut new_falls = Vec::new();
        for r in col.rooms.iter_mut() {
            debug_assert_eq!(room_column[k] as usize, i);
            let base = k * 8;
            let water = word(rooms, base + 2);
            if water != r.water {
                any = true;
            }
            r.water = water;
            for d in 0..4 {
                r.flux[d] = f32::from_bits(word(rooms, base + 4 + d));
            }
            let drained = word(falls, base + 6);
            if drained > 0 {
                // Through the floor if it is open; otherwise over a side.
                drained_now.push((i, drained as u64, sim.params.drain_floor && r.lo == 0));
            }
            let rate = f32::from_bits(word(falls, base + 3));
            if rate >= 1.0 {
                new_falls.push(Waterfall { top: word(falls, base + 4), bottom: word(falls, base + 5), rate, fed: 0 });
            }
            k += 1;
        }
        any |= !new_falls.is_empty();
        col.falls = new_falls;
        if any {
            changed.push(i as u32);
        }
    }
    for (i, units, floor) in drained_now {
        sim.record_drain(i, units, floor);
    }
    for &i in &sim.active {
        sim.is_active[i as usize] = false;
    }
    sim.active.clear();
    for &i in &changed {
        sim.is_active[i as usize] = true;
        sim.active.push(i);
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::voxel_terrain::water::sim::{Source, WaterParams};

    fn tank(dims: UVec3) -> WaterSim {
        let mut g = WaterSim::new(dims);
        g.params = WaterParams { drain_edges: false, edge_level: 0, drain_floor: false, evaporate_at: 0, source_water: false };
        for z in 0..dims.z {
            for x in 0..dims.x {
                let wall = x == 0 || z == 0 || x + 1 == dims.x || z + 1 == dims.z;
                let rooms: &[(u32, u32)] = if wall { &[] } else { &[(FULL, dims.y * FULL)] };
                g.set_rooms(x, z, rooms);
            }
        }
        g
    }

    fn surfaces(g: &WaterSim) -> Vec<u32> {
        g.columns.iter().flat_map(|c| &c.rooms).filter(|r| r.water > 0).map(|r| r.surface()).collect()
    }

    #[test]
    fn the_gpu_tick_conserves_water_and_settles_flat() {
        let Some(mut gpu) = GpuWaterSim::headless() else {
            eprintln!("no GPU adapter; skipping");
            return;
        };
        let mut g = tank(UVec3::new(12, 8, 12));
        for _ in 0..30 {
            g.add(UVec3::new(3, 6, 3), FULL);
            gpu.step(&mut g);
        }
        let total = g.total();
        for _ in 0..3000 {
            gpu.step(&mut g);
            assert_eq!(g.total(), total, "water was not conserved");
        }
        let s = surfaces(&g);
        let (lo, hi) = (*s.iter().min().unwrap(), *s.iter().max().unwrap());
        assert!(hi - lo <= FULL / 50, "surface not flat: {lo}..{hi}");
        assert_eq!(s.len(), 100, "didn't spread over the whole floor");
    }

    #[test]
    fn the_gpu_tick_matches_the_cpu_tick() {
        let Some(mut gpu) = GpuWaterSim::headless() else {
            eprintln!("no GPU adapter; skipping");
            return;
        };
        // A shelf fed by a source, spilling onto a floor: flow, falls,
        // sources. Both ticks from the same start, compared after 60 ticks.
        let dims = UVec3::new(10, 12, 3);
        let mut cpu = tank(dims);
        for x in 1..3 {
            cpu.set_rooms(x, 1, &[(8 * FULL, 12 * FULL)]);
        }
        cpu.sources.push(Source { cell: UVec3::new(1, 8, 1), rate: 150 });
        let mut on_gpu = cpu.clone();
        for _ in 0..60 {
            cpu.step();
            gpu.step(&mut on_gpu);
        }
        assert_eq!(on_gpu.total(), cpu.total(), "different amounts of water");
        for x in 1..dims.x - 1 {
            let (a, b) = (cpu.column(x, 1).rooms[0].water as i64, on_gpu.column(x, 1).rooms[0].water as i64);
            assert!((a - b).abs() <= FULL as i64 / 20, "column {x}: CPU {a}, GPU {b}");
        }
        let (a, b) = (&cpu.column(3, 1).falls, &on_gpu.column(3, 1).falls);
        assert_eq!(a.len(), 1, "the CPU made no waterfall");
        assert_eq!(b.len(), 1, "the GPU made no waterfall");
        assert_eq!(a[0].top, b[0].top);
        assert!((a[0].rate - b[0].rate).abs() < 5.0, "rates {} and {}", a[0].rate, b[0].rate);
    }

    #[test]
    fn an_edit_between_ticks_reaches_the_gpu() {
        let Some(mut gpu) = GpuWaterSim::headless() else {
            eprintln!("no GPU adapter; skipping");
            return;
        };
        let mut g = tank(UVec3::new(6, 6, 6));
        gpu.step(&mut g);
        g.add(UVec3::new(3, 1, 3), 2 * FULL);
        let total = g.total();
        for _ in 0..50 {
            gpu.step(&mut g);
        }
        assert_eq!(g.total(), total);
        assert!(g.column(1, 1).rooms[0].water > 0, "the added water never spread");
    }
}
