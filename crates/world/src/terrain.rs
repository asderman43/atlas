//! The world's voxel samples, and how they are cut into chunk buffers.

use bevy_math::prelude::*;

use atlas_voxel::{chunk_stride, density_from_distance, Material, Sample, VoxelBuffer, APRON, CROSSING, ISO};

pub use atlas_voxel::{CHUNK, VOXEL};

/// Sample stride between chunk buffers: each chunk owns this many cells per
/// axis.
pub const STRIDE: usize = chunk_stride(CHUNK);

/// A level-0 chunk's side, in world units.
pub const CHUNK_UNITS: i32 = STRIDE as i32 * VOXEL;

/// World units from `index · CHUNK_UNITS` to a level-0 chunk's first owned
/// sample, on each axis: chunk `c` owns the world box from
/// `c · CHUNK_UNITS + ORIGIN`.
pub const ORIGIN: i32 = 2;

// Every sample of every level lies at a multiple of `VOXEL`.
const _: () = assert!(ORIGIN % VOXEL == 0 && CHUNK_UNITS % VOXEL == 0);

/// The window's samples, in one dense X-major grid.
///
/// The window spans `chunks * STRIDE + 2 * APRON` samples per axis, [`VOXEL`]
/// world units apart, sample 0 at the world place [`origin`](Self::origin).
/// Two spaces: `get`, `set`, `dims`, `index`, `solid` and the boxes `brush`
/// returns are window-local *samples* (local chunk `c` meshes the buffer
/// starting at sample `c * STRIDE`); `density_at`, `raycast`, `brush` and
/// `brush_fits` take *world* points and lengths.
#[cfg_attr(feature = "ecs", derive(bevy_ecs::prelude::Resource))]
#[derive(Clone, Debug)]
pub struct Terrain {
    chunks: UVec3,
    origin_chunk: IVec3,
    dims: [usize; 3],
    /// Shared copy-on-write: a clone (a save's snapshot) costs nothing
    /// until one of the two is written.
    samples: std::sync::Arc<Vec<Sample>>,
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
            samples: std::sync::Arc::new(vec![Sample::AIR; dims[0] * dims[1] * dims[2]]),
        }
    }

    /// World chunk of local chunk 0.
    pub fn origin_chunk(&self) -> IVec3 {
        self.origin_chunk
    }

    /// World place of sample 0.
    pub fn origin(&self) -> IVec3 {
        self.origin_chunk * CHUNK_UNITS + ORIGIN - APRON as i32 * VOXEL
    }

    /// World place of sample `s`.
    pub fn world_of(&self, s: IVec3) -> IVec3 {
        self.origin() + s * VOXEL
    }

    /// The sample at world place `p`, which lies on the samples' lattice.
    pub fn sample_of(&self, p: IVec3) -> IVec3 {
        let from = p - self.origin();
        debug_assert!(from.rem_euclid(IVec3::splat(VOXEL)) == IVec3::ZERO, "{p} is between samples");
        from / VOXEL
    }

    /// The world box from the first to the last sample of the sample box
    /// `min..=max`.
    pub fn world_box(&self, min: IVec3, max: IVec3) -> (IVec3, IVec3) {
        (self.world_of(min), self.world_of(max))
    }

    /// A world point in samples.
    fn to_samples(&self, p: Vec3) -> Vec3 {
        (p - self.origin().as_vec3()) / VOXEL as f32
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
        std::sync::Arc::make_mut(&mut self.samples)[i] = s;
    }

    pub fn samples(&self) -> &[Sample] {
        &self.samples
    }

    pub fn samples_mut(&mut self) -> &mut [Sample] {
        std::sync::Arc::make_mut(&mut self.samples).as_mut_slice()
    }

    /// World place of sample 0 of chunk `c`'s buffer, in a window at the
    /// world origin: where its mesh goes.
    pub fn chunk_origin(c: UVec3) -> Vec3 {
        (c.as_ivec3() * CHUNK_UNITS + ORIGIN - APRON as i32 * VOXEL).as_vec3()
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

    /// Every local chunk whose buffer contains a sample of the sample box
    /// `min..=max`.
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
        self.density_among(self.to_samples(p))
    }

    /// [`density_at`](Self::density_at) a point in samples.
    fn density_among(&self, p: Vec3) -> f32 {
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

    /// The first world point along a world ray, `max` units at most, where
    /// the field turns solid, refined to the crossing. Steps a quarter sample
    /// at a time.
    pub fn raycast(&self, origin: Vec3, dir: Vec3, max: f32) -> Option<Vec3> {
        let dir = dir.normalize();
        let (from, max) = (self.to_samples(origin), max / VOXEL as f32);
        let step = 0.25;
        let mut prev_t = 0.0;
        let mut prev = self.density_among(from);
        let mut t = step;
        while t <= max {
            let d = self.density_among(from + dir * t);
            if d > CROSSING && prev <= CROSSING {
                let k = (CROSSING - prev) / (d - prev);
                let hit = from + dir * (prev_t + k * (t - prev_t));
                return Some(self.origin().as_vec3() + hit * VOXEL as f32);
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

/// How far from its centre a brush of `radius` samples changes samples, in
/// samples.
fn brush_reach(radius: f32) -> f32 {
    radius + 2.0
}

/// Whether a brush of `radius` at `centre` lies wholly in `terrain`: past
/// its edge [`brush`] cuts the sphere off flat.
pub fn brush_fits(terrain: &Terrain, centre: Vec3, radius: f32) -> bool {
    let (centre, reach) = (terrain.to_samples(centre), brush_reach(radius / VOXEL as f32));
    let last = IVec3::from_array(terrain.dims().map(|d| d as i32 - 1));
    (centre - reach).floor().as_ivec3().cmpge(IVec3::ZERO).all() && (centre + reach).ceil().as_ivec3().cmple(last).all()
}

/// Applies a sphere brush: `dig` carves, otherwise fills with `material`.
///
/// Each sample moves toward the sphere's density by at most `strength`
/// density units, scaled by a falloff from 1 at the centre to 0 a ramp
/// beyond the radius. Called every frame with `rate × dt`, the surface grows
/// or shrinks smoothly instead of in stamps; [`S_MAX`](atlas_voxel::S_MAX) stamps at once.
/// `centre` and `radius` are in the world. Returns the *sample* box it touched
/// ([`Terrain::world_box`] turns it into a world one).
pub fn brush(terrain: &mut Terrain, centre: Vec3, radius: f32, dig: bool, material: Material, strength: f32) -> (IVec3, IVec3) {
    let dims = IVec3::from_array(terrain.dims().map(|d| d as i32));
    let (centre, radius) = (terrain.to_samples(centre), radius / VOXEL as f32);
    let reach = brush_reach(radius);
    let min = (centre - Vec3::splat(reach)).floor().as_ivec3().max(IVec3::ZERO);
    let max = (centre + Vec3::splat(reach)).ceil().as_ivec3().min(dims - IVec3::ONE);
    for z in min.z..=max.z {
        for y in min.y..=max.y {
            for x in min.x..=max.x {
                let p = IVec3::new(x, y, z);
                let r = (p.as_vec3() - centre).length();
                let falloff = 1.0 - (r / reach).clamp(0.0, 1.0).powi(2);
                let step = (strength * falloff).round() as i32;
                if step <= 0 {
                    continue;
                }
                let inside = radius - r;
                let old = terrain.get(x as usize, y as usize, z as usize);
                let d = old.density() as i32;
                let new = if dig {
                    let target = density_from_distance(-inside) as i32;
                    if target >= d {
                        continue;
                    }
                    old.with_density((d - step).max(target) as u8)
                } else {
                    let target = density_from_distance(inside) as i32;
                    if target <= d {
                        continue;
                    }
                    let n = (d + step).min(target) as u8;
                    // Building over air lays the chosen material; growing
                    // into existing ground keeps its own.
                    if old.is_solid() { old.with_density(n) } else { Sample::new(n, material) }
                };
                terrain.set(x as usize, y as usize, z as usize, new);
            }
        }
    }
    (min, max)
}

#[cfg(test)]
mod tests {
    use super::*;
    use atlas_voxel::S_MAX;

    /// What the first edit costs while the window moves: the samples are shared with the move,
    /// so it copies them. `cargo test --release -p atlas-world first_edit -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn the_first_edit_of_a_move_timed() {
        let mut terrain = Terrain::new(crate::generator::WINDOW_CHUNKS);
        let mut times: Vec<f32> = (0..20)
            .map(|_| {
                let shared = terrain.clone();
                let started = std::time::Instant::now();
                terrain.set(5, 5, 5, Sample::AIR);
                let took = started.elapsed().as_secs_f32() * 1000.0;
                drop(shared);
                took
            })
            .collect();
        times.sort_by(f32::total_cmp);
        println!("{} MB copied in {:.2} ms (middle of 20), worst {:.2}", size_of_val(terrain.samples()) >> 20, times[10], times[19]);
    }

    #[test]
    fn a_brush_over_the_edge_does_not_fit() {
        let terrain = Terrain::new(UVec3::new(1, 1, 1));
        // Places and a radius given in samples, asked in the world.
        let fits = |c: Vec3| brush_fits(&terrain, terrain.origin().as_vec3() + c * VOXEL as f32, 3.0 * VOXEL as f32);
        let far = terrain.dims()[0] as f32 - 6.0;
        assert!(fits(Vec3::splat(5.0)) && fits(Vec3::splat(far)));
        for axis in 0..3 {
            for at in [4.5, far + 0.5] {
                let mut c = Vec3::splat(terrain.dims()[0] as f32 / 2.0 - 2.0);
                c[axis] = at;
                assert!(!fits(c), "{c}");
            }
        }
    }

    #[test]
    fn sample_boxes_and_world_boxes_are_each_others() {
        let terrain = Terrain::new_at(UVec3::new(2, 1, 2), IVec3::new(-3, 1, 2));
        // Sample `APRON` is chunk `origin_chunk`'s first owned one.
        let first = terrain.origin_chunk() * CHUNK_UNITS + ORIGIN;
        assert_eq!(terrain.world_of(IVec3::splat(APRON as i32)), first);
        assert_eq!(terrain.sample_of(first), IVec3::splat(APRON as i32));
        let (lo, hi) = terrain.world_box(IVec3::ONE, IVec3::splat(4));
        assert_eq!(hi - lo, IVec3::splat(3 * VOXEL));
    }

    /// Digging a pit remeshes the chunks it touches, and they still have
    /// a surface.
    #[test]
    fn a_dug_pit_remeshes_its_chunks() {
        let mut terrain = Terrain::new(UVec3::new(2, 1, 2));
        let [nx, ny, nz] = terrain.dims();
        // The seam and the middle of the first chunk, in samples.
        let (seam, mid) = (STRIDE as i32, STRIDE as i32 / 2);
        // A flat floor at 10.4.
        for z in 0..nz {
            for y in 0..ny {
                for x in 0..nx {
                    terrain.set(x, y, z, Sample::new(density_from_distance(10.4 - y as f32), Material::Grass));
                }
            }
        }
        // A pit across the seam between chunks.
        let centre = terrain.world_of(IVec3::new(seam, 8, mid)).as_vec3();
        let (min, max) = brush(&mut terrain, centre, 3.0 * VOXEL as f32, true, Material::Stone, S_MAX as f32);
        let chunks = terrain.chunks_containing(min, max);
        assert!(chunks.len() >= 2, "{chunks:?}");
        for c in &chunks {
            assert!(!atlas_mesh::flying_edges::mesh_chunk(&terrain.chunk_buffer(*c)).is_empty());
        }
        assert!(!terrain.get(seam as usize, 8, mid as usize).is_solid(), "the pit wasn't dug");
    }
}
