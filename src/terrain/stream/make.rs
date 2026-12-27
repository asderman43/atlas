//! What a node's samples give, near or far: its masks, ground, trees and faces. Pure. A far
//! node's is kept on disk (`far`), and this file is part of the key it is kept under
//! (`build.rs`).

use atlas_mesh::{caps::Outline, chunk, sky::Sky, Masks, Packed};
use atlas_voxel::{size::units, VoxelBuffer};
use atlas_world::{foliage::{place, Felled, Tree as Plant}, generator::WorldGen, lod::{BoundsCache, NodeKey}, terrain::CHUNK};

use super::caps::Faces;
use crate::dev::span;

pub(super) struct Made {
    pub(super) masks: Masks,
    pub(super) ground: Option<Packed>,
    pub(super) trees: Vec<Plant>,
    pub(super) faces: Faces,
}

/// Of `buffer`, the samples of node `key`.
pub(super) fn make(key: NodeKey, gen: &WorldGen, buffer: &VoxelBuffer, cache: &BoundsCache, felled: &Felled) -> Made {
    // Its solid samples as bits, once: the mesher and the culling read them.
    let masks = {
        span!("node: masks");
        Masks::of_buffer(buffer)
    };
    // Sky light: a node wholly under its footprint's lowest ground has no
    // sky over its top face.
    let top = units(key.sample_origin().y + (CHUNK as i32 - 1) * key.step());
    let open_top = cache.lowest_ground(key).is_none_or(|ground| top > ground - 2.0);
    let light = {
        span!("node: sky light");
        Sky::of(&masks, open_top)
    };
    // The whole node, always: what of it can be seen is not asked here.
    let ground = {
        span!("node: mesh");
        chunk::mesh(buffer, &masks, &light)
    };
    let trees = {
        span!("node: trees");
        if ground.is_none() { Vec::new() } else { place(gen, key, buffer, felled) }
    };
    let faces = {
        span!("node: outlines");
        if crate::dev::exp("nopatches") { Faces::Open } else { faces_of(buffer, &masks, &light, ground.is_none()) }
    };
    Made { masks, ground, trees, faces }
}

/// What closes a chunk off: its faces' outlines, or that it is all rock (its cells, whatever the
/// aprons hold).
pub(super) fn faces_of(buffer: &VoxelBuffer, masks: &Masks, light: &Sky, no_surface: bool) -> Faces {
    let outlines: [Option<Outline>; 6] = std::array::from_fn(|face| Outline::of(buffer, masks, light, face));
    match (no_surface, &outlines[0]) {
        (false, _) => Faces::Outlines(Box::new(outlines)),
        (true, Some(_)) => Faces::Rock,
        (true, None) => Faces::Open,
    }
}
