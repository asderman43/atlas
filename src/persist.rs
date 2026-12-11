//! Saving and loading: four slots, chunk regions, F5/F6/F9, save on exit.

use crate::play::cursor::FarPatch;
use crate::terrain::window::PendingMove;
use crate::terrain::window::WORLD_CHUNKS;
use crate::terrain::window::WindowMove;
use crate::terrain::window::build_window;
use crate::render::MainCamera;

use bevy::prelude::*;
use bevy::tasks::{AsyncComputeTaskPool, ComputeTaskPool};

use atlas_world::{edits::EditStore, lod::{NodeKey, Window as LodWindow}, regions::{chunk_samples, encode_edited, owned_of, Blob, ChunkSaves, Regions}, save::{Loaded, SaveGame}, terrain::Terrain};
use crate::{render::light::torches::Torches, play::camera::NoclipCamera, terrain::stream::TerrainLod};

/// Save slots: F6 picks one, F5 saves to it, F9 loads it.
pub(crate) const SLOTS: u8 = 4;

/// The save slot F5 and F9 use, 1 to [`SLOTS`].
#[derive(Resource)]
pub(crate) struct SaveSlot(pub(crate) u8);

impl Default for SaveSlot {
    fn default() -> Self {
        SaveSlot(1)
    }
}

/// Where slot `slot` is saved: `ATLAS_SAVE` (default
/// `saves/world.bvs`) for slot 1, the same name with `-2`, `-3`, ... for
/// the others. Start-up loads slot 1.
pub(crate) fn save_path(slot: u8) -> std::path::PathBuf {
    let base: std::path::PathBuf = crate::dev::config::config().save.clone().unwrap_or_else(|| "saves/world.bvs".into());
    if slot <= 1 {
        return base;
    }
    let stem = base.file_stem().map_or("world".into(), |s| s.to_string_lossy().into_owned());
    let ext = base.extension().map_or("bvs".into(), |s| s.to_string_lossy().into_owned());
    base.with_file_name(format!("{stem}-{slot}.{ext}"))
}

/// `ATLAS_FRESH` neither loads nor autosaves, and neither do scripted
/// runs (screenshots) unless `ATLAS_SAVE` names a file: they see the
/// generated world.
pub(crate) fn saves_enabled() -> bool {
    !scripted_without_save() && !crate::dev::config::config().fresh
}

/// A screenshot run with no `ATLAS_SAVE`: its slots are the user's
/// real files, so F5/F9 there (scripted presses) must not touch them.
pub(crate) fn scripted_without_save() -> bool {
    crate::dev::config::config().scripted() && crate::dev::config::config().save.is_none()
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
    pub(crate) cycle: Res<'w, crate::render::sky::daylight::DayCycle>,
    pub(crate) camera: Query<'w, 's, &'static Transform, MainCamera>,
}

pub(crate) fn save_world(w: &mut SaveSources, slot: u8) -> String {
    let path = save_path(slot);
    let camera = w.camera.single().map_or((Vec3::ZERO, Vec3::ZERO), |t| (t.translation, t.translation + *t.forward() * 10.0));
    let save = SaveGame::capture(&w.lod.gen, WORLD_CHUNKS, w.lod.window.origin, camera, &w.lod.felled, &w.torches.0, w.cycle.t);
    // The chunks: those changed since this slot last had them, or all of
    // them (every one the window has held, every one edited) for a slot
    // this session hasn't saved or loaded.
    let started = std::time::Instant::now();
    let changed = w.edits.take_changed();
    w.chunk_saves.edited(changed);
    let index = slot as usize - 1;
    let (list, wipe) = w.chunk_saves.to_write(index, w.edits.chunks());
    let (window, terrain, gen, edits) = (w.lod.window, &*w.terrain, &w.lod.gen, &*w.edits);
    // A loaded chunk with no edits this session is written back as it was
    // loaded; the rest are the window's samples or, outside it, the saved
    // chunk or generator with this session's edits over it.
    let session = edits.chunks();
    let session = &session;
    let blobs: Vec<(IVec3, std::sync::Arc<Blob>)> = ComputeTaskPool::get().scope(|scope| {
        for &c in &list {
            scope.spawn(async move {
                if !session.contains(&c) {
                    if let Some(blob) = edits.saved().get(c) {
                        return (c, blob.clone());
                    }
                }
                let key = NodeKey { level: 0, index: c };
                let samples = if window.owns(key) { owned_of(terrain, window.local(key)) } else { chunk_samples(gen, edits, c) };
                let edited = session.contains(&c) || edits.saved().edited(c);
                let mask = edited.then(|| edits.edited_in(c));
                (c, std::sync::Arc::new(Blob { bytes: encode_edited(&samples, mask.as_deref()), edited }))
            });
        }
    });
    let bytes: usize = blobs.iter().map(|(_, b)| b.bytes.len()).sum();
    if let Err(e) = Regions::beside(&path).write(blobs, wipe) {
        return format!("save failed: {e}");
    }
    let synced = w.chunk_saves.synced[index].get_or_insert_with(Default::default);
    if wipe {
        synced.clear();
    }
    synced.extend(list.iter().copied());
    match save.write(&path) {
        Ok(()) => format!("saved {} ({} chunks written, {} KB, in {:.0?})", path.display(), list.len(), bytes / 1024, started.elapsed()),
        Err(e) => format!("save failed: {e}"),
    }
}

/// Every chunk the window holds is one the save keeps (`regions.rs`).
pub(crate) fn track_visited(lod: Res<TerrainLod>, mut saves: ResMut<ChunkSaves>) {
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
) {
    if keys.just_pressed(KeyCode::F5) && scripted_without_save() {
        status.message = "not saving: a scripted run without ATLAS_SAVE".into();
        status.shown_until = time.elapsed_secs() + 4.0;
    } else if keys.just_pressed(KeyCode::F5) {
        status.message = save_world(&mut sources, slot.0);
    } else if keys.just_pressed(KeyCode::F6) {
        slot.0 = slot.0 % SLOTS + 1;
        let path = save_path(slot.0);
        let state = if path.exists() { "F9 loads it" } else { "empty" };
        status.message = format!("slot {}: {} ({state})", slot.0, path.display());
    } else {
        return;
    }
    info!("{}", status.message);
    status.shown_until = time.elapsed_secs() + 4.0;
}

/// Saves to the slot on the way out, unless scripted.
pub(crate) fn save_on_exit(mut exits: EventReader<AppExit>, mut sources: SaveSources, slot: Res<SaveSlot>) {
    if exits.read().next().is_some() && saves_enabled() {
        info!("{}", save_world(&mut sources, slot.0));
    }
}

/// What F9 resets besides the window.
#[derive(bevy::ecs::system::SystemParam)]
pub(crate) struct LoadTargets<'w, 's> {
    pub(crate) edits: ResMut<'w, EditStore>,
    pub(crate) chunk_saves: ResMut<'w, ChunkSaves>,
    pub(crate) patch: ResMut<'w, FarPatch>,
    pub(crate) pending: ResMut<'w, WindowMove>,
    pub(crate) torches: ResMut<'w, Torches>,
    pub(crate) cycle: ResMut<'w, crate::render::sky::daylight::DayCycle>,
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
    mut to: LoadTargets,
) {
    if !keys.just_pressed(KeyCode::F9) || scripted_without_save() {
        return;
    }
    status.shown_until = time.elapsed_secs() + 4.0;
    let path = save_path(slot.0);
    let loaded = SaveGame::read(&path).and_then(|s| s.load(&lod.gen, WORLD_CHUNKS, &Regions::beside(&path)).map(|l| (s, l)));
    let (save, Loaded { edits, chunks, felled, torches, upgraded }) = match loaded {
        Ok(l) => l,
        Err(e) => {
            status.message = format!("not loaded: {e}");
            warn!("{}", status.message);
            return;
        }
    };
    *to.edits = edits;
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
    to.cycle.t = save.time;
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
    status.message = format!("loaded {} ({n} chunks)", path.display());
    info!("{}", status.message);
}
