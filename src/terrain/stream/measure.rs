//! A node's build by itself, for `examples/chunk_speed`: its digest, and its time by phase.
//!
//! Not used by the game. It lives under `stream` so that it runs the game's own build
//! ([`super::build_mesh`]) and not a copy.

use std::{hash::Hasher, sync::Arc, time::Instant};

use bevy::{prelude::*, render::mesh::{Indices, VertexAttributeValues}};

use atlas_mesh::{chunk, sky::Sky, sun::Sun, transition::ALL_FACES, Masks};
use atlas_world::{edits::{bits::EditBits, Overlay}, foliage::{grass, mushrooms, place, Felled}, generator::WorldGen, land::{rim::{shade, Planes, Rim}, trees, Footprint}, lod::{node_buffer, BoundsCache, NodeKey}, terrain::CHUNK};

use super::{build_mesh, make::{faces_of, make, occlusion_of}, relight::Kept, Built, Faces, Source};
use crate::render::{foliage::{groups::tree_groups, impostors::{CARD_LEVEL, KINDS}, trees::foliage_mesh}, terrain::material::{terrain_mesh, ATTRIBUTE_TERRAIN_WEIGHTS2}};

/// The cards' extents, as if the atlas were baked.
const EXTENTS: [Vec2; KINDS.len()] = [Vec2::new(4.0, 9.0); KINDS.len()];

/// Builds a node as streaming does.
pub fn build(key: NodeKey, gen: &WorldGen, edits: &Overlay, cache: &BoundsCache) -> Built {
    build_mesh(key, gen, Source { window: None, edits: edits.clone(), sunward: edits.clone(), torches: Vec::new(), disk: None }, cache, ALL_FACES, &Felled::default(), Some(EXTENTS), 1)
}

/// Where each vertex of a build's ground is, in its buffer, and how much sun it has (of
/// [`atlas_mesh::sun::FULL`]).
pub fn suns(built: &Built) -> Vec<(Vec3, u8)> {
    let ground = built.parts.iter().filter(|p| p.seam.is_none());
    let of = |mesh: &Mesh| {
        let Some(VertexAttributeValues::Float32x3(at)) = mesh.attribute(Mesh::ATTRIBUTE_POSITION) else { panic!("no positions") };
        let Some(VertexAttributeValues::Unorm8x4(light)) = mesh.attribute(ATTRIBUTE_TERRAIN_WEIGHTS2) else { panic!("no light") };
        at.iter().zip(light).map(|(p, l)| (Vec3::from(*p), l[3] & 15)).collect::<Vec<_>>()
    };
    ground.flat_map(|p| of(&p.mesh)).collect()
}

/// What a build tells of shade over the borders of chunks.
pub fn rim(built: &Built) -> Option<Arc<Rim>> {
    match &built.relight {
        Some(Kept::Ground { sun, .. }) => Some(sun.rim.clone()),
        _ => None,
    }
}

/// [`suns`] once the graphics card has added the shade that comes in by `beyond`.
pub fn suns_shaded(key: NodeKey, gen: &WorldGen, edits: &Overlay, cache: &BoundsCache, beyond: &Planes) -> Vec<(Vec3, u8)> {
    let buffer = node_buffer(key, gen, edits, cache).expect("a chunk with a surface");
    let made = make(key, gen, &buffer, edits, cache, &Felled::default(), Some(&shade(beyond)));
    let ground = made.ground.expect("a chunk with a surface");
    ground.positions.iter().enumerate().map(|(i, p)| (Vec3::from(*p), (ground.vertex(i)[5] >> 24 & 15) as u8)).collect()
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
    if let Some((m, aabb, triangles)) = &built.grass {
        h.write(format!("grass {aabb:?} {triangles}").as_bytes());
        mesh(&mut h, m);
    }
    for g in &built.groups {
        h.write(format!("trees {:?} {:?} {}", g.group, g.aabb, g.triangles).as_bytes());
        mesh(&mut h, &g.mesh);
    }
    h.write(format!("{:?} {} {:?}", built.bounds, built.buried, built.trees).as_bytes());
    match &built.faces {
        Faces::Outlines(o) => h.write(format!("{o:?}").as_bytes()),
        Faces::Unknown => h.write(b"unknown"),
        Faces::Open => h.write(b"open"),
        Faces::Rock => h.write(b"rock"),
    }
    h.finish()
}

/// The phases [`phases`] times, in order.
pub const PHASES: [&str; 14] = ["columns", "samples", "masks", "sky light", "land", "sun sweep", "mesh", "trees", "tree light", "outlines", "grass", "foliage mesh", "pack", "sight"];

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
    let light = Sky::of(&masks, true).occluding(occlusion_of(key.level));
    lap(&mut start);
    // Once a footprint: stacked chunks find it in the cache.
    let shadow = cache.land().shadow(gen, Footprint::node(key));
    lap(&mut start);
    let land = |p| shadow.sun(key.to_world(p));
    let sun = Sun::of(&masks, &land);
    lap(&mut start);
    let ground = chunk::mesh(&buffer, &masks, &light, &sun);
    lap(&mut start);
    let mut trees = if ground.is_none() { Vec::new() } else { place(gen, key, &buffer, &Felled::default()) };
    lap(&mut start);
    trees::light(&mut trees, key, gen, &masks, &EditBits::default(), |p| shadow.sun(p));
    lap(&mut start);
    std::hint::black_box(faces_of(&buffer, &masks, &light, &sun, ground.is_none()));
    lap(&mut start);
    let mut tufts = Vec::new();
    if key.level == 0 && ground.is_some() {
        tufts = grass(gen, key, &buffer);
        tufts.extend(mushrooms(gen, key, &buffer));
    }
    lap(&mut start);
    std::hint::black_box((foliage_mesh(key, &[], &tufts), tree_groups(key, &trees, (key.level >= CARD_LEVEL).then_some(&EXTENTS))));
    lap(&mut start);
    std::hint::black_box(ground.map(terrain_mesh));
    lap(&mut start);
    std::hint::black_box(super::Learned::of(Ok(&masks)));
    lap(&mut start);
    out[1] -= out[0];
    let start = Instant::now();
    std::hint::black_box(build(key, gen, &edits, &BoundsCache::default()));
    Some((out, start.elapsed().as_secs_f64() * 1000.0))
}
