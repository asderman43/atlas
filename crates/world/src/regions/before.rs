//! Saves of before chunks lost half their resolution (region files of version
//! 1 and 2): a chunk then was 60³ samples a unit apart, over the very box it
//! owns today, so sample `i` of today's lies where its sample `2i` did.
//!
//! Made into today's on loading. A chunk without edits is dropped, as the
//! generator makes it again. One with edits is the generator's at today's
//! step, and over it every second sample of the old one that was an edit;
//! detail between those is lost (the save keeps a copy of the old world:
//! `persist/write.rs`).

use bevy_math::prelude::*;

use atlas_voxel::Sample;

use super::{chunk_samples, codec::decode_sized, encode_edited, Blob, SavedChunk, VOLUME};
use crate::{
    edits::{coarsened, EditStore},
    generator::WorldGen,
    terrain::{CHUNK_UNITS, ORIGIN, STRIDE, VOXEL},
};

/// The last region version of the old resolution.
pub(super) const LAST_OLD: u32 = 2;
/// The old samples a chunk side, and their world units apart.
const OLD_STRIDE: usize = 60;
const OLD_STEP: i32 = 1;
const OLD_VOLUME: usize = OLD_STRIDE * OLD_STRIDE * OLD_STRIDE;
/// Old samples to one of today's, on each axis.
const EVERY: usize = (VOXEL / OLD_STEP) as usize;

const _: () = assert!(OLD_STRIDE as i32 * OLD_STEP == CHUNK_UNITS && STRIDE * EVERY == OLD_STRIDE);

/// The chunks read as today's store keeps them (on every core).
pub(crate) fn upgrade(gen: &WorldGen, read: Vec<SavedChunk>) -> Result<Vec<(IVec3, Blob)>, String> {
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
    let per = read.len().div_ceil(threads).max(1);
    let parts: Vec<Result<Vec<(IVec3, Blob)>, String>> = std::thread::scope(|scope| {
        let handles: Vec<_> = read
            .chunks(per)
            .map(|part| scope.spawn(move || part.iter().filter_map(|s| of_today(gen, s).map(|b| b.map(|b| (s.chunk, b))).transpose()).collect()))
            .collect();
        handles.into_iter().map(|h| h.join().expect("upgrading a chunk")).collect()
    });
    let mut out = Vec::with_capacity(read.len());
    for p in parts {
        out.extend(p?);
    }
    Ok(out)
}

/// One chunk as today's, or `None` if nothing of it is to be kept.
fn of_today(gen: &WorldGen, saved: &SavedChunk) -> Result<Option<Blob>, String> {
    let SavedChunk { chunk, ref bytes, version, edited } = *saved;
    if version > LAST_OLD {
        return Ok(Some(Blob { bytes: bytes.clone(), edited }));
    }
    // Version 2 says which hold edits; version 1 didn't.
    if version == 2 && !edited {
        return Ok(None);
    }
    let (old, mask) = decode_sized(bytes, OLD_VOLUME).map_err(|e| format!("chunk {chunk}: {e}"))?;
    // The edits are where it differs from the generator. A mask marks a brush's whole box: what in
    // it is as the generator left it has the old resolution's layers, a strip of bare dirt in grass.
    let then = generated_then(gen, chunk);
    let edit = |i: usize| mask.as_ref().is_none_or(|m| m[i]) && old[i] != then[i];
    // Where today's sample `i` was.
    let was = |i: usize| EVERY * (i % STRIDE + OLD_STRIDE * (i / STRIDE % STRIDE + OLD_STRIDE * (i / (STRIDE * STRIDE))));
    let kept: Vec<bool> = (0..VOLUME).map(|i| edit(was(i))).collect();
    if !kept.contains(&true) {
        return Ok(None);
    }
    let mut samples = chunk_samples(gen, &EditStore::default(), chunk);
    for (i, s) in samples.iter_mut().enumerate() {
        if kept[i] {
            *s = coarsened(old[was(i)], EVERY as i32);
        }
    }
    Ok(Some(Blob { bytes: encode_edited(&samples, Some(&kept)), edited: true }))
}

/// The generator's chunk `c` at the old resolution.
fn generated_then(gen: &WorldGen, c: IVec3) -> Vec<Sample> {
    let base = c * CHUNK_UNITS + ORIGIN;
    let columns = gen.columns(base.xz(), OLD_STEP, [OLD_STRIDE; 2]);
    gen.fill(&columns, base.y, OLD_STRIDE)
}

#[cfg(test)]
mod tests;
