//! Recording a run, to find hitches and lag spikes afterwards
//! (`scripts/record_report.py` reads it).
//!
//! `ATLAS_RECORD=dir` records the whole run into `dir`; in any run F8 starts
//! a recording into `recordings/<date-time>/` and F8 again stops it. A
//! recording is a folder:
//!
//! - `frames.csv`: one row per frame. The columns of `ATLAS_FRAME_LOG` (frame
//!   time, builds, the streaming work, with `--features profile` the slowest
//!   systems, with `ATLAS_GPU_TIMES` the GPU passes), then the process's
//!   memory, the camera, entity and asset counts, the terrain's sizes and the
//!   work in flight (saves, window moves, edit remeshes), and the keys pressed.
//! - `events.csv`: things that happen once, by the frame they happened in:
//!   window moves, saves and loads, edit remesh batches, keys, state changes.
//! - `hitches.txt`: every frame over `ATLAS_RECORD_HITCH_MS` (33) with what
//!   was in flight and the events of the two seconds before it.
//! - `threads.csv`: every [`THREAD_PERIOD_MS`], each thread's time running
//!   and time waiting runnable for a core (`atlas_perf::os::ThreadSampler`,
//!   on a thread of its own).
//! - `meta.txt`: when, the machine's threads, every `ATLAS_*` setting.
//!
//! The frame rows also carry what Linux says about the frame
//! (`getrusage`: CPU time, context switches, page faults) and the GPU's
//! state from an `nvidia-smi` sidecar (`atlas_perf::gpu`: use, VRAM,
//! temperature, clocks, power, why clocks are held back), as of its last
//! sample (every [`GPU_PERIOD_MS`]).
//!
//! Recording costs a few microseconds a frame (memory is read from
//! `/proc/self/status` every [`MEMORY_EVERY`] frames; threads and the GPU
//! are sampled off the frame). Without recording or a frame log, the
//! streaming stats are dropped each frame, as before.

use std::{
    collections::VecDeque,
    fs::File,
    io::{BufWriter, Write},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering::Relaxed},
        Mutex, OnceLock,
    },
    time::Instant,
};

use bevy::{ecs::entity::Entities, ecs::system::SystemParam, prelude::*};

use atlas_world::{edits::EditStore, regions::ChunkSaves};

use crate::{
    app::AppState,
    dev::config::config,
    persist::Saving,
    render::MainCamera,
    terrain::{stream::TerrainLod, window::WindowMove},
};

/// The columns `ATLAS_FRAME_LOG` has always written (`scripts/fps_bench.py`
/// reads them); a recording's rows start with them.
const FRAME_COLUMNS: &str = "frame,t_s,frame_ms,building,playing,installed,installed_tris,retired,despawned,window_moved,queue,cull_changes,select_ms,install_ms,queue_ms,swap_ms,window_ms,top_systems,gpu_passes";

/// What a recording adds after them.
const RECORD_COLUMNS: &str = "rss_mb,peak_rss_mb,cam_x,cam_y,cam_z,speed,entities,meshes,images,nodes_drawn,nodes_away,triangles_k,hidden_k,cull_us,remeshing,saving,window_moving,edit_bricks,ready_mb,keys,allocs,frees,alloc_mb,heap_mb,os_ms,cpu_ms,sys_ms,vol_cs,invol_cs,minor_faults,major_faults,gpu_util,vram_mb,gpu_c,gpu_mhz,gpu_mem_mhz,gpu_w,gpu_pstate,gpu_reasons,cam_yaw,cam_pitch,held";

/// Threads are sampled this often (`threads.csv`).
const THREAD_PERIOD_MS: u64 = 250;

/// The GPU is sampled this often (its columns repeat the last sample).
const GPU_PERIOD_MS: u32 = 200;

/// Memory is read every this many frames (the value is repeated between).
const MEMORY_EVERY: u64 = 10;

/// A camera move over this many units in one frame is a jump, not flight.
const JUMP: f32 = 100.0;

/// Events kept for a hitch's report: those of the last this many seconds.
const HITCH_CONTEXT_S: f64 = 2.0;

/// `ATLAS_FRAME_LOG`'s file: one line per frame from the start.
#[derive(Resource)]
pub(crate) struct FrameLog {
    out: BufWriter<File>,
}

impl FrameLog {
    pub(crate) fn create(path: &Path) -> Option<Self> {
        let file = File::create(path).map_err(|e| warn!("frame log {}: {e}", path.display())).ok()?;
        let mut out = BufWriter::new(file);
        writeln!(out, "{FRAME_COLUMNS}").ok()?;
        Some(FrameLog { out })
    }
}

/// A recording in progress.
pub(crate) struct Recording {
    pub(crate) dir: PathBuf,
    frames: BufWriter<File>,
    events: BufWriter<File>,
    hitches: BufWriter<File>,
    threads: BufWriter<File>,
    /// The process's resource use at the last frame's end.
    usage: Option<atlas_perf::os::Usage>,
    /// Thread and GPU samplers (stopped when the recording is dropped).
    sampler: Option<atlas_perf::os::ThreadSampler>,
    gpu: Option<atlas_perf::gpu::GpuMonitor>,
    cores: usize,
    /// Event lines (time, line) of the last [`HITCH_CONTEXT_S`] seconds.
    recent: VecDeque<(f64, String)>,
    /// Resident and peak memory, MB, as last read.
    memory: (f32, f32),
    last_eye: Option<Vec3>,
    /// The last frame's delta: the eye read now moved in that frame's
    /// update (this system runs in `First`).
    last_delta: f32,
    /// When the process's resource use was last read. `frame_ms` comes
    /// from the render thread's presents (pipelined rendering), so it
    /// jitters against this main-thread interval; CPU time is per this.
    last_read: std::time::Instant,
    started: Instant,
    rows: u64,
    hitch_count: u64,
    worst_ms: f64,
}

impl Recording {
    /// Starts one in `dir` (made if missing; files in it are replaced).
    pub(crate) fn start(dir: &Path) -> std::io::Result<Self> {
        std::fs::create_dir_all(dir)?;
        let create = |name: &str| File::create(dir.join(name)).map(BufWriter::new);
        let (mut frames, mut events, hitches, mut threads) = (create("frames.csv")?, create("events.csv")?, create("hitches.txt")?, create("threads.csv")?);
        writeln!(frames, "{FRAME_COLUMNS},{RECORD_COLUMNS}")?;
        writeln!(events, "frame,t_s,kind,detail")?;
        writeln!(threads, "t_s,span_ms,tid,name,run_ms,wait_ms,slices")?;
        let sampler = atlas_perf::os::ThreadSampler::start(std::time::Duration::from_millis(THREAD_PERIOD_MS));
        let gpu = atlas_perf::gpu::GpuMonitor::start(GPU_PERIOD_MS);
        let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
        let mut meta = create("meta.txt")?;
        writeln!(meta, "started {} (UTC)", utc_stamp(" ", ":"))?;
        writeln!(meta, "threads {}", std::thread::available_parallelism().map_or(0, |n| n.get()))?;
        writeln!(meta, "features: profile {}, tracy {}, perf {}", cfg!(feature = "profile"), cfg!(feature = "tracy"), cfg!(feature = "perf"))?;
        writeln!(meta, "thread sampler {}, gpu sidecar (nvidia-smi) {}", sampler.is_some(), gpu.is_some())?;
        writeln!(meta, "hitch threshold {} ms", config().record_hitch_ms)?;
        writeln!(meta, "{:#?}", config())?;
        RECORDING.store(true, Relaxed);
        Ok(Recording {
            dir: dir.to_path_buf(),
            frames,
            events,
            hitches,
            threads,
            usage: atlas_perf::os::usage(),
            sampler,
            gpu,
            cores,
            recent: VecDeque::new(),
            memory: memory_mb().unwrap_or_default(),
            last_eye: None,
            last_delta: 0.0,
            last_read: std::time::Instant::now(),
            started: Instant::now(),
            rows: 0,
            hitch_count: 0,
            worst_ms: 0.0,
        })
    }

    /// Flushes everything and says what was recorded.
    fn stop(mut self) -> String {
        RECORDING.store(false, Relaxed);
        let _ = (self.frames.flush(), self.events.flush(), self.hitches.flush(), self.threads.flush());
        format!(
            "recorded {} frames in {:.0?} to {} ({} over {} ms, worst {:.1} ms): scripts/record_report.py {}",
            self.rows,
            self.started.elapsed(),
            self.dir.display(),
            self.hitch_count,
            config().record_hitch_ms,
            self.worst_ms,
            self.dir.display(),
        )
    }
}

/// The recording, if one is on, and the frame count.
#[derive(Resource, Default)]
pub(crate) struct Recorder {
    pub(crate) on: Option<Recording>,
    frame: u64,
    state: Option<AppState>,
    /// The allocation counters at the last frame's end (`perf` builds).
    alloc: atlas_perf::alloc::Counts,
}

impl Recorder {
    /// `ATLAS_RECORD`'s recording, from the start.
    pub(crate) fn from_config() -> Self {
        let on = config().record.as_deref().and_then(|dir| match Recording::start(dir) {
            Ok(r) => {
                info!("recording to {}", dir.display());
                Some(r)
            }
            Err(e) => {
                warn!("not recording to {}: {e}", dir.display());
                None
            }
        });
        Recorder { on, ..default() }
    }
}

/// Whether a recording is on: [`event`] costs nothing otherwise.
static RECORDING: AtomicBool = AtomicBool::new(false);
/// Events since the frame was last written: (seconds since start-up, kind,
/// detail).
static EVENTS: Mutex<Vec<(f64, &'static str, String)>> = Mutex::new(Vec::new());
/// The clock events are timed by: [`Time<Real>`]'s first update (its
/// `elapsed` counts from there, not from start-up), so they line up with
/// the frames' `t_s`.
static STARTUP: OnceLock<Instant> = OnceLock::new();

/// Records a one-off event (`kind`: a short word; `detail` built only while
/// recording, or with Tracy connected, which shows it as a message on the
/// timeline). Call from the main thread's systems: it is filed under the
/// frame it happens in.
pub(crate) fn event(kind: &'static str, detail: impl FnOnce() -> String) {
    let recording = RECORDING.load(Relaxed);
    #[cfg(feature = "tracy")]
    let tracy = tracy_client::Client::running();
    #[cfg(not(feature = "tracy"))]
    let tracy: Option<()> = None;
    if !recording && tracy.is_none() {
        return;
    }
    let detail = detail();
    #[cfg(feature = "tracy")]
    if let Some(client) = &tracy {
        client.message(&format!("{kind}: {detail}"), 0);
    }
    if recording {
        let t = STARTUP.get().map_or(0.0, |s| s.elapsed().as_secs_f64());
        EVENTS.lock().unwrap().push((t, kind, detail));
    }
}

/// With `--features tracy`, the frame's counters as Tracy plots (beside the
/// timeline): streaming work, memory (read every [`MEMORY_EVERY`] frames),
/// entities, with `perf` the heap and allocations.
#[cfg(feature = "tracy")]
fn tracy_plots(frame: u64, stats: &crate::terrain::stream::StreamStats, w: &FrameState, alloc: Option<atlas_perf::alloc::Counts>) {
    let Some(client) = tracy_client::Client::running() else { return };
    use tracy_client::plot_name;
    let building = w.lod.as_ref().map_or(0, |l| l.building());
    client.plot(plot_name!("builds in flight"), building as f64);
    client.plot(plot_name!("builds queued"), stats.queue as f64);
    client.plot(plot_name!("installed k triangles"), stats.installed_triangles as f64 / 1000.0);
    client.plot(plot_name!("despawned"), stats.despawned as f64);
    client.plot(plot_name!("entities"), w.entities.count_spawned() as f64);
    client.plot(plot_name!("edit remesh"), w.lod.as_ref().is_some_and(|l| l.remeshing()) as u8 as f64);
    client.plot(plot_name!("window moving"), w.moving.0.is_some() as u8 as f64);
    if frame.is_multiple_of(MEMORY_EVERY) {
        if let Some((rss, _)) = memory_mb() {
            client.plot(plot_name!("resident MB"), rss as f64);
        }
    }
    if let Some(a) = alloc {
        client.plot(plot_name!("allocations"), a.allocs as f64);
        client.plot(plot_name!("allocated MB"), a.allocated as f64 / (1 << 20) as f64);
        client.plot(plot_name!("heap MB"), atlas_perf::alloc::counts().live as f64 / (1 << 20) as f64);
    }
}

/// The world as a frame left it, for the row.
#[derive(SystemParam)]
pub(crate) struct FrameState<'w, 's> {
    lod: Option<ResMut<'w, TerrainLod>>,
    culling: ResMut<'w, crate::visibility::Culling>,
    state: Res<'w, State<AppState>>,
    diagnostics: Res<'w, bevy::diagnostic::DiagnosticsStore>,
    camera: Query<'w, 's, &'static GlobalTransform, MainCamera>,
    entities: &'w Entities,
    meshes: Res<'w, Assets<Mesh>>,
    images: Res<'w, Assets<Image>>,
    edits: Option<Res<'w, EditStore>>,
    chunk_saves: Option<Res<'w, ChunkSaves>>,
    saving: Res<'w, Saving>,
    moving: Res<'w, WindowMove>,
    keys: Res<'w, ButtonInput<KeyCode>>,
    mouse: Res<'w, ButtonInput<MouseButton>>,
}

/// Writes the frame that just ended, at the start of the next (`First`,
/// after the clock), to the frame log and the recording: its real duration
/// (not `Time`'s, which caps at 250 ms), the builds in flight, whether the
/// world was playing, the streaming work it did
/// ([`StreamStats`](crate::terrain::stream::StreamStats), taken), with
/// `--features profile` its slowest systems; a recording adds the rest.
pub(crate) fn record_frames(time: Res<Time<Real>>, mut recorder: ResMut<Recorder>, log: Option<ResMut<FrameLog>>, mut w: FrameState) {
    STARTUP.get_or_init(|| time.first_update().unwrap_or_else(|| time.startup()));
    recorder.frame += 1;
    let mut stats = w.lod.as_mut().map(|l| std::mem::take(&mut l.stats)).unwrap_or_default();
    stats.cull_changes = std::mem::take(&mut w.culling.changes);
    // This frame's allocations (`perf` builds count them).
    let alloc = cfg!(feature = "perf").then(|| {
        let now = atlas_perf::alloc::counts();
        now.since(std::mem::replace(&mut recorder.alloc, now))
    });
    #[cfg(feature = "tracy")]
    tracy_plots(recorder.frame, &stats, &w, alloc);
    if log.is_none() && recorder.on.is_none() {
        return;
    }
    // Frame 1 is start-up's.
    if recorder.frame == 1 {
        return;
    }
    let frame = recorder.frame - 1;
    let t_s = time.elapsed_secs_f64() - time.delta_secs_f64();
    let frame_ms = time.delta_secs_f64() * 1000.0;
    let building = w.lod.as_ref().map_or(0, |l| l.building());
    let state = *w.state.get();
    #[cfg(feature = "profile")]
    let top = crate::dev::profile::last_top();
    #[cfg(not(feature = "profile"))]
    let top = String::new();
    // With ATLAS_GPU_TIMES: the slowest render passes' latest GPU times
    // (they arrive a few frames late).
    let mut passes: Vec<(&str, f64)> = w
        .diagnostics
        .iter()
        .filter(|d| d.path().as_str().starts_with("render/") && d.path().as_str().ends_with("elapsed_gpu"))
        .filter_map(|d| Some((d.path().as_str().trim_start_matches("render/").trim_end_matches("/elapsed_gpu"), d.value()?)))
        .collect();
    passes.sort_by(|a, b| b.1.total_cmp(&a.1));
    let total: f64 = passes.iter().map(|p| p.1).sum();
    let gpu = if passes.is_empty() { String::new() } else { format!("{total:.2} total; ") + &passes.iter().take(4).map(|(p, v)| format!("{v:.2} {p}")).collect::<Vec<_>>().join("; ") };
    let s = stats;
    let line = format!(
        "{frame},{t_s:.4},{frame_ms:.3},{building},{},{},{},{},{},{},{},{},{:.3},{:.3},{:.3},{:.3},{:.3},\"{top}\",\"{gpu}\"",
        (state == AppState::Playing) as u8,
        s.installed,
        s.installed_triangles,
        s.retired,
        s.despawned,
        s.window_moved as u8,
        s.queue,
        s.cull_changes,
        s.select_ms,
        s.install_ms,
        s.queue_ms,
        s.swap_ms,
        s.window_ms,
    );
    if let Some(mut log) = log {
        let _ = writeln!(log.out, "{line}");
        if frame.is_multiple_of(60) {
            let _ = log.out.flush();
        }
    }
    let previous = recorder.state.replace(state);
    let Some(rec) = recorder.on.as_mut() else { return };

    // The frame's events, and the keys pressed in it.
    let mut keys: Vec<String> = w.keys.get_just_pressed().map(|k| format!("{k:?}").trim_start_matches("Key").to_string()).collect();
    keys.extend(w.mouse.get_just_pressed().map(|b| format!("Mouse{b:?}")));
    keys.sort();
    let mut events = std::mem::take(&mut *EVENTS.lock().unwrap());
    // The camera's speed; a jump (a load, a scripted view) is an event, not
    // a speed.
    let eye = w.camera.single().map(|t| t.translation()).ok();
    // Where the camera looks, and the keys that act while held: what a
    // replay needs (`dev/replay.rs`).
    let (yaw, pitch) = w.camera.single().map_or((f32::NAN, f32::NAN), |t| {
        let (yaw, pitch, _) = t.rotation().to_euler(EulerRot::YXZ);
        (yaw, pitch)
    });
    let held: Vec<&str> = [(KeyCode::KeyE, "E"), (KeyCode::KeyR, "R")].into_iter().filter(|(k, _)| w.keys.pressed(*k)).map(|(_, n)| n).collect();
    let speed = match (eye, rec.last_eye) {
        (Some(a), Some(b)) if a.distance(b) > JUMP => {
            events.push((t_s, "camera", format!("jumped {:.0} units to {:.0} {:.0} {:.0}", a.distance(b), a.x, a.y, a.z)));
            0.0
        }
        (Some(a), Some(b)) if rec.last_delta > 0.0 => a.distance(b) / rec.last_delta,
        _ => 0.0,
    };
    rec.last_eye = eye;
    rec.last_delta = time.delta_secs();
    if previous.is_some_and(|p| p != state) {
        events.push((t_s, "state", format!("{state:?}")));
        // Tracy too: `scripts/tracy_report.py` starts counting from it.
        #[cfg(feature = "tracy")]
        if let Some(client) = tracy_client::Client::running() {
            client.message(&format!("state: {state:?}"), 0);
        }
    }
    if !keys.is_empty() {
        events.push((t_s, "keys", keys.join(" ")));
    }
    for (t, kind, detail) in events {
        let detail = detail.replace('"', "'");
        let _ = writeln!(rec.events, "{frame},{t:.4},{kind},\"{detail}\"");
        rec.recent.push_back((t, format!("{t:9.3} s  frame {frame:>6}  {kind}: {detail}")));
    }
    while rec.recent.front().is_some_and(|(t, _)| *t < t_s - HITCH_CONTEXT_S) {
        rec.recent.pop_front();
    }

    if frame.is_multiple_of(MEMORY_EVERY) {
        rec.memory = memory_mb().unwrap_or(rec.memory);
    }
    // What Linux says about the frame, and the GPU's last sample.
    let now = atlas_perf::os::usage();
    let os = now.zip(rec.usage).map(|(a, b)| a.since(b));
    rec.usage = now.or(rec.usage);
    let read_at = std::time::Instant::now();
    let os_ms = read_at.duration_since(rec.last_read).as_secs_f64() * 1000.0;
    rec.last_read = read_at;
    let gs = rec.gpu.as_ref().and_then(|g| g.latest());
    // Thread samples finished since the last frame.
    if let (Some(sampler), Some(startup)) = (rec.sampler.as_ref(), STARTUP.get()) {
        for sample in sampler.take() {
            let at = sample.at.saturating_duration_since(*startup).as_secs_f64();
            for t in &sample.threads {
                let _ = writeln!(rec.threads, "{at:.4},{:.1},{},\"{}\",{:.3},{:.3},{}", sample.span.as_secs_f64() * 1000.0, t.tid, t.name, t.run_ms, t.wait_ms, t.slices);
            }
        }
    }
    let os_columns = os.map_or(",,,,,,".into(), |u| {
        format!("{os_ms:.3},{:.3},{:.3},{},{},{},{}", (u.user_us + u.system_us) as f64 / 1000.0, u.system_us as f64 / 1000.0, u.voluntary, u.involuntary, u.minor_faults, u.major_faults)
    });
    let gpu_columns = gs.map_or(",,,,,,,".into(), |g| {
        format!("{},{},{},{},{},{},{},{:#x}", g.util, g.vram_mb, g.temp_c, g.sm_mhz, g.mem_mhz, g.power_w, g.pstate, g.reasons)
    });
    let eye = eye.unwrap_or(Vec3::NAN);
    let (drawn, away) = w.lod.as_ref().map_or((0, 0), |l| (l.counts().0, l.beyond_count()));
    let cull = w.culling.stats;
    let remeshing = w.lod.as_ref().is_some_and(|l| l.remeshing());
    let bricks = w.edits.as_ref().map_or(0, |e| e.brick_count());
    let ready_mb = w.chunk_saves.as_ref().map_or(0.0, |c| c.ready_bytes() as f32 / (1 << 20) as f32);
    let _ = writeln!(
        rec.frames,
        "{line},{:.1},{:.1},{:.2},{:.2},{:.2},{speed:.2},{},{},{},{drawn},{away},{},{},{},{},{},{},{bricks},{ready_mb:.1},\"{}\",{},{os_columns},{gpu_columns},{yaw:.4},{pitch:.4},\"{}\"",
        rec.memory.0,
        rec.memory.1,
        eye.x,
        eye.y,
        eye.z,
        w.entities.count_spawned(),
        w.meshes.len(),
        w.images.len(),
        cull.triangles / 1000,
        cull.hidden_triangles / 1000,
        cull.micros,
        remeshing as u8,
        w.saving.0.is_some() as u8,
        w.moving.0.is_some() as u8,
        keys.join(" "),
        alloc.map_or(",,,".into(), |a| format!(
            "{},{},{:.2},{:.1}",
            a.allocs,
            a.frees,
            a.allocated as f64 / (1 << 20) as f64,
            atlas_perf::alloc::counts().live as f64 / (1 << 20) as f64
        )),
        held.join(" "),
    );
    rec.rows += 1;
    rec.worst_ms = rec.worst_ms.max(frame_ms);

    // A hitch: what was going on, and what happened just before.
    if frame_ms > config().record_hitch_ms as f64 && state == AppState::Playing {
        rec.hitch_count += 1;
        let h = &mut rec.hitches;
        let _ = writeln!(h, "frame {frame} at {t_s:.3} s: {frame_ms:.1} ms");
        let _ = writeln!(
            h,
            "  streaming: {building} building, {} queued, {} installed ({} k triangles; {:.2} ms), {} retired, {} despawned; select {:.2} ms, queue {:.2} ms, swap {:.2} ms",
            s.queue,
            s.installed,
            s.installed_triangles / 1000,
            s.install_ms,
            s.retired,
            s.despawned,
            s.select_ms,
            s.queue_ms,
            s.swap_ms,
        );
        let _ = writeln!(
            h,
            "  in flight: window move {} (swapped this frame: {}, {:.2} ms), edit remesh {}, save {}; culling changed {} parts",
            w.moving.0.is_some(),
            s.window_moved,
            s.window_ms,
            remeshing,
            w.saving.0.is_some(),
            s.cull_changes,
        );
        if let Some(a) = alloc {
            let _ = writeln!(h, "  allocations: {} ({:.1} MB), {} frees", a.allocs, a.allocated as f64 / (1 << 20) as f64, a.frees);
        }
        if let Some(u) = os {
            let cpu = (u.user_us + u.system_us) as f64 / 1000.0;
            let _ = writeln!(
                h,
                "  cpu: {cpu:.1} ms over the {os_ms:.1} ms since the last frame's read ({:.1} of {} cores; {:.1} ms system), switches {} involuntary / {} voluntary, faults {} minor / {} major",
                cpu / os_ms.max(0.001),
                rec.cores,
                u.system_us as f64 / 1000.0,
                u.involuntary,
                u.voluntary,
                u.minor_faults,
                u.major_faults,
            );
        }
        if let Some(g) = gs {
            let held = atlas_perf::gpu::reason_names(g.reasons);
            let _ = writeln!(
                h,
                "  gpu (last sample, {:.0} ms old): {}% busy, {} MHz (memory {}), {} °C, {} W, P{}, VRAM {} MB{}",
                g.at.elapsed().as_secs_f64() * 1000.0,
                g.util,
                g.sm_mhz,
                g.mem_mhz,
                g.temp_c,
                g.power_w,
                g.pstate,
                g.vram_mb,
                if held.is_empty() { String::new() } else { format!(", clocks held back by: {}", held.join(", ")) },
            );
        }
        let _ = writeln!(h, "  memory {:.0} MB (peak {:.0}); camera at {:.0} {:.0} {:.0}, {speed:.0} u/s", rec.memory.0, rec.memory.1, eye.x, eye.y, eye.z);
        if top.is_empty() {
            let _ = writeln!(h, "  systems: run with --features profile to name them");
        } else {
            let _ = writeln!(h, "  systems: {top}");
        }
        if !gpu.is_empty() {
            let _ = writeln!(h, "  gpu: {gpu}");
        }
        if rec.recent.is_empty() {
            let _ = writeln!(h, "  no events in the {HITCH_CONTEXT_S} s before");
        } else {
            let _ = writeln!(h, "  events in the {HITCH_CONTEXT_S} s before:");
            for (_, e) in &rec.recent {
                let _ = writeln!(h, "    {e}");
            }
        }
        let _ = writeln!(h);
    }
    if frame.is_multiple_of(60) {
        let _ = (rec.frames.flush(), rec.events.flush(), rec.hitches.flush(), rec.threads.flush());
    }
}

/// F8: starts a recording into `recordings/<date-time>/`, or stops the one
/// on.
pub(crate) fn toggle_recording(keys: Res<ButtonInput<KeyCode>>, mut recorder: ResMut<Recorder>, mut status: ResMut<crate::persist::SaveStatus>, time: Res<Time>) {
    if !keys.just_pressed(KeyCode::F8) {
        return;
    }
    status.message = match recorder.on.take() {
        Some(rec) => rec.stop(),
        None => {
            let dir = PathBuf::from("recordings").join(utc_stamp("_", "-"));
            match Recording::start(&dir) {
                Ok(rec) => {
                    recorder.on = Some(rec);
                    format!("recording to {} (F8 stops)", dir.display())
                }
                Err(e) => format!("could not record to {}: {e}", dir.display()),
            }
        }
    };
    status.shown_until = time.elapsed_secs() + 6.0;
    info!("{}", status.message);
}

/// Ends the recording on the way out, so its files are complete.
pub(crate) fn stop_on_exit(mut exits: MessageReader<AppExit>, mut recorder: ResMut<Recorder>) {
    if exits.read().next().is_none() {
        return;
    }
    if let Some(rec) = recorder.on.take() {
        info!("{}", rec.stop());
    }
}

/// Resident and peak resident memory of the process, MB (Linux only).
fn memory_mb() -> Option<(f32, f32)> {
    atlas_perf::os::memory()
}

/// The current UTC date and time, `2026-12-12{between}14{colon}03{colon}09`.
fn utc_stamp(between: &str, colon: &str) -> String {
    utc(std::time::SystemTime::now(), between, colon)
}

/// A UTC date and time, written as `utc_stamp` does.
pub(crate) fn utc(at: std::time::SystemTime, between: &str, colon: &str) -> String {
    let secs = at.duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let (y, m, d) = civil_from_days((secs / 86_400) as i64);
    let s = secs % 86_400;
    format!("{y:04}-{m:02}-{d:02}{between}{:02}{colon}{:02}{colon}{:02}", s / 3600, s / 60 % 60, s % 60)
}

/// Days since 1970-01-01 to (year, month, day) (Howard Hinnant's algorithm).
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + (m <= 2) as i64, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_come_out_right() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(20_434), (2025, 12, 12));
        assert_eq!(civil_from_days(11_016), (2000, 2, 29));
    }

    #[test]
    fn a_recording_writes_its_files() {
        let dir = std::env::temp_dir().join(format!("atlas-record-test-{}", std::process::id()));
        let rec = Recording::start(&dir).unwrap();
        event("test", || "one".into());
        assert_eq!(EVENTS.lock().unwrap().len(), 1, "events are kept while recording");
        rec.stop();
        EVENTS.lock().unwrap().clear();
        event("test", || unreachable!("not built when not recording"));
        let frames = std::fs::read_to_string(dir.join("frames.csv")).unwrap();
        assert!(frames.starts_with(FRAME_COLUMNS), "the frame log's columns come first");
        assert_eq!(frames.trim().split(',').count(), FRAME_COLUMNS.split(',').count() + RECORD_COLUMNS.split(',').count());
        for f in ["events.csv", "hitches.txt", "meta.txt", "threads.csv"] {
            assert!(dir.join(f).exists(), "{f}");
        }
        let _ = std::fs::remove_dir_all(dir);
    }
}
