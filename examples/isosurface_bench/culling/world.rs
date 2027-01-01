//! The chunks of a scene, built once: the game's generator with edits over it, or
//! a shape made for the test.

use std::sync::{atomic::{AtomicUsize, Ordering}, Arc};
use std::time::{Duration, Instant};

use bevy::{math::{IVec3, UVec3, Vec3}, platform::collections::{HashMap, HashSet}};
use atlas_mesh::{flying_edges, Masks};
use atlas_voxel::{density_from_distance, Material, Sample, VoxelBuffer};
use atlas_world::{edits::EditStore, generator::WorldGen, lod::{node_buffer, select, BoundsCache, NodeKey, Window, VIEW}, terrain::CHUNK};
use atlas::terrain::window::WORLD_CHUNKS;

use super::truth::Mesh;

pub const THREADS: usize = 6;

/// How far inside rock a point is (negative: in air), by a shape that changes by at
/// most [`STEEP`] a unit.
pub type Shape = Arc<dyn Fn(Vec3) -> f32 + Send + Sync>;
const STEEP: f32 = 3.0;

pub enum Source {
    Generated(EditStore),
    /// The rock, and the height of its ground .
    Made(Shape, Arc<dyn Fn(f32, f32) -> f32 + Send + Sync>),
}

/// A built chunk with a surface.
pub struct Node {
    pub masks: Arc<Masks>,
    pub mesh: Mesh,
    pub triangles: usize,
    /// What its mesh takes on the GPU: 24 a vertex, 2 or 4 an index.
    pub bytes: usize,
    /// Its mesh's box.
    pub bounds: (Vec3, Vec3),
    /// Samples, masks and mesh; the masks alone.
    pub took: Duration,
}

/// A chunk: with a surface, or all rock (`Err(true)`), or all air.
pub type Known = Result<Arc<Node>, bool>;

pub struct World {
    pub gen: WorldGen,
    pub source: Source,
    pub cache: BoundsCache,
    pub nodes: HashMap<NodeKey, Known>,
}

/// Ground known by its height.
pub trait Ground {
    fn height(&self, x: f32, z: f32) -> f32;
}

impl Ground for WorldGen {
    fn height(&self, x: f32, z: f32) -> f32 {
        self.shape(x, z).height
    }
}

impl Ground for World {
    fn height(&self, x: f32, z: f32) -> f32 {
        match &self.source {
            Source::Generated(_) => self.gen.shape(x, z).height,
            Source::Made(_, height) => height(x, z),
        }
    }
}

impl World {
    pub fn new(source: Source) -> World {
        World { gen: WorldGen::default(), source, cache: BoundsCache::default(), nodes: HashMap::default() }
    }

    pub fn window(&self, eye: Vec3) -> Window {
        let start = Window::at_origin(WORLD_CHUNKS);
        start.follow(eye, Some(self.height(eye.x, eye.z))).unwrap_or(start)
    }

    /// The chunks the game wants round `eye`, built.
    pub fn leaves(&mut self, eye: Vec3) -> Vec<NodeKey> {
        let keys = select(eye, self.window(eye), VIEW, &HashSet::default()).leaves;
        self.build(&keys);
        keys
    }

    pub fn build(&mut self, keys: &[NodeKey]) {
        let mut todo: Vec<NodeKey> = keys.iter().filter(|k| !self.nodes.contains_key(*k)).copied().collect();
        todo.sort_by_key(|k| (k.index.y < 0, k.index.y));
        let next = AtomicUsize::new(0);
        let work = || {
            let mut out = Vec::new();
            while let Some(&k) = todo.get(next.fetch_add(1, Ordering::Relaxed)) {
                out.push((k, self.make(k)));
            }
            out
        };
        let built: Vec<_> = std::thread::scope(|s| (0..THREADS).map(|_| s.spawn(work)).collect::<Vec<_>>().into_iter().flat_map(|h| h.join().unwrap()).collect());
        self.nodes.extend(built);
    }

    fn buffer(&self, key: NodeKey) -> Result<VoxelBuffer, bool> {
        match &self.source {
            Source::Generated(edits) => {
                let lo = key.sample_origin();
                let edits = edits.overlay(lo, lo + CHUNK as i32 * key.step());
                node_buffer(key, &self.gen, &edits, &self.cache).ok_or_else(|| self.cache.known_uniform(key).unwrap_or(false))
            }
            Source::Made(shape, _) => {
                let (o, step) = (key.sample_origin().as_vec3(), key.step() as f32);
                let middle = shape(o + (CHUNK / 2) as f32 * step);
                if middle.abs() > STEEP * (CHUNK / 2) as f32 * 1.75 * step {
                    return Err(middle > 0.0);
                }
                let b = VoxelBuffer::from_fn(CHUNK, |x, y, z| Sample::new(density_from_distance(shape(o + Vec3::new(x as f32, y as f32, z as f32) * step) / step), Material::Stone));
                Ok(b)
            }
        }
    }

    fn make(&self, key: NodeKey) -> Known {
        let started = Instant::now();
        let buffer = self.buffer(key)?;
        let masks = Masks::of_buffer(&buffer);
        let surface = flying_edges::mesh_chunk_masked(&buffer, &masks);
        let took = started.elapsed();
        if surface.is_empty() {
            return Err(buffer.get(CHUNK / 2, CHUNK / 2, CHUNK / 2).is_solid());
        }
        let vertices = surface.vertex_count();
        let bytes = vertices * 24 + surface.indices.len() * if vertices < 65536 { 2 } else { 4 };
        let (lo, hi) = surface.positions.iter().fold((Vec3::INFINITY, Vec3::NEG_INFINITY), |(lo, hi), p| (lo.min(*p), hi.max(*p)));
        Ok(Arc::new(Node { masks: Arc::new(masks), triangles: surface.triangle_count(), bytes, bounds: (key.to_world(lo), key.to_world(hi)), mesh: Mesh::new(&buffer, &surface), took }))
    }

    /// Whether all of a chunk is under the ground round it.
    pub fn underground(&self, key: NodeKey) -> bool {
        let (lo, hi) = (key.min().as_vec3(), key.max().as_vec3());
        (0..25).all(|i| self.height(lo.x + (hi.x - lo.x) * (i % 5) as f32 / 4.0, lo.z + (hi.z - lo.z) * (i / 5) as f32 / 4.0) > hi.y)
    }

    /// Whether the cell round `p` is open at level 0, with `room` round it.
    pub fn open(&mut self, p: Vec3, room: i32) -> bool {
        let c = p.floor().as_ivec3();
        (-room..=room + 1).all(|z| (-room..=room + 1).all(|y| (-room..=room + 1).all(|x| !self.solid(c + IVec3::new(x, y, z)))))
    }

    pub fn solid(&mut self, p: IVec3) -> bool {
        let key = NodeKey::holding(p, 0);
        self.build(&[key]);
        match &self.nodes[&key] {
            Err(solid) => *solid,
            Ok(n) => {
                let l: UVec3 = ((p - key.sample_origin()) / key.step()).as_uvec3();
                n.masks.row(l.y as usize, l.z as usize) >> l.x & 1 != 0
            }
        }
    }
}
