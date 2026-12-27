//! Sky light and torch light over the borders of chunks, spread on the graphics card and written
//! into the vertices (`assets/shaders/terrain/light.wesl`, `light_apply.wesl`). Each frame before
//! anything is drawn, for the chunks the game asks ([`LightJob`], from `terrain/stream/relight/borders.rs`).
//!
//! A job is one kind of light for one chunk, in a lane of its own; [`LANES`] go at once, so that
//! a step of theirs is one dispatch. All that is kept is the lanes' scratch memory, from the first
//! job on, and what [`super::card`] keeps: the chunks' solid bits.

use std::{collections::VecDeque, num::NonZeroU64, sync::atomic::Ordering};

use atlas_world::around::{loss, HALVES, LATTICE, SIDE, Source};
use bevy::{
    prelude::*,
    render::{
        diagnostic::RecordDiagnostics,
        mesh::allocator::MeshAllocator,
        render_resource::{
            binding_types::{storage_buffer_read_only_sized, storage_buffer_sized, uniform_buffer_sized},
            BindGroupEntries, BindGroupLayoutDescriptor, BindGroupLayoutEntries, Buffer, BufferUsages, CachedComputePipelineId, CachedPipelineState,
            ComputePassDescriptor, ComputePipelineDescriptor, PipelineCache, ShaderStages,
        },
        renderer::{RenderContext, RenderDevice, RenderQueue},
    },
};

use super::{card::{Card, VERTEX}, room::{bytes_of, part, stretch, Room}, Failed, Light, LightJob};

/// Jobs spread at once, each with 450 KB of scratch memory.
const LANES: usize = 4;
/// Of `light.wesl`: a lane's words of numbers, and of scratch memory.
const LANE_WORDS: usize = 16 + 4 * HALVES * HALVES * HALVES + LATTICE * LATTICE + SIDE / 32 * SIDE;
const PART: u64 = 4 * 115_712;
/// Steps light takes at most: its levels less the first and none.
const STEPS: usize = 14;
/// A uniform's place must be a multiple of this.
const APART: usize = 256;

/// Jobs a frame, at most: some 0.3 ms each on a GTX 1060. Of chunks never drawn yet, that they are
/// lit before they are, and of others, which can wait.
const A_FRAME: usize = 8;
const OF_OTHERS: usize = 3;
/// Frames a job waits for its meshes to be in Bevy's buffers.
const PATIENCE: u32 = 30;

const _: () = assert!(LANE_WORDS == 1236);

#[derive(Resource, Default)]
pub(super) struct Lights {
    /// And the frames each waited for a mesh.
    jobs: VecDeque<(LightJob, u32)>,
    lanes: Room,
    scratch: Room,
    stages: Room,
    meshes: Room,
    /// Per pass its jobs, their vertices, and the time it took to set up (us).
    #[cfg(test)]
    pub(super) passes: Vec<(usize, u32, f64)>,
}

#[derive(Resource)]
pub(super) struct Pipelines {
    spread: BindGroupLayoutDescriptor,
    apply: BindGroupLayoutDescriptor,
    /// `gather`, `seed`, `spread`, `apply`.
    ids: [CachedComputePipelineId; 4],
}

pub(super) fn make_pipelines(mut commands: Commands, assets: Res<AssetServer>, cache: Res<PipelineCache>) {
    let read = || storage_buffer_read_only_sized(false, None);
    let numbers = |words: u64| uniform_buffer_sized(true, NonZeroU64::new(4 * words));
    let spread = BindGroupLayoutDescriptor::new("light spread", &BindGroupLayoutEntries::sequential(ShaderStages::COMPUTE, (read(), read(), storage_buffer_sized(false, None), numbers(4))));
    let apply = BindGroupLayoutDescriptor::new(
        "light apply",
        &BindGroupLayoutEntries::with_indices(ShaderStages::COMPUTE, ((1, read()), (4, read()), (5, storage_buffer_sized(false, None)), (6, numbers(8)))),
    );
    let ids = ["gather", "seed", "spread", "apply"].map(|entry| {
        cache.queue_compute_pipeline(ComputePipelineDescriptor {
            label: Some(format!("light {entry}").into()),
            layout: vec![if entry == "apply" { apply.clone() } else { spread.clone() }],
            shader: assets.load(if entry == "apply" { "shaders/terrain/light_apply.wesl" } else { "shaders/terrain/light.wesl" }),
            entry_point: Some(entry.into()),
            ..default()
        })
    });
    commands.insert_resource(Pipelines { spread, apply, ids });
}

/// A job whose meshes are there: each with its place in Bevy's buffers.
type Ready<'a> = (LightJob, Vec<(&'a Buffer, std::ops::Range<u32>, Option<usize>)>);

impl Lights {
    pub(super) fn take(&mut self, jobs: Vec<LightJob>) {
        for job in jobs {
            // Later is of more: the earlier would only be written over.
            let same = |j: &LightJob| (j.key, j.kind) == (job.key, job.kind);
            let first = job.first || self.jobs.iter().any(|(j, _)| same(j) && j.first);
            self.jobs.retain(|(j, _)| !same(j));
            let job = LightJob { first, ..job };
            // Before those that only change what is seen already.
            let at = if first { self.jobs.iter().position(|(j, _)| !j.first).unwrap_or(self.jobs.len()) } else { self.jobs.len() };
            self.jobs.insert(at, (job, 0));
        }
    }

    pub(super) fn waiting(&self) -> usize {
        self.jobs.len()
    }

    pub(super) fn video_bytes(&self) -> u64 {
        self.lanes.size + self.scratch.size + self.stages.size + self.meshes.size
    }

    /// The next jobs whose meshes are there, up to a frame's worth.
    fn next<'a>(&mut self, meshes: &'a MeshAllocator) -> Vec<Ready<'a>> {
        let mut out = Vec::new();
        let mut waiting = VecDeque::new();
        while let Some((job, waited)) = self.jobs.pop_front() {
            let there: Vec<_> = job.meshes.iter().filter_map(|(m, across)| meshes.mesh_vertex_slice(m).map(|s| (s.buffer, s.range, *across))).collect();
            if there.len() < job.meshes.len() && waited < PATIENCE {
                waiting.push_back((job, waited + 1));
                continue;
            }
            if out.len() >= if job.first { A_FRAME } else { OF_OTHERS } {
                self.jobs.push_front((job, waited));
                break;
            }
            if !there.is_empty() {
                out.push((job, there));
            }
        }
        waiting.append(&mut self.jobs);
        self.jobs = waiting;
        out
    }
}

/// A lane's numbers, as `light.wesl` reads them. `torches`: where those of all lanes start, less
/// the ones written so far.
fn lane(job: &LightJob, own: u32, card: &Card, torches: usize) -> Vec<i32> {
    let around = &job.around;
    let origin = job.key.sample_origin();
    let heights = &around.heights;
    let mut out = vec![origin.x, origin.y, origin.z, job.key.step(), (job.kind == Light::Torch) as i32, torches as i32, job.torches.len() as i32, own as i32];
    out.extend([heights.first.x, heights.first.y, heights.apart, loss(job.key.level) as i32, 0, 0, 0, 0]);
    for source in &around.sources {
        let (from, code) = match source {
            Source::All(solid) => (IVec3::ZERO, if *solid { -3 } else { -2 }),
            // One that went since is as one not known.
            Source::Chunk(key) => card.slots.get(*key).map_or((IVec3::ZERO, -1), |slot| (key.sample_origin(), (slot << 1) as i32 | key.level as i32)),
            Source::Height => (IVec3::ZERO, -1),
        };
        out.extend([from.x, from.y, from.z, code]);
    }
    out.extend(&heights.of[..]);
    out.extend(around.sky.iter().map(|w| *w as i32));
    debug_assert_eq!(out.len(), LANE_WORDS);
    out
}

#[allow(clippy::too_many_arguments)]
pub(super) fn light(
    mut context: RenderContext,
    card: Res<Card>,
    mut lights: ResMut<Lights>,
    pipelines: Res<Pipelines>,
    cache: Res<PipelineCache>,
    meshes: Res<MeshAllocator>,
    device: Res<RenderDevice>,
    queue: Res<RenderQueue>,
    failed: Res<Failed>,
) {
    if lights.jobs.is_empty() {
        return;
    }
    let started = std::time::Instant::now();
    if pipelines.ids.iter().any(|id| matches!(cache.get_compute_pipeline_state(*id), CachedPipelineState::Err(_))) {
        failed.0.store(true, Ordering::Relaxed);
        lights.jobs.clear();
        return;
    }
    let ready = pipelines.ids.map(|id| cache.get_compute_pipeline(id));
    let [Some(gather), Some(seed), Some(spread), Some(apply)] = ready else { return };
    let lights = &mut *lights;
    let mut jobs = lights.next(&meshes);
    jobs.retain(|j| card.slots.get(j.0.key).is_some());
    if jobs.is_empty() {
        return;
    }
    if jobs.iter().flat_map(|j| &j.1).any(|m| !m.0.usage().contains(BufferUsages::STORAGE)) {
        failed.0.store(true, Ordering::Relaxed);
        return;
    }

    let limits = device.limits();
    let (mut lanes, mut torches) = (Vec::<i32>::new(), Vec::<i32>::new());
    let mut numbers = Vec::<u32>::new();
    let mut runs = Vec::new();
    let mut vertices = 0;
    for (i, (job, there)) in jobs.iter().enumerate() {
        let own = card.slots.get(job.key).expect("asked above");
        lanes.extend(lane(job, own, &card, jobs.len() * LANE_WORDS + torches.len()));
        torches.extend(job.torches.iter().flat_map(|t| t.to_array()));
        for (buffer, range, across) in there {
            let bytes = range.start as u64 * VERTEX..range.end as u64 * VERTEX;
            let bound = stretch(buffer.size(), limits.max_storage_buffer_binding_size, limits.min_storage_buffer_offset_alignment as u64, bytes.clone());
            let count = range.end - range.start;
            numbers.resize(runs.len() * APART / 4, 0);
            numbers.extend([((bytes.start - bound.start) / 4) as u32, count, i as u32, (i % LANES) as u32, across.map_or(3, |a| a as u32), job.occlusion.to_bits(), 0, 0]);
            runs.push((i / LANES, *buffer, bound, count));
            vertices += count;
        }
    }
    lanes.extend(torches);
    let words: Vec<u32> = lanes.iter().map(|v| *v as u32).collect();
    let storage = BufferUsages::STORAGE;
    lights.lanes.grow(4 * words.len() as u64, false, "light's lanes", storage, &device, &queue);
    lights.meshes.grow((runs.len() * APART) as u64, false, "meshes to light", BufferUsages::UNIFORM, &device, &queue);
    lights.scratch.resize(PART * LANES as u64, false, "light spreading", storage, &device, &queue);
    if lights.stages.size == 0 {
        // Every step of every batch a frame may have.
        let batches = A_FRAME.div_ceil(LANES);
        let mut stages = vec![0; batches * STEPS * APART / 4];
        for i in 0..batches * STEPS {
            stages[i * APART / 4] = (i % STEPS) as u32;
            stages[i * APART / 4 + 1] = (i / STEPS * LANES) as u32;
        }
        lights.stages.resize(4 * stages.len() as u64, false, "light's steps", BufferUsages::UNIFORM, &device, &queue);
        queue.write_buffer(lights.stages.get(), 0, &bytes_of(&stages));
    }
    queue.write_buffer(lights.lanes.get(), 0, &bytes_of(&words));
    queue.write_buffer(lights.meshes.get(), 0, &bytes_of(&numbers));

    let (lanes, scratch) = (lights.lanes.get().as_entire_binding(), lights.scratch.get().as_entire_binding());
    let group = device.create_bind_group("light spread", &cache.get_bind_group_layout(&pipelines.spread), &BindGroupEntries::sequential((card.solid.get().as_entire_binding(), lanes.clone(), scratch.clone(), part(lights.stages.get(), 0, 16))));
    let layout = cache.get_bind_group_layout(&pipelines.apply);
    let mut groups = Vec::new();
    for (_, buffer, bound, _) in &runs {
        let place = (buffer.id(), bound.start);
        if groups.iter().all(|(p, _)| *p != place) {
            let entries = BindGroupEntries::with_indices(((1, lanes.clone()), (4, scratch.clone()), (5, part(buffer, bound.start, bound.end - bound.start)), (6, part(lights.meshes.get(), 0, 32))));
            groups.push((place, device.create_bind_group("light apply", &layout, &entries)));
        }
    }
    let diagnostics = context.diagnostic_recorder();
    let diagnostics = diagnostics.as_deref();
    let mut pass = context.command_encoder().begin_compute_pass(&ComputePassDescriptor { label: Some("light"), ..default() });
    let span = diagnostics.pass_span(&mut pass, "light");
    let side = (SIDE / 8) as u32;
    for (batch, of) in jobs.chunks(LANES).enumerate() {
        let n = of.len() as u32;
        let stage = |k: usize| [((batch * STEPS + k) * APART) as u32];
        pass.set_pipeline(gather);
        pass.set_bind_group(0, &group, &stage(0));
        pass.dispatch_workgroups(side, side, n);
        pass.set_pipeline(seed);
        pass.dispatch_workgroups(SIDE as u32 / 32, 1, n);
        pass.set_pipeline(spread);
        for k in 0..STEPS {
            pass.set_bind_group(0, &group, &stage(k));
            pass.dispatch_workgroups(side, side, n);
        }
        pass.set_pipeline(apply);
        for (i, (_, buffer, bound, count)) in runs.iter().enumerate().filter(|(_, r)| r.0 == batch) {
            let group = &groups.iter().find(|(p, _)| *p == (buffer.id(), bound.start)).expect("made above").1;
            pass.set_bind_group(0, group, &[(i * APART) as u32]);
            pass.dispatch_workgroups(count.div_ceil(64), 1, 1);
        }
    }
    span.end(&mut pass);
    drop(pass);
    let took = started.elapsed().as_secs_f64() * 1e6;
    #[cfg(test)]
    lights.passes.push((jobs.len(), vertices, took));
    if crate::dev::exp("relightlog") {
        info!("lit {} chunks ({} before their first frame), {vertices} vertices: {took:.0} us, {} bytes sent; {} KB on the card; {} jobs wait, {} of them new", jobs.len(), jobs.iter().filter(|j| j.0.first).count(), 4 * (words.len() + numbers.len()), lights.video_bytes() / 1024, lights.waiting(), lights.jobs.iter().filter(|j| j.0.first).count());
    }
}
