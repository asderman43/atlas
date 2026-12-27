//! What the graphics card keeps to relight chunks, and the pass that does.
//!
//! - **Always, for the chunks there of levels 0 and 1:** their solid bits, 32 KB each, in one
//!   buffer. Any job may so read any chunk's: light that crosses borders does ([`super::spread`]).
//! - **From the first edit on:** the solid bits of edited bricks with rock, 512 bytes each, and
//!   the table to find them by. For a frame's jobs, `C` of their footprints, 1.5 KB of
//!   shade from other chunks where there is any, and 80 bytes each.
//!
//! A mesh is looked up in Bevy's buffers when its job runs, as they are moved when they grow.

use atlas_world::{edits::bits::ROWS, terrain::CHUNK};
use bevy::{
    platform::collections::HashMap,
    prelude::*,
    render::{
        diagnostic::RecordDiagnostics,
        mesh::allocator::MeshAllocator,
        render_resource::{
            binding_types::{storage_buffer_read_only_sized, storage_buffer_sized, uniform_buffer_sized},
            BindGroup, BindGroupEntry, BindGroupLayoutDescriptor, BindGroupLayoutEntries, BindingResource, Buffer, BufferId, BufferUsages,
            CachedComputePipelineId, ComputePassDescriptor, ComputePipelineDescriptor, PipelineCache, ShaderStages,
        },
        renderer::{RenderContext, RenderDevice, RenderQueue},
    },
};
use std::{collections::VecDeque, num::NonZeroU64, sync::atomic::Ordering, sync::Arc};

use super::{is_broken, room::{bytes_of, part, stretch, Room}, slots::Slots, table::{self, Table}, Change, Failed, Job, ToCard};

/// Storage buffers the shader has.
pub(super) const STORAGE_BUFFERS: u32 = 5;

/// A chunk's solid bits, in bytes.
const SOLID: u64 = (CHUNK * CHUNK * 8) as u64;
/// A brick's.
const BRICK: u64 = 2 * ROWS as u64;
/// Bytes and words of a vertex.
pub(super) const VERTEX: u64 = 24;
/// The shader's `Job`, in words; each at a multiple of what a uniform's place must be of.
const JOB: usize = 20;
const JOB_APART: usize = 256;
/// No shade from other chunks.
const NONE: u32 = u32::MAX;

/// Vertices relit in a frame, at most (but always a mesh), some 2 ms on a GTX 1060; and with those of
/// chunks never drawn yet, that they are lit before they are. The rest wait for the next.
const A_FRAME: u32 = 60_000;
const WITH_NEW: u32 = 200_000;
/// Frames a job waits for its mesh to be in Bevy's buffers. It is a frame late at most; one
/// that went meanwhile never comes.
const PATIENCE: u32 = 30;

#[derive(Resource, Default)]
pub(super) struct Card {
    pub(super) slots: Slots,
    pub(super) solid: Room,
    table: Table,
    bricks: Room,
    places: Room,
    land: Room,
    params: Room,
    /// What came from the game and isn't on the card yet.
    news: Vec<ToCard>,
    /// Jobs, and the frames each waited for its mesh.
    jobs: VecDeque<(Job, u32)>,
    /// Per pass its meshes, their vertices, and the time it took to set up (us).
    #[cfg(test)]
    pub(super) passes: Vec<(usize, u32, f64)>,
}

#[derive(Resource)]
pub(super) struct Pipeline {
    layout: BindGroupLayoutDescriptor,
    id: CachedComputePipelineId,
}

pub(super) fn make_pipeline(mut commands: Commands, assets: Res<AssetServer>, cache: Res<PipelineCache>) {
    let read = || storage_buffer_read_only_sized(false, None);
    let layout = BindGroupLayoutDescriptor::new(
        "relight",
        &BindGroupLayoutEntries::sequential(ShaderStages::COMPUTE, (storage_buffer_sized(false, None), read(), read(), read(), read(), uniform_buffer_sized(true, NonZeroU64::new(4 * JOB as u64)))),
    );
    let id = cache.queue_compute_pipeline(ComputePipelineDescriptor {
        label: Some("relight".into()),
        layout: vec![layout.clone()],
        shader: assets.load("shaders/terrain/relight.wesl"),
        entry_point: Some("relight".into()),
        ..default()
    });
    commands.insert_resource(Pipeline { layout, id });
}

impl Card {
    pub(super) fn take(&mut self, news: ToCard) {
        if news.forget_edits || !(news.changes.is_empty() && news.bricks.is_empty() && news.jobs.is_empty()) {
            self.news.push(news);
        }
    }

    /// Puts the news on the card. How many bytes the edits took.
    fn read_news(&mut self, device: &RenderDevice, queue: &RenderQueue) -> usize {
        let mut sent = 0;
        let mut solid: HashMap<u32, Box<[u64]>> = HashMap::default();
        for ToCard { changes, forget_edits, bricks, jobs, .. } in std::mem::take(&mut self.news) {
            for change in changes {
                let (Change::Solid(key, _) | Change::Gone(key)) = change;
                // They were for another mesh of it.
                self.jobs.retain(|j| j.0.key != key);
                match change {
                    Change::Solid(key, rows) => _ = solid.insert(self.slots.take(key), rows),
                    Change::Gone(key) => self.slots.give_back(key),
                }
            }
            if forget_edits {
                self.table = Table::default();
                self.jobs.clear();
                for room in [&mut self.bricks, &mut self.places, &mut self.land, &mut self.params] {
                    *room = Room::default();
                }
            }
            for (b, bits) in bricks {
                sent += self.put_brick(b, &bits[..], device, queue);
            }
            for job in jobs {
                let at = if job.first { self.jobs.iter().position(|(j, _)| !j.first) } else { None };
                self.jobs.insert(at.unwrap_or(self.jobs.len()), (job, 0));
            }
        }
        // (One may have come and gone.)
        solid.retain(|slot, _| self.slots.is_taken(*slot));
        let have = (self.solid.size / SOLID) as u32;
        self.solid.resize(self.slots.room(have) as u64 * SOLID, true, "chunks' solid bits", BufferUsages::STORAGE, device, queue);
        for (slot, rows) in solid {
            let bytes: Vec<u8> = rows.iter().flat_map(|r| r.to_le_bytes()).collect();
            queue.write_buffer(self.solid.get(), slot as u64 * SOLID, &bytes);
        }
        sent
    }

    fn put_brick(&mut self, b: IVec3, bits: &[u32], device: &RenderDevice, queue: &RenderQueue) -> usize {
        let (number, place) = self.table.put(b);
        self.bricks.grow(self.table.len() as u64 * BRICK, true, "edited bricks", BufferUsages::STORAGE, device, queue);
        queue.write_buffer(self.bricks.get(), number as u64 * BRICK, &bytes_of(bits));
        let entries = self.table.entries();
        let all = size_of_val(entries) as u64;
        let from = if all == self.places.size { place.map(|p| p..p + 1) } else { Some(0..entries.len()) };
        self.places.resize(all, false, "edited bricks' places", BufferUsages::STORAGE, device, queue);
        let Some(from) = from else { return bits.len() * 4 };
        let bytes = table::bytes(&entries[from.clone()]);
        queue.write_buffer(self.places.get(), 16 * from.start as u64, &bytes);
        bits.len() * 4 + bytes.len()
    }

    /// The next jobs whose meshes are there, up to a frame's worth.
    fn next_jobs<'a>(&mut self, meshes: &'a MeshAllocator) -> Vec<(Job, &'a Buffer, std::ops::Range<u32>)> {
        let (mut out, mut vertices) = (Vec::new(), 0);
        let mut waiting = VecDeque::new();
        while let Some((job, waited)) = self.jobs.pop_front() {
            match meshes.mesh_vertex_slice(&job.mesh) {
                Some(slice) => {
                    let count = slice.range.end - slice.range.start;
                    if vertices > 0 && vertices + count > if job.first { WITH_NEW } else { A_FRAME } {
                        self.jobs.push_front((job, waited));
                        break;
                    }
                    vertices += count;
                    out.push((job, slice.buffer, slice.range));
                }
                None if waited < PATIENCE => waiting.push_back((job, waited + 1)),
                None => {}
            }
        }
        // Before those that came later: of two for a mesh the later must be the last.
        waiting.append(&mut self.jobs);
        self.jobs = waiting;
        out
    }

    /// Jobs not run yet.
    #[cfg(test)]
    pub(super) fn waiting(&self) -> usize {
        self.jobs.len() + self.news.iter().map(|n| n.jobs.len()).sum::<usize>()
    }

    pub(super) fn video_bytes(&self) -> [u64; 2] {
        [self.solid.size, self.bricks.size + self.places.size + self.land.size + self.params.size]
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn relight(
    mut context: RenderContext,
    mut card: ResMut<Card>,
    pipeline: Res<Pipeline>,
    cache: Res<PipelineCache>,
    meshes: Res<MeshAllocator>,
    device: Res<RenderDevice>,
    queue: Res<RenderQueue>,
    failed: Res<Failed>,
) {
    let card = &mut *card;
    if card.news.is_empty() && card.jobs.is_empty() {
        return;
    }
    let started = std::time::Instant::now();
    let mut sent = card.read_news(&device, &queue);
    if is_broken(&cache, pipeline.id) {
        failed.0.store(true, Ordering::Relaxed);
        card.jobs.clear();
        return;
    }
    let Some(ready) = cache.get_compute_pipeline(pipeline.id) else { return };
    if card.jobs.is_empty() {
        return;
    }
    let jobs = card.next_jobs(&meshes);
    if jobs.is_empty() {
        return;
    }

    // `C` of each footprint once, and each job's numbers.
    let limits = device.limits();
    let (mut land, mut params) = (Vec::<u32>::new(), Vec::<u32>::new());
    let mut lands: Vec<(Arc<[u32]>, u32)> = Vec::new();
    let mut runs = Vec::new();
    let mut vertices = 0;
    for (job, buffer, range) in &jobs {
        let Some(slot) = card.slots.get(job.key) else { continue };
        if !buffer.usage().contains(BufferUsages::STORAGE) {
            failed.0.store(true, Ordering::Relaxed);
            return;
        }
        let at = lands.iter().find(|l| Arc::ptr_eq(&l.0, &job.land)).map(|l| l.1).unwrap_or_else(|| {
            let at = land.len() as u32;
            land.extend_from_slice(&job.land);
            lands.push((job.land.clone(), at));
            at
        });
        let beyond = job.beyond.as_ref().map_or(NONE, |_| land.len() as u32);
        land.extend(job.beyond.iter().flat_map(|planes| planes.iter().flatten()).flat_map(|row| [*row as u32, (*row >> 32) as u32]));
        let mesh = range.start as u64 * VERTEX..range.end as u64 * VERTEX;
        let bound = stretch(buffer.size(), limits.max_storage_buffer_binding_size, limits.min_storage_buffer_offset_alignment as u64, mesh.clone());
        let count = range.end - range.start;
        let origin = job.key.sample_origin();
        let (lo, hi) = job.rock.unwrap_or_default();
        let int = |v: i32| v as u32;
        params.resize(runs.len() * JOB_APART / 4, 0);
        params.extend([int(origin.x), int(origin.y), int(origin.z), int(job.key.step())]);
        params.extend([int(lo.x), int(lo.y), int(lo.z), ((mesh.start - bound.start) / 4) as u32]);
        params.extend([int(hi.x), int(hi.y), int(hi.z), count]);
        params.extend([slot * (SOLID / 4) as u32, at, job.across.map_or(3, |a| a as u32), card.table.entries().len().max(1) as u32 - 1]);
        params.extend([beyond, job.lowers as u32, 0, 0]);
        runs.push((*buffer, bound, count));
        vertices += count;
    }
    let storage = BufferUsages::STORAGE;
    card.land.grow(4 * land.len() as u64, false, "land's shadow", storage, &device, &queue);
    card.params.grow((runs.len() * JOB_APART) as u64, false, "relight jobs", BufferUsages::UNIFORM, &device, &queue);
    // There may be no edited rock at all; the shader's bindings are there all the same.
    card.bricks.grow(BRICK, true, "edited bricks", storage, &device, &queue);
    if card.places.size == 0 {
        card.places.resize(16, false, "edited bricks' places", storage, &device, &queue);
        queue.write_buffer(card.places.get(), 0, &table::bytes(&[table::EMPTY]));
    }
    queue.write_buffer(card.land.get(), 0, &bytes_of(&land));
    queue.write_buffer(card.params.get(), 0, &bytes_of(&params));
    sent += 4 * (land.len() + params.len());

    let layout = cache.get_bind_group_layout(&pipeline.layout);
    let mut groups: HashMap<(BufferId, u64), BindGroup> = HashMap::default();
    for (buffer, bound, _) in &runs {
        groups.entry((buffer.id(), bound.start)).or_insert_with(|| {
            let all = [card.solid.get(), card.land.get(), card.bricks.get(), card.places.get()].map(|b| b.as_entire_binding());
            let [solid, land, bricks, places] = all;
            let entries = [BindingResource::Buffer(part(buffer, bound.start, bound.end - bound.start)), solid, land, bricks, places, BindingResource::Buffer(part(card.params.get(), 0, 4 * JOB as u64))];
            let entries: Vec<BindGroupEntry> = entries.into_iter().zip(0..).map(|(resource, binding)| BindGroupEntry { binding, resource }).collect();
            device.create_bind_group("relight", &layout, &entries)
        });
    }
    let diagnostics = context.diagnostic_recorder();
    let diagnostics = diagnostics.as_deref();
    let mut pass = context.command_encoder().begin_compute_pass(&ComputePassDescriptor { label: Some("relight"), ..default() });
    let span = diagnostics.pass_span(&mut pass, "relight");
    pass.set_pipeline(ready);
    for (i, (buffer, bound, count)) in runs.iter().enumerate() {
        pass.set_bind_group(0, &groups[&(buffer.id(), bound.start)], &[(i * JOB_APART) as u32]);
        pass.dispatch_workgroups(count.div_ceil(64), 1, 1);
    }
    span.end(&mut pass);
    drop(pass);
    #[cfg(test)]
    card.passes.push((runs.len(), vertices, started.elapsed().as_secs_f64() * 1e6));
    if crate::dev::exp("relightlog") {
        let [kept, edits] = card.video_bytes();
        let took = started.elapsed().as_secs_f64() * 1e6;
        info!("relit {} meshes ({} before their first frame, {} such wait), {vertices} vertices, {} footprints: {took:.0} us, {sent} bytes sent; on the card {} KB of chunks, {} KB of edits; {} jobs wait", runs.len(), jobs.iter().filter(|j| j.0.first).count(), card.jobs.iter().filter(|j| j.0.first).count(), lands.len(), kept / 1024, edits / 1024, card.jobs.len());
    }
}
