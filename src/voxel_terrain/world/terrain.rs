//! The world's voxel samples, and how they are cut into chunk buffers.

use bevy::prelude::*;

use crate::voxel_terrain::isosurface::{
    flying_edges::{chunk_stride, APRON},
    Sample, VoxelBuffer, CROSSING, ISO,
};

/// Samples per axis of a chunk buffer, apron included.
pub const CHUNK: usize = 64;

/// Sample stride between chunk buffers: each chunk owns this many cells per
/// axis.
pub const STRIDE: usize = chunk_stride(CHUNK);

/// The window's samples, in one dense X-major grid.
///
/// The window spans `chunks * STRIDE + 2 * APRON` samples per axis, from
/// world sample [`origin`](Self::origin) (a whole number of chunks). Its
/// methods take window-local coordinates: local chunk `c` meshes the buffer
/// starting at local sample `c * STRIDE`. One world unit per sample.
#[derive(Resource, Clone, Debug)]
pub struct Terrain {
    chunks: UVec3,
    origin_chunk: IVec3,
    dims: [usize; 3],
    samples: Vec<Sample>,
}

impl Terrain {
    /// A window at the world origin.
    pub fn new(chunks: UVec3) -> Self {
        Self::new_at(chunks, IVec3::ZERO)
    }

    /// A window whose local chunk 0 is world chunk `origin_chunk`.
    pub fn new_at(chunks: UVec3, origin_chunk: IVec3) -> Self {
        let dims = chunks.to_array().map(|c| c as usize * STRIDE + 2 * APRON);
        Terrain {
            chunks,
            origin_chunk,
            dims,
            samples: vec![Sample::AIR; dims[0] * dims[1] * dims[2]],
        }
    }

    /// World chunk of local chunk 0.
    pub fn origin_chunk(&self) -> IVec3 {
        self.origin_chunk
    }

    /// World sample of local sample 0.
    pub fn origin(&self) -> IVec3 {
        self.origin_chunk * STRIDE as i32
    }

    pub fn chunks(&self) -> UVec3 {
        self.chunks
    }

    /// Samples per axis.
    pub fn dims(&self) -> [usize; 3] {
        self.dims
    }

    pub fn index(&self, x: usize, y: usize, z: usize) -> usize {
        x + self.dims[0] * (y + self.dims[1] * z)
    }

    pub fn get(&self, x: usize, y: usize, z: usize) -> Sample {
        self.samples[self.index(x, y, z)]
    }

    /// The sample at signed coordinates, or `None` outside the world.
    pub fn get_i(&self, p: IVec3) -> Option<Sample> {
        let in_range = |v: i32, d: usize| v >= 0 && (v as usize) < d;
        (in_range(p.x, self.dims[0]) && in_range(p.y, self.dims[1]) && in_range(p.z, self.dims[2]))
            .then(|| self.get(p.x as usize, p.y as usize, p.z as usize))
    }

    pub fn set(&mut self, x: usize, y: usize, z: usize, s: Sample) {
        let i = self.index(x, y, z);
        self.samples[i] = s;
    }

    pub fn samples(&self) -> &[Sample] {
        &self.samples
    }

    pub fn samples_mut(&mut self) -> &mut [Sample] {
        &mut self.samples
    }

    /// World-space offset of chunk `c`'s mesh.
    pub fn chunk_origin(c: UVec3) -> Vec3 {
        (c * STRIDE as u32).as_vec3()
    }

    /// A copy of chunk `c`'s buffer, apron included.
    pub fn chunk_buffer(&self, c: UVec3) -> VoxelBuffer {
        let o = (c * STRIDE as u32).to_array().map(|v| v as usize);
        let mut samples = Vec::with_capacity(CHUNK.pow(3));
        for z in 0..CHUNK {
            for y in 0..CHUNK {
                let start = self.index(o[0], o[1] + y, o[2] + z);
                samples.extend_from_slice(&self.samples[start..start + CHUNK]);
            }
        }
        VoxelBuffer::from_samples(samples, CHUNK)
    }

    /// Every chunk whose buffer contains a sample in `min..=max`.
    pub fn chunks_containing(&self, min: IVec3, max: IVec3) -> Vec<UVec3> {
        let mut out = Vec::new();
        for z in 0..self.chunks.z {
            for y in 0..self.chunks.y {
                for x in 0..self.chunks.x {
                    let c = UVec3::new(x, y, z);
                    let lo = (c * STRIDE as u32).as_ivec3();
                    let hi = lo + IVec3::splat(CHUNK as i32 - 1);
                    if lo.cmple(max).all() && hi.cmpge(min).all() {
                        out.push(c);
                    }
                }
            }
        }
        out
    }

    /// Trilinearly interpolated density at a world point; 0 outside.
    pub fn density_at(&self, p: Vec3) -> f32 {
        let base = p.floor();
        let f = p - base;
        let b = base.as_ivec3();
        let mut sum = 0.0;
        for i in 0..8 {
            let o = IVec3::new(i & 1, i >> 1 & 1, i >> 2 & 1);
            let w = (if o.x == 1 { f.x } else { 1.0 - f.x })
                * (if o.y == 1 { f.y } else { 1.0 - f.y })
                * (if o.z == 1 { f.z } else { 1.0 - f.z });
            sum += w * self.get_i(b + o).map_or(0.0, |s| s.density() as f32);
        }
        sum
    }

    /// The first point along a ray where the field turns solid, refined to
    /// the crossing. Steps a quarter sample at a time.
    pub fn raycast(&self, origin: Vec3, dir: Vec3, max: f32) -> Option<Vec3> {
        let dir = dir.normalize();
        let step = 0.25;
        let mut prev_t = 0.0;
        let mut prev = self.density_at(origin);
        let mut t = step;
        while t <= max {
            let d = self.density_at(origin + dir * t);
            if d > CROSSING && prev <= CROSSING {
                let k = (CROSSING - prev) / (d - prev);
                return Some(origin + dir * (prev_t + k * (t - prev_t)));
            }
            prev = d;
            prev_t = t;
            t += step;
        }
        None
    }

    /// Whether the sample at `p` is solid; outside the world is not.
    pub fn solid(&self, p: IVec3) -> bool {
        self.get_i(p).is_some_and(|s| s.density() > ISO)
    }
}
