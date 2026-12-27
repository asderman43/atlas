//! Saving and loading: four slots, chunk regions, F5/F6/F9, save on exit.
//!
//! `files.rs`: where a world is on disk. `old.rs`: saves from before `data/`.
//! `start.rs`: what start-up loads, and the slots that must not be saved to.

mod files;
mod old;
mod start;
pub(crate) use files::WorldFiles;
pub(crate) use start::{load_at_start, HeldSlots};

use crate::play::cursor::FarPatch;
use crate::terrain::window::PendingMove;
use crate::terrain::window::WORLD_CHUNKS;
use crate::terrain::window::WindowMove;
use crate::terrain::window::build_window;
use crate::render::MainCamera;

use bevy::prelude::*;
use bevy::tasks::AsyncComputeTaskPool;

use atlas_world::{edits::EditStore, lod::{NodeKey, Window as LodWindow}, regions::{encode_jobs, ChunkJob, ChunkSaves, ChunkSource}, save::{Loaded, SaveGame}, terrain::Terrain};
use crate::{render::light::torches::Torches, play::camera::NoclipCamera, terrain::stream::TerrainLod};

/// Save slots: F6 picks one, F5 saves to it, F9 loads it.
pub(crate) const SLOTS: u8 = 4;

/// The time of day written into saves (format v14 still carries one): the
/// mid-morning the day cycle started at, before it was removed.
const SAVED_TIME: f32 = 0.12;

/// The save slot F5 and F9 use, 1 to [`SLOTS`].
#[derive(Resource)]
pub(crate) struct SaveSlot(pub(crate) u8);

impl Default for SaveSlot {
    fn default() -> Self {
        SaveSlot(1)
    }
}

/// Where slot `slot` is saved: `--save` (default `data/saves/world`) for slot
/// 1, the same name with `-2`, `-3`, ... for the others. Start-up loads slot 1.
pub(crate) fn world_files(slot: u8) -> WorldFiles {
    let config = crate::dev::config::config();
    WorldFiles::slot(&config.save.clone().unwrap_or_else(|| config.data.join("saves").join("world")), slot)
}

/// `--fresh` neither loads nor autosaves, and neither do scripted
/// runs (screenshots) unless `--save` names a file: they see the
/// generated world.
pub(crate) fn saves_enabled() -> bool {
    !scripted_without_save() && !crate::dev::config::config().fresh
}

/// A screenshot or replay with no `--save`: its slots are the user's
/// real files, so F5/F9 there (scripted presses) must not touch them.
pub(crate) fn scripted_without_save() -> bool {
    let config = crate::dev::config::config();
    (config.scripted() || config.replay.is_some()) && config.save.is_none()
}

/// The last save's outcome, shown in the HUD for a few seconds.
#[derive(Resource, Default)]
pub(crate) struct SaveStatus {
    pub(crate) message: String,
    pub(crate) shown_until: f32,
}

/// Everything a save reads.
#[derive(bevy::ecs::system::SystemParam)]
pub(crate) struct SaveSources<'w, 's> {
    pub(crate) lod: Res<'w, TerrainLod>,
    pub(crate) terrain: Res<'w, Terrain>,
    pub(crate) edits: ResMut<'w, EditStore>,
    pub(crate) chunk_saves: ResMut<'w, ChunkSaves>,
    pub(crate) torches: Res<'w, Torches>,
    pub(crate) moving: Res<'w, WindowMove>,
    pub(crate) held: Res<'w, HeldSlots>,
    pub(crate) camera: Query<'w, 's, &'static Transform, MainCamera>,
}

impl SaveSources<'_, '_> {
    /// F9's world is still coming in: the window holds the old one's terrain
    /// yet, which must not be saved as the new one's. Nothing can have been
    /// changed since, so there is nothing to save.
    fn loading(&self) -> bool {
        self.moving.0.as_ref().is_some_and(|m| m.load)
    }

    /// Why `slot` must not be saved to: what is there would be lost.
    fn held(&self, slot: u8) -> Option<String> {
        let files = world_files(slot);
        self.held.0[slot as usize - 1].clone().or_else(|| files.known().err()).or_else(|| start::other_seed(&files, self.lod.gen.seed))
    }
}

/// A save being written on a thread of its own: the chunks it writes
/// were copied (or compressed already) when it began, so the game plays
/// on meanwhile. One at a time.
pub(crate) struct SaveTask {
    handle: std::thread::JoinHandle<Result<usize, String>>,
    index: usize,
    list: Vec<IVec3>,
    wipe: bool,
    files: WorldFiles,
    started: std::time::Instant,
    /// Copying and handing it over, on the frame.
    frame_ms: f32,
}

/// The save in flight, if any.
#[derive(Resource, Default)]
pub(crate) struct Saving(pub(crate) Option<SaveTask>);

/// Threads a save compresses on while playing: the node builds and the
/// frame keep the rest.
const SAVE_THREADS: usize = 2;

/// Begins saving to `slot`: on the frame, what the save needs is taken (the
/// window's changed chunks copied, chunks compressed ahead or as loaded
/// taken as they are); compressing and writing the files run on
/// `threads` threads of their own.
pub(crate) fn start_save(w: &mut SaveSources, slot: u8, threads: usize) -> SaveTask {
    let started = std::time::Instant::now();
    let files = world_files(slot);
    let camera = w.camera.single().map_or((Vec3::ZERO, Vec3::ZERO), |t| (t.translation, t.translation + *t.forward() * 10.0));
    let save = SaveGame::capture(&w.lod.gen, WORLD_CHUNKS, w.lod.window.origin, camera, &w.lod.felled, &w.torches.0, SAVED_TIME);
    // The chunks: those changed since this slot last had them, or all of
    // them (every one the window has held, every one edited) for a slot
    // this session hasn't saved or loaded.
    let changed = w.edits.take_changed();
    w.chunk_saves.edited(changed);
    let index = slot as usize - 1;
    let (list, wipe) = w.chunk_saves.to_write(index, w.edits.chunks());
    // A loaded chunk with no edits this session is written back as it was
    // loaded, one compressed ahead (as the window left it) as that; the
    // rest are the window's samples or, outside it, the saved chunk or
    // generator with this session's edits over it.
    let session = w.edits.chunks();
    let (window, edits) = (w.lod.window, &*w.edits);
    let jobs: Vec<ChunkJob> = list
        .iter()
        .map(|&c| {
            let edited = session.contains(&c) || edits.saved().edited(c);
            let key = NodeKey { level: 0, index: c };
            let source = match edits.saved().get(c).filter(|_| !session.contains(&c)) {
                Some(blob) => ChunkSource::Blob(blob.clone()),
                None => match w.chunk_saves.ready(c, edits) {
                    Some(blob) => ChunkSource::Blob(blob),
                    None if window.owns(key) => ChunkSource::Window(window.local(key)),
                    None => ChunkSource::Generate,
                },
            };
            ChunkJob { chunk: c, source, edited }
        })
        .collect();
    // The window shares its samples until it is next edited.
    let (gen, edits, terrain) = (w.lod.gen.clone(), w.edits.clone(), w.terrain.clone());
    let to = files.clone();
    let handle = std::thread::Builder::new()
        .name("save".into())
        .spawn(move || {
            let blobs = {
                crate::dev::span!("save: compress");
                encode_jobs(&gen, &edits, Some(&terrain), jobs, threads)
            };
            let bytes = blobs.iter().map(|(_, b)| b.bytes.len()).sum();
            crate::dev::span!("save: write");
            to.chunks().write(blobs, wipe)?;
            save.write(&to.state())?;
            // The world is saved by now, whatever becomes of what it says of itself.
            if let Err(e) = to.describe(save.seed, &crate::dev::record::utc(std::time::SystemTime::now(), " ", ":")) {
                warn!("{e}");
            }
            Ok(bytes)
        })
        .expect("starting the save thread");
    let frame_ms = started.elapsed().as_secs_f32() * 1000.0;
    crate::dev::record::event("save", || format!("slot {slot}: {} chunks started, {frame_ms:.2} ms on the frame", list.len()));
    SaveTask { handle, index, list, wipe, files, started, frame_ms }
}

/// Waits for a save to end (at once if it has) and notes what the slot now
/// holds.
pub(crate) fn finish_save(task: SaveTask, chunk_saves: &mut ChunkSaves) -> String {
    let SaveTask { handle, index, list, wipe, files, started, frame_ms } = task;
    let bytes = match handle.join() {
        Ok(Ok(bytes)) => bytes,
        Ok(Err(e)) => return format!("save failed: {e}"),
        Err(_) => return "save failed: the save thread panicked".into(),
    };
    let synced = chunk_saves.synced[index].get_or_insert_with(Default::default);
    if wipe {
        synced.clear();
    }
    synced.extend(list.iter().copied());
    chunk_saves.written(&list);
    crate::dev::record::event("save", || format!("ended: {} chunks, {} KB in {:.0?}", list.len(), bytes / 1024, started.elapsed()));
    format!(
        "saved {} ({} chunks written, {} KB, in {:.0?}; {frame_ms:.1} ms of it on the frame)",
        files.path().display(),
        list.len(),
        bytes / 1024,
        started.elapsed()
    )
}

/// Saves to `slot` and waits for it, on every core (leaving the game).
pub(crate) fn save_world(w: &mut SaveSources, slot: u8) -> String {
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
    let task = start_save(w, slot, threads);
    finish_save(task, &mut w.chunk_saves)
}

/// Notes a save that has ended.
pub(crate) fn finish_saves(time: Res<Time>, mut saving: ResMut<Saving>, mut chunk_saves: ResMut<ChunkSaves>, mut status: ResMut<SaveStatus>) {
    if !saving.0.as_ref().is_some_and(|t| t.handle.is_finished()) {
        return;
    }
    let task = saving.0.take().expect("checked");
    status.message = finish_save(task, &mut chunk_saves);
    status.shown_until = time.elapsed_secs() + 4.0;
    info!("{}", status.message);
}

/// Every chunk the window holds is one the save keeps (`regions/saves.rs`): not
/// while a load comes in, when it is still the old world's.
pub(crate) fn track_visited(lod: Res<TerrainLod>, moving: Res<WindowMove>, mut saves: ResMut<ChunkSaves>) {
    if moving.0.as_ref().is_some_and(|m| m.load) {
        return;
    }
    let w = lod.window;
    for z in 0..w.chunks.z as i32 {
        for y in 0..w.chunks.y as i32 {
            for x in 0..w.chunks.x as i32 {
                saves.visited.insert(w.origin + IVec3::new(x, y, z));
            }
        }
    }
}

/// F5: save to the slot now. F6: the next slot.
pub(crate) fn save_on_key(
    keys: Res<ButtonInput<KeyCode>>,
    time: Res<Time>,
    mut sources: SaveSources,
    mut slot: ResMut<SaveSlot>,
    mut status: ResMut<SaveStatus>,
    mut saving: ResMut<Saving>,
) {
    if keys.just_pressed(KeyCode::F5) && scripted_without_save() {
        status.message = "not saving: a scripted run without --save".into();
        status.shown_until = time.elapsed_secs() + 4.0;
    } else if keys.just_pressed(KeyCode::F5) && sources.loading() {
        status.message = "not saving: still loading".into();
    } else if let Some(why) = keys.just_pressed(KeyCode::F5).then(|| sources.held(slot.0)).flatten() {
        status.message = format!("not saving to slot {}: {why}", slot.0);
    } else if keys.just_pressed(KeyCode::F5) {
        // One save at a time: a second F5 waits for the first.
        if let Some(task) = saving.0.take() {
            info!("{}", finish_save(task, &mut sources.chunk_saves));
        }
        let task = start_save(&mut sources, slot.0, SAVE_THREADS);
        status.message = format!("saving {}...", task.files.path().display());
        saving.0 = Some(task);
    } else if keys.just_pressed(KeyCode::F6) {
        slot.0 = slot.0 % SLOTS + 1;
        let files = world_files(slot.0);
        let state = match start::other_seed(&files, sources.lod.gen.seed) {
            Some(other) => other,
            None if files.state().exists() => "F9 loads it".into(),
            None => "empty".into(),
        };
        status.message = format!("slot {}: {} ({state})", slot.0, files.path().display());
    } else {
        return;
    }
    info!("{}", status.message);
    status.shown_until = time.elapsed_secs() + 4.0;
}

/// Saves to the slot on the way out, unless scripted.
pub(crate) fn save_on_exit(mut exits: MessageReader<AppExit>, mut sources: SaveSources, slot: Res<SaveSlot>, mut saving: ResMut<Saving>) {
    if exits.read().next().is_none() {
        return;
    }
    // An F5 save still writing finishes first.
    if let Some(task) = saving.0.take() {
        info!("{}", finish_save(task, &mut sources.chunk_saves));
    }
    if saves_enabled() && !sources.loading() {
        match sources.held(slot.0) {
            Some(why) => warn!("not saved to slot {}: {why}", slot.0),
            None => info!("{}", save_world(&mut sources, slot.0)),
        }
    }
}

/// What F9 resets besides the window.
#[derive(bevy::ecs::system::SystemParam)]
pub(crate) struct LoadTargets<'w, 's> {
    pub(crate) edits: ResMut<'w, EditStore>,
    pub(crate) chunk_saves: ResMut<'w, ChunkSaves>,
    pub(crate) patch: ResMut<'w, FarPatch>,
    pub(crate) pending: ResMut<'w, WindowMove>,
    pub(crate) held: ResMut<'w, HeldSlots>,
    pub(crate) torches: ResMut<'w, Torches>,
    pub(crate) camera: Query<'w, 's, (&'static mut Transform, Option<&'static mut NoclipCamera>), MainCamera>,
}

/// F9: loads the slot. The edits are replaced at once; the window is
/// rebuilt at the save's origin in the background, as a move is, and every
/// terrain node then rebuilds in the background over the loaded edits.
pub(crate) fn load_on_key(
    keys: Res<ButtonInput<KeyCode>>,
    time: Res<Time>,
    slot: Res<SaveSlot>,
    mut lod: ResMut<TerrainLod>,
    mut status: ResMut<SaveStatus>,
    mut saving: ResMut<Saving>,
    mut to: LoadTargets,
) {
    if !keys.just_pressed(KeyCode::F9) || scripted_without_save() {
        return;
    }
    // A save still writing finishes before its files are read.
    if let Some(task) = saving.0.take() {
        info!("{}", finish_save(task, &mut to.chunk_saves));
    }
    status.shown_until = time.elapsed_secs() + 4.0;
    let files = world_files(slot.0);
    let (save, Loaded { edits, chunks, felled, torches, upgraded }) = match start::read(&files, &lod.gen) {
        Ok(l) => l,
        Err(e) => {
            // What is there may be whole and only unknown to this game: no save goes over it.
            if files.any() {
                to.held.0[slot.0 as usize - 1] = Some(format!("the world there would not load: {e}"));
            }
            status.message = format!("not loaded: {e}");
            warn!("{}", status.message);
            return;
        }
    };
    // What is there is the world in memory now: saving to it loses nothing.
    to.held.0[slot.0 as usize - 1] = None;
    *to.edits = edits;
    lod.begin_load();
    // Every node rebuilds once the window is in (`rebuild_all`).
    lod.felled = felled;
    *to.torches = Torches(torches);
    // The world in memory is this slot's now: the others no longer hold it.
    let n = chunks.len();
    for s in to.chunk_saves.synced.iter_mut() {
        *s = None;
    }
    if !upgraded {
        to.chunk_saves.synced[slot.0 as usize - 1] = Some(chunks.clone());
    }
    to.chunk_saves.visited = chunks;
    to.chunk_saves.new_world();
    to.patch.0 = None;
    to.patch.1 = None;
    let window = LodWindow { chunks: WORLD_CHUNKS, origin: save.origin };
    let (gen, edits) = (lod.gen.clone(), to.edits.clone());
    let task = AsyncComputeTaskPool::get().spawn(async move { build_window(&gen, &edits, window.origin, None) });
    to.pending.0 = Some(PendingMove { window, task, edited: Vec::new(), load: true });
    if let Ok((mut transform, noclip)) = to.camera.single_mut() {
        let (eye, focus) = save.camera;
        *transform = Transform::from_translation(eye).looking_at(focus, Vec3::Y);
        if let Some(mut noclip) = noclip {
            let speed = noclip.speed;
            *noclip = NoclipCamera { speed, ..NoclipCamera::from_transform(&transform) };
        }
    }
    status.message = format!("loaded {} ({n} chunks)", files.path().display());
    crate::dev::record::event("load", || format!("slot {}: {n} chunks", slot.0));
    info!("{}", status.message);
}

/// A fresh folder for a test's files.
#[cfg(test)]
fn test_dir(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("atlas-persist-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}
