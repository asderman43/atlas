//! `ATLAS_CHUNK_LOG=path`: what happened to every chunk, and when, to find out why one came late
//! (`examples/chunk_speed`, `-- late`).
//!
//! A line a frame, `F t eye.xyz ahead.xyz frame_ms`, then what changed in it, `kind level x y z`:
//! `W` wanted by the selection (`w` no more), `A` asked for or met by a line (`a` no more),
//! `B` its build started, `D` finished, `I` in place (`i` gone, or a stand-in), `V` drawn
//! (`v` not drawn). Compared with the frame before, so nothing else has to report to it.

use std::{fs::File, io::{BufWriter, Write}};

use bevy::{platform::collections::HashSet, prelude::*};

use atlas_world::lod::NodeKey;

use super::TerrainLod;
use crate::{dev::config::config, render::MainCamera, visibility::Culling};

pub(crate) struct ChunkLog {
    out: BufWriter<File>,
    /// What was so in the last frame, by [`KINDS`].
    last: [HashSet<NodeKey>; KINDS.len()],
}

const KINDS: [char; 6] = ['W', 'A', 'B', 'D', 'I', 'V'];

/// After the culling: a frame's changes.
pub(crate) fn log_chunks(mut log: Local<Option<ChunkLog>>, lod: Res<TerrainLod>, culling: Res<Culling>, camera: Query<&GlobalTransform, MainCamera>, time: Res<Time<Real>>) {
    let (Some(path), Ok(camera)) = (config().chunk_log.as_ref(), camera.single()) else { return };
    let log = log.get_or_insert_with(|| ChunkLog { out: BufWriter::new(File::create(path).expect("writing ATLAS_CHUNK_LOG")), last: default() });
    let (eye, ahead) = (camera.translation(), *camera.forward());
    let _ = writeln!(log.out, "F {:.4} {} {} {} {} {} {} {:.2}", time.elapsed_secs_f64(), eye.x, eye.y, eye.z, ahead.x, ahead.y, ahead.z, time.delta_secs() * 1000.0);
    let now: [HashSet<NodeKey>; KINDS.len()] = [
        lod.wanted.clone(),
        lod.wanted.iter().filter(|k| culling.sight().wants(**k)).copied().collect(),
        lod.pending.keys().copied().collect(),
        lod.pending.iter().filter(|p| p.1.is_finished()).map(|p| *p.0).collect(),
        lod.resident.keys().filter(|k| !lod.beyond.contains(*k)).copied().collect(),
        lod.drawn_keys().filter(|k| !culling.hides(*k)).collect(),
    ];
    for ((kind, was), is) in KINDS.iter().zip(&log.last).zip(&now) {
        for k in is.difference(was) {
            let _ = writeln!(log.out, "{kind} {} {} {} {}", k.level, k.index.x, k.index.y, k.index.z);
        }
        for k in was.difference(is) {
            let _ = writeln!(log.out, "{} {} {} {} {}", kind.to_ascii_lowercase(), k.level, k.index.x, k.index.y, k.index.z);
        }
    }
    let _ = log.out.flush();
    log.last = now;
}
