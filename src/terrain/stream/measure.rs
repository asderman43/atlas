//! A node's build by itself, for `examples/chunk_speed`: its digest, and its time by phase.
//!
//! Not used by the game. It lives under `stream` so that it runs the game's own build
//! ([`super::build_mesh`]) and not a copy.

use std::{hash::Hasher, time::Instant};

use bevy::{prelude::*, render::mesh::{Indices, VertexAttributeValues}};

use atlas_mesh::{flying_edges, transition::ALL_FACES, Masks};
use atlas_world::{edits::Overlay, foliage::{grass, mushrooms, place, Felled}, generator::WorldGen, light::{light_at, sky_light}, lod::{node_buffer, BoundsCache, NodeKey, LEVELS}, terrain::CHUNK};

use super::{build_mesh, coarser_samples, patches, Built, Source};
use crate::render::{foliage::{impostors::{cards_mesh, CARD_LEVEL, KINDS}, trees::{foliage_mesh, widening}}, terrain::material::terrain_mesh};

/// The cards' extents, as if the atlas were baked.
const EXTENTS: [Vec2; KINDS.len()] = [Vec2::new(4.0, 9.0); KINDS.len()];

/// Builds a node as streaming does.
pub fn build(key: NodeKey, gen: &WorldGen, edits: &Overlay, cache: &BoundsCache) -> Built {
    build_mesh(key, gen, Source { window: None, edits: edits.clone() }, cache, ALL_FACES, &Felled::default(), Some(EXTENTS), 1)
}

/// FNV-1a, 64 bits.
struct Fnv(u64);

impl Hasher for Fnv {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        for b in bytes {
            self.0 = (self.0 ^ *b as u64).wrapping_mul(0x0100_0000_01b3);
        }
    }
}

/// Everything a build made, bit for bit: meshes, boxes, trees, and what lines find there.
pub fn digest(built: &Built) -> u64 {
    let mut h = Fnv(0xcbf2_9ce4_8422_2325);
    let mesh = |h: &mut Fnv, m: &Mesh| {
        for (a, values) in m.attributes() {
            h.write(a.name.as_bytes());
            h.write(values.get_bytes());
            h.write_usize(match values {
                VertexAttributeValues::Uint32(v) => v.len(),
                v => v.len(),
            });
        }
        match m.indices() {
            Some(Indices::U16(i)) => i.iter().for_each(|i| h.write_u16(*i)),
            Some(Indices::U32(i)) => i.iter().for_each(|i| h.write_u32(*i)),
            None => {}
        }
    };
    for p in &built.parts {
        h.write(format!("{:?} {:?} {} {}", p.seam, p.aabb, p.triangles, p.bytes).as_bytes());
        mesh(&mut h, &p.mesh);
    }
    if let Some((m, aabb, triangles)) = &built.trees_mesh {
        h.write(format!("trees {aabb:?} {triangles}").as_bytes());
        mesh(&mut h, m);
    }
    h.write(format!("{:?} {} {} {} {:?}", built.bounds, built.buried, built.cards, built.faces, built.trees).as_bytes());
    h.finish()
}

/// The phases [`phases`] times, in order.
pub const PHASES: [&str; 12] = ["columns", "samples", "masks", "mesh", "trees", "coarse faces", "patches", "grass", "foliage mesh", "sky light", "pack", "sight"];

/// Milliseconds of each phase of a build with nothing cached, and of the whole build by itself;
/// `None` for a node without a surface.
pub fn phases(key: NodeKey, gen: &WorldGen) -> Option<([f64; PHASES.len()], f64)> {
    let edits = Overlay::default();
    node_buffer(key, gen, &edits, &BoundsCache::default())?;
    let mut out = [0.0; PHASES.len()];
    let mut at = 0;
    let mut start = Instant::now();
    let mut lap = |start: &mut Instant| {
        out[at] = start.elapsed().as_secs_f64() * 1000.0;
        at += 1;
        *start = Instant::now();
    };
    let o = key.sample_origin();
    std::hint::black_box(gen.columns(o.xz(), key.step(), [CHUNK, CHUNK]));
    lap(&mut start);
    let cache = BoundsCache::default();
    // With the columns again: taken off below.
    let buffer = node_buffer(key, gen, &edits, &cache)?;
    lap(&mut start);
    let masks = Masks::of_buffer(&buffer);
    lap(&mut start);
    let surface = flying_edges::mesh_chunk_masked(&buffer, &masks);
    lap(&mut start);
    let trees = if surface.is_empty() { Vec::new() } else { place(gen, key, &buffer, &Felled::default()) };
    lap(&mut start);
    if key.level + 1 < LEVELS {
        std::hint::black_box((0..6).filter_map(|face| coarser_samples(key, face, gen, &edits, &cache, &buffer)).count());
    }
    lap(&mut start);
    // With the faces again: taken off below.
    let seams = patches(key, gen, &edits, &cache, &buffer, ALL_FACES);
    lap(&mut start);
    let mut tufts = Vec::new();
    if key.level == 0 && !surface.is_empty() {
        tufts = grass(gen, key, &buffer);
        tufts.extend(mushrooms(gen, key, &buffer));
    }
    lap(&mut start);
    if key.level >= CARD_LEVEL {
        std::hint::black_box(cards_mesh(&trees, o.as_vec3(), key.step(), widening(key.level), &EXTENTS));
    } else {
        std::hint::black_box(foliage_mesh(key, &trees, &tufts));
    }
    lap(&mut start);
    let light = sky_light(&buffer, true);
    lap(&mut start);
    for s in std::iter::once(surface).chain(seams.into_iter().map(|s| s.1)) {
        std::hint::black_box(terrain_mesh(s, |p| light_at(&light, &buffer, p)));
    }
    lap(&mut start);
    std::hint::black_box(super::Learned::of(Ok(&masks)));
    lap(&mut start);
    out[1] -= out[0];
    out[6] -= out[5];
    let start = Instant::now();
    std::hint::black_box(build(key, gen, &edits, &BoundsCache::default()));
    Some((out, start.elapsed().as_secs_f64() * 1000.0))
}
