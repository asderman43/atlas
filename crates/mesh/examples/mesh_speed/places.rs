//! Real chunks to mesh: all with a surface that are drawn from a few places in the generated
//! world, at every level, the caves under them, and some of them dug into.

use std::collections::HashSet;

use atlas_mesh::{transition::Sheet, Masks};
use atlas_voxel::{density_from_distance, Sample, VoxelBuffer};
use atlas_world::{edits::Overlay, generator::WorldGen, land::{Footprint, LandShadow}, lod::{coarse_face, node_buffer, select, BoundsCache, NodeKey, Window, LEVELS, VIEW}, terrain::CHUNK};
use bevy_math::{IVec3, UVec3, Vec3};

pub struct Chunk {
    pub key: NodeKey,
    pub kind: &'static str,
    pub buffer: VoxelBuffer,
    /// Whether the sky is over its top face.
    pub open_top: bool,
    /// The coarser neighbour's samples on each face.
    pub coarse: Vec<Sheet>,
    /// The land's shadow over it.
    pub land: std::sync::Arc<LandShadow>,
}

/// The kinds, in the order they are listed.
pub const KINDS: [&str; 6] = ["empty", "flat", "hills", "mountains", "caves", "edited"];

/// Where the camera stands: hills, the start, a hillside, mountains, over deep caves.
const EYES: [Vec3; 5] = [Vec3::new(-400.0, 60.0, 500.0), Vec3::new(60.0, 100.0, 85.0), Vec3::new(-1659.6, 46.2, 435.2), Vec3::new(900.0, 200.0, -700.0), Vec3::new(1470.0, -30.0, 1230.0)];

/// The most chunks of a kind at a level.
const EACH: usize = 6;

pub fn chunks() -> Vec<Chunk> {
    let gen = WorldGen::default();
    let window = Window::at_origin(UVec3::new(4, 2, 4));
    let mut keys: Vec<NodeKey> = Vec::new();
    let mut seen = HashSet::new();
    for eye in EYES {
        let mut leaves: Vec<NodeKey> = select(eye, window, VIEW, &Default::default()).leaves.into_iter().collect();
        let under: Vec<NodeKey> = leaves.iter().filter(|k| k.index.y == 0).map(|k| NodeKey { level: k.level, index: k.index - IVec3::Y }).collect();
        leaves.extend(under);
        leaves.sort_by_key(|k| (k.level, k.index.y, k.index.x, k.index.z));
        // Spread over what is seen, always the same.
        keys.extend(leaves.iter().step_by(3).filter(|k| seen.insert(**k)));
    }
    let next = std::sync::atomic::AtomicUsize::new(0);
    let made = std::sync::Mutex::new(Vec::new());
    std::thread::scope(|s| {
        for _ in 0..4 {
            s.spawn(|| loop {
                let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let Some(&key) = keys.get(i) else { return };
                if let Some(c) = chunk(key, &gen) {
                    made.lock().unwrap().push((i, c));
                }
            });
        }
    });
    let mut made = made.into_inner().unwrap();
    made.sort_by_key(|(i, _)| *i);
    let mut count = std::collections::HashMap::new();
    let mut out: Vec<Chunk> = made.into_iter().map(|(_, c)| c).filter(|c| {
        let n = count.entry((c.kind, c.key.level)).or_insert(0);
        *n += 1;
        *n <= EACH
    }).collect();
    let dug: Vec<Chunk> = out.iter().filter(|c| c.key.level == 0 && c.kind != "empty").step_by(3).map(dug).collect();
    out.extend(dug);
    out.sort_by_key(|c| KINDS.iter().position(|k| *k == c.kind));
    out
}

fn chunk(key: NodeKey, gen: &WorldGen) -> Option<Chunk> {
    let cache = BoundsCache::default();
    let buffer = node_buffer(key, gen, &Overlay::default(), &cache)?;
    let ground = cache.lowest_ground(key);
    let top = (key.sample_origin().y + (CHUNK as i32 - 1) * key.step()) as f32;
    let open_top = ground.is_none_or(|g| top > g - 2.0);
    // The rows with a cut cell say how much it goes up and down.
    let masks = Masks::of_buffer(&buffer);
    let rows: Vec<usize> = (2..CHUNK - 2).filter(|&y| (2..CHUNK - 2).any(|z| masks.cut(y, z) & (u64::MAX >> 4 << 2) != 0)).collect();
    let kind = match (rows.first(), rows.last()) {
        (Some(_), Some(&hi)) if ground.is_some_and(|g| ((key.sample_origin().y + hi as i32 * key.step()) as f32) < g - 4.0) => "caves",
        (Some(&lo), Some(&hi)) => match hi - lo {
            0..10 => "flat",
            10..34 => "hills",
            _ => "mountains",
        },
        _ => "empty",
    };
    let coarse = if key.level + 1 < LEVELS { (0..6).map(|f| coarse_face(key, f, gen, &Overlay::default())).collect() } else { Vec::new() };
    let land = std::sync::Arc::new(LandShadow::new(gen, Footprint::node(key), None));
    Some(Chunk { key, kind, buffer, open_top, coarse, land })
}

/// The chunk with balls dug out of it and one laid on, as the brush does.
fn dug(c: &Chunk) -> Chunk {
    let mut buffer = c.buffer.clone();
    let mut seed = 77u32;
    let mut random = || {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 16) as f32 / 65536.0
    };
    for ball in 0..6 {
        let (at, r) = (Vec3::new(random(), random(), random()) * 64.0, 3.0 + 6.0 * random());
        for z in 0..CHUNK {
            for y in 0..CHUNK {
                for x in 0..CHUNK {
                    let s = buffer.get(x, y, z);
                    let d = density_from_distance(r - Vec3::new(x as f32, y as f32, z as f32).distance(at));
                    let s = if ball == 5 { if d > s.density() { Sample::new(d, atlas_voxel::Material::Dirt) } else { s } } else { s.with_density(s.density().min(255 - d)) };
                    buffer.set(x, y, z, s);
                }
            }
        }
    }
    Chunk { key: c.key, kind: "edited", buffer, open_top: c.open_top, coarse: c.coarse.clone(), land: c.land.clone() }
}
