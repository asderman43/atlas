//! What a node's samples give, near or far: its masks, ground, trees and faces. Pure. A far
//! node's is kept on disk (`far`), and this file is part of the key it is kept under
//! (`build.rs`).

use std::{cell::LazyCell, sync::Arc};

use atlas_mesh::{caps::Outline, chunk, sky::Sky, sun::Sun, Masks, Packed};
use atlas_voxel::VoxelBuffer;
use atlas_world::{around::loss, edits::{bits::EditBits, Overlay}, foliage::{place, Felled, Tree as Plant}, generator::WorldGen, land::{edited, trees, Footprint, LandShadow}, lod::{BoundsCache, NodeKey}, terrain::CHUNK};
use bevy::math::Vec3;

use super::caps::Faces;
use crate::dev::span;

pub(super) struct Made {
    pub(super) masks: Masks,
    /// The sky light its vertices have.
    pub(super) sky: Sky,
    pub(super) ground: Option<Packed>,
    pub(super) trees: Vec<Plant>,
    pub(super) faces: Faces,
}

/// Of `buffer`, the samples of node `key`. `sunward` holds the edits its light can see
/// ([`edited::light_box`]).
pub(super) fn make(key: NodeKey, gen: &WorldGen, buffer: &VoxelBuffer, sunward: &Overlay, cache: &BoundsCache, felled: &Felled) -> Made {
    // Its solid samples as bits, once: the mesher and the culling read them.
    let masks = {
        span!("node: masks");
        Masks::of_buffer(buffer)
    };
    // Sky light: a node wholly under its footprint's lowest ground has no
    // sky over its top face.
    let top = (key.sample_origin().y + (CHUNK as i32 - 1) * key.step()) as f32;
    let open_top = cache.lowest_ground(key).is_none_or(|ground| top > ground - 2.0);
    let light = {
        span!("node: sky light");
        Sky::losing(&masks, open_top, loss(key.level)).occluding(occlusion_of(key.level))
    };
    let edits = (!sunward.is_empty()).then(|| {
        span!("node: edit bits");
        EditBits::of(sunward)
    });
    let land_at = land_of(key, gen, cache, edits.as_ref());
    let land = |p| land_at(key.to_world(p));
    let sun = {
        span!("node: sun sweep");
        let sun = Sun::of(&masks, &land);
        match edits.as_ref().and_then(|e| edited::shaded(e, key.sample_origin(), key.step(), CHUNK)) {
            Some(beyond) => sun.shaded(&beyond),
            None => sun,
        }
    };
    // The whole node, always: what of it can be seen is not asked here.
    let ground = {
        span!("node: mesh");
        chunk::mesh(buffer, &masks, &light, &sun)
    };
    let mut trees = {
        span!("node: trees");
        if ground.is_none() { Vec::new() } else { place(gen, key, buffer, felled) }
    };
    {
        span!("node: tree light");
        trees::light(&mut trees, key, gen, &masks, edits.as_ref().unwrap_or(&EditBits::default()), &land_at);
    }
    let faces = {
        span!("node: outlines");
        if crate::dev::exp("nopatches") { Faces::Open } else { faces_of(buffer, &masks, &light, &sun, ground.is_none()) }
    };
    Made { masks, sky: light, ground, trees, faces }
}

/// How strongly ambient occlusion takes the sky light of a node of this level
/// ([`Sky::occluding`]): its samples are `2^level` apart, so it fades out, gone by level 2.
pub(super) fn occlusion_of(level: u8) -> f32 {
    match level {
        0 => OCCLUSION,
        1 => OCCLUSION / 2.0,
        _ => 0.0,
    }
}

const OCCLUSION: f32 = 1.5;

/// What the land lets past at a world point over node `key`. The footprint's shadow is worked
/// out (or found) when first asked: not for a node without a vertex. With edits in reach it
/// is worked out afresh, from the dug columns' new tops; the cache holds untouched land only.
fn land_of<'a>(key: NodeKey, gen: &'a WorldGen, cache: &'a BoundsCache, edits: Option<&'a EditBits>) -> impl Fn(Vec3) -> f32 + 'a {
    let shadow = LazyCell::new(move || {
        span!("node: land");
        let footprint = Footprint::node(key);
        match edits {
            Some(edits) => Arc::new(LandShadow::new(gen, footprint, Some(&|column, height| edited::dug_top(edits, column, height)))),
            None => cache.land().shadow(gen, footprint),
        }
    });
    move |p| shadow.sun(p)
}

/// What closes a chunk off: its faces' outlines, or that it is all rock (its cells, whatever the
/// aprons hold).
pub(super) fn faces_of(buffer: &VoxelBuffer, masks: &Masks, light: &Sky, sun: &Sun, no_surface: bool) -> Faces {
    let outlines: [Option<Outline>; 6] = std::array::from_fn(|face| Outline::of(buffer, masks, light, sun, face));
    match (no_surface, &outlines[0]) {
        (false, _) => Faces::Outlines(Box::new(outlines)),
        (true, Some(_)) => Faces::Rock,
        (true, None) => Faces::Open,
    }
}
