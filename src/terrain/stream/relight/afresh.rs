//! What the test on a graphics card (`render/relight/tests.rs`) asks of the terrain: the chunks
//! that can be relit, and what a build of one gives now.

use atlas_mesh::{Masks, Packed};
use atlas_world::{edits::EditStore, foliage::Felled, land::edited::light_box, lod::{node_buffer, BoundsCache, NodeKey}};
use bevy::{platform::collections::{HashMap, HashSet}, prelude::*};

use super::{super::{caps::Faces, edits_for, make::{make, Made}}, Chunk, TerrainLod};

/// The ground, then a cap's face: each a mesh.
type Meshes = Vec<(Option<usize>, AssetId<Mesh>)>;

impl TerrainLod {
    /// Every chunk that can be relit: which build of it, and its meshes, the ground first, then
    /// its caps by face.
    pub(crate) fn relightable(&self) -> Vec<(NodeKey, u32, Meshes)> {
        let of = |c: &Chunk| {
            let caps = c.caps.iter().enumerate().filter_map(|(face, cap)| Some((Some(face), (*cap)?)));
            [(None, c.ground)].into_iter().chain(caps).collect()
        };
        self.relight.chunks.iter().map(|(k, c)| (*k, c.build, of(c))).collect()
    }

    /// Every chunk whose samples light may be worked out from, or was for one that is there: what
    /// they are now.
    pub(crate) fn light_sources(&self, edits: &EditStore) -> HashMap<NodeKey, Result<Masks, bool>> {
        let cache = BoundsCache::default();
        let known: HashSet<NodeKey> = self.relight.borders.sources().into_iter().chain(self.relight.suns.sources()).collect();
        let of = |key: NodeKey| match node_buffer(key, &self.gen, &edits_for(key, edits), &cache) {
            Some(buffer) => Ok(Masks::of_buffer(&buffer)),
            None => Err(cache.known_uniform(key).unwrap()),
        };
        known.into_iter().map(|key| (key, of(key))).collect()
    }

    /// Those one chunk's light is to be worked out from.
    pub(crate) fn light_sources_of(&self, key: NodeKey) -> Vec<NodeKey> {
        self.relight.borders.sources_of(key)
    }

    /// The same meshes of a chunk built now, from nothing but the edits, with the samples `beyond` in
    /// the shade of others.
    pub(crate) fn built_afresh(&self, key: NodeKey, edits: &EditStore, beyond: &[u64]) -> (Packed, [Option<Packed>; 6]) {
        let made = self.made_afresh(key, edits, Some(beyond));
        let caps = match made.faces {
            Faces::Outlines(o) => o.map(|o| o.map(|o| o.cap())),
            _ => [const { None }; 6],
        };
        (made.ground.expect("a surface"), caps)
    }

    /// All a build of it gives now.
    pub(super) fn made_afresh(&self, key: NodeKey, edits: &EditStore, beyond: Option<&[u64]>) -> Made {
        let cache = BoundsCache::default();
        let buffer = node_buffer(key, &self.gen, &edits_for(key, edits), &cache).expect("a chunk with a surface");
        let (lo, hi) = light_box(key);
        make(key, &self.gen, &buffer, &edits.overlay(lo, hi), &cache, &Felled::default(), beyond)
    }
}
