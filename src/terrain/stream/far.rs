//! A far node's contents, from disk or made and then saved there (`atlas_world::far`). Only of
//! land nobody has changed: a node with edits in reach is given no cache (`TerrainLod::source`),
//! so it neither reads nor writes. Read and made in the node's own build task; written in one of
//! its own, so showing the node doesn't wait.

use std::sync::Arc;

use bevy::{prelude::*, tasks::IoTaskPool};

use atlas_world::{far::{FarCache, FarChunk, FarSurface}, foliage::{Felled, Tree as Plant}, generator::WorldGen, lod::{node_buffer, BoundsCache, NodeKey}};

use super::{caps::Faces, make::{make, Made}, Source};
use crate::{dev::{config::config, span}, persist::WorldFiles};

/// The cache in `world`'s own folder, tidied in the background; `None` with `--experiment nofarcache`, or
/// `nopatches` (chunks then have no outlines to save).
pub(crate) fn open(world: &WorldFiles, seed: u32) -> Option<Arc<FarCache>> {
    if crate::dev::exp("nofarcache") || crate::dev::exp("nopatches") {
        return None;
    }
    let cache = Arc::new(FarCache::new(world.cache().join("far"), seed, env!("ATLAS_FAR_SOURCES")));
    let tidied = cache.clone();
    IoTaskPool::get().spawn(async move {
        tidied.tidy();
        // Where builds before this one kept it, for all worlds together.
        FarCache::remove_all(&config().data.join("cache/far"));
    })
    .detach();
    Some(cache)
}

/// A far node with a surface, its felled trees left out.
pub(super) struct Far {
    pub(super) ground: atlas_mesh::Packed,
    pub(super) trees: Vec<Plant>,
    pub(super) faces: Faces,
}

/// Node `key` as `cache` has it, or made and saved in it; `Err` without a surface, with whether
/// it is all rock.
pub(super) fn contents(key: NodeKey, gen: &WorldGen, source: &Source, cache: Arc<FarCache>, bounds: &BoundsCache, felled: &Felled) -> Result<Far, bool> {
    let read = {
        span!("node: far read");
        cache.read(key)
    };
    let chunk = read.unwrap_or_else(|| {
        let chunk = generate(key, gen, source, bounds);
        let encoded = FarCache::encode(key, &chunk);
        IoTaskPool::get()
            .spawn(async move {
                if let Some(line) = cache.write(key, &encoded) {
                    warn!("{line}");
                }
            })
            .detach();
        chunk
    });
    match chunk {
        FarChunk::Air => Err(false),
        FarChunk::Rock => Err(true),
        FarChunk::Surface(surface) => {
            let FarSurface { ground, outlines, mut trees } = *surface;
            trees.retain(|t| !felled.contains(t.cell));
            Ok(Far { ground, trees, faces: Faces::Outlines(Box::new(outlines)) })
        }
    }
}

/// What is saved of node `key`: its trees with nothing felled.
fn generate(key: NodeKey, gen: &WorldGen, source: &Source, bounds: &BoundsCache) -> FarChunk {
    // (No window and no edits: a source with a cache has neither.)
    let buffer = {
        span!("node: buffer");
        node_buffer(key, gen, &source.edits, bounds)
    };
    let Some(buffer) = buffer else {
        return if bounds.known_uniform(key).unwrap_or(false) { FarChunk::Rock } else { FarChunk::Air };
    };
    let Made { ground, trees, faces, .. } = make(key, gen, &buffer, bounds, &Felled::default());
    match (ground, faces) {
        (Some(ground), Faces::Outlines(outlines)) => FarChunk::Surface(Box::new(FarSurface { ground, outlines: *outlines, trees })),
        (_, Faces::Rock) => FarChunk::Rock,
        _ => FarChunk::Air,
    }
}

#[cfg(test)]
#[path = "far_tests.rs"]
mod tests;
