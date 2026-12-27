//! What the test on a graphics card (`render/relight/tests.rs`) asks of the terrain: the chunks
//! that can be relit, and what a build of one gives now.

use atlas_mesh::Packed;
use atlas_world::{edits::EditStore, foliage::Felled, land::edited::light_box, lod::{node_buffer, BoundsCache, NodeKey}};
use bevy::prelude::*;

use super::{super::{caps::Faces, edits_for, make::make}, Chunk, TerrainLod};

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

    /// The same meshes of a chunk built now, from nothing but the edits.
    pub(crate) fn built_afresh(&self, key: NodeKey, edits: &EditStore) -> (Packed, [Option<Packed>; 6]) {
        let cache = BoundsCache::default();
        let buffer = node_buffer(key, &self.gen, &edits_for(key, edits), &cache).expect("a chunk with a surface");
        let (lo, hi) = light_box(key);
        let made = make(key, &self.gen, &buffer, &edits.overlay(lo, hi), &cache, &Felled::default());
        let caps = match made.faces {
            Faces::Outlines(o) => o.map(|o| o.map(|o| o.cap())),
            _ => [const { None }; 6],
        };
        (made.ground.expect("a surface"), caps)
    }
}
