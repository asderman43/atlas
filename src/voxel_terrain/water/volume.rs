//! Drawing the water as a volume (`docs/volume-water.md` "Drawing"):
//! marching cubes (flying edges) over the water's amounts, per window
//! chunk, over the same 64³ buffers at stride 60 as the terrain, so chunks
//! meet seamlessly.
//!
//! [`WaterGrid`] holds, per window sample, the value drawn (the still
//! amount or the river's level, the larger, `0..=8`) and whether it moves
//! or falls; it is kept up to date from the sims' changes, and marks the
//! chunks whose buffers hold a changed sample dirty.

use bevy::{
    asset::RenderAssetUsages,
    math::{IVec3, UVec3, Vec3},
    prelude::Mesh,
    render::mesh::{Indices, PrimitiveTopology},
};

use super::{
    rivers::Rivers,
    sim::Water,
    still::{StillWater, FULL},
};
use crate::voxel_terrain::{
    isosurface::{
        flying_edges::{self, APRON},
        Material, Sample, VoxelBuffer,
    },
    world::terrain::{Terrain, CHUNK, STRIDE},
};

/// The flag of a sample whose water moves (a river).
pub const MOVING: u8 = 1;
/// The flag of a sample whose water falls.
pub const FALLING: u8 = 2;

/// What world sample `c` shows: the still amount or the river's level,
/// the larger, and its flags.
pub fn drawn(still: &StillWater, rivers: &Rivers, c: IVec3) -> (u8, u8) {
    let flags = match rivers.get(c) {
        Water::None => 0,
        Water::Falling => MOVING | FALLING,
        _ => MOVING,
    };
    (still.get(c).max(rivers.level(c)), flags)
}

/// The density drawn for an amount `a` (`0..=8`): the surface lies `a/8`
/// up the sample's cell, which spans half a sample either side of it
/// (full water reaches half way to the sample above).
pub fn density(a: u8) -> u8 {
    if a == 0 {
        return 0;
    }
    let f = a.min(FULL) as f32 / FULL as f32;
    let v = if f >= 0.5 { 0.5 / (1.5 - f) } else { 1.0 - 0.5 / (f + 0.5) };
    (v * 255.0).round().clamp(1.0, 255.0) as u8
}

/// The ground the water is drawn on, in its local samples (outside it
/// counts as ground).
pub trait Ground {
    fn dims(&self) -> [usize; 3];
    fn solid(&self, c: IVec3) -> bool;
    /// World position of local sample 0.
    fn origin(&self) -> IVec3 {
        IVec3::ZERO
    }
}

impl Ground for Terrain {
    fn dims(&self) -> [usize; 3] {
        Terrain::dims(self)
    }
    fn solid(&self, c: IVec3) -> bool {
        self.get_i(c).is_none_or(|s| s.is_solid())
    }
    fn origin(&self) -> IVec3 {
        Terrain::origin(self)
    }
}

impl Ground for VoxelBuffer {
    fn dims(&self) -> [usize; 3] {
        [self.size(); 3]
    }
    fn solid(&self, c: IVec3) -> bool {
        let n = self.size() as i32;
        !(c.cmpge(IVec3::ZERO).all() && c.cmplt(IVec3::splat(n)).all()) || self.get(c.x as usize, c.y as usize, c.z as usize).is_solid()
    }
}

/// The water drawn, per window sample (window-local).
pub struct WaterGrid {
    dims: [usize; 3],
    values: Vec<u8>,
    flags: Vec<u8>,
    /// Window chunks to remesh.
    dirty: Vec<bool>,
    chunks: UVec3,
}

impl WaterGrid {
    /// A grid over `ground`'s samples, meshed in chunks laid as the
    /// window's (64³ buffers at stride 60).
    pub fn new(ground: &impl Ground) -> Self {
        let dims = ground.dims();
        let n = dims[0] * dims[1] * dims[2];
        let chunks = UVec3::from_array(dims.map(|d| (d.saturating_sub(2 * APRON) as u32).div_ceil(STRIDE as u32).max(1)));
        WaterGrid { dims, values: vec![0; n], flags: vec![0; n], dirty: vec![false; (chunks.x * chunks.y * chunks.z) as usize], chunks }
    }

    fn index(&self, c: IVec3) -> Option<usize> {
        let d = self.dims;
        (c.cmpge(IVec3::ZERO).all() && (c.x as usize) < d[0] && (c.y as usize) < d[1] && (c.z as usize) < d[2])
            .then(|| c.x as usize + d[0] * (c.y as usize + d[1] * c.z as usize))
    }

    pub fn value(&self, c: IVec3) -> u8 {
        self.index(c).map_or(0, |i| self.values[i])
    }

    pub fn flags(&self, c: IVec3) -> u8 {
        self.index(c).map_or(0, |i| self.flags[i])
    }

    /// Sets local sample `c`; marks the chunks drawing it dirty if it
    /// changed.
    pub fn set(&mut self, c: IVec3, value: u8, flags: u8) {
        let Some(i) = self.index(c) else { return };
        if self.values[i] == value && self.flags[i] == flags {
            return;
        }
        self.values[i] = value;
        self.flags[i] = flags;
        self.touch(c, c);
    }

    /// Marks dirty every chunk whose buffer holds a sample within one of
    /// `min..=max` (its neighbours feed the ground's values and normals).
    pub fn touch(&mut self, min: IVec3, max: IVec3) {
        let (s, n) = (STRIDE as i32, CHUNK as i32);
        let lo = (min - 2 - IVec3::splat(n - 1)).map(|v| v.div_euclid(s) + (v.rem_euclid(s) != 0) as i32).max(IVec3::ZERO);
        let hi = ((max + 2).map(|v| v.div_euclid(s))).min(self.chunks.as_ivec3() - 1);
        for z in lo.z..=hi.z {
            for y in lo.y..=hi.y {
                for x in lo.x..=hi.x {
                    let k = (x + self.chunks.x as i32 * (y + self.chunks.y as i32 * z)) as usize;
                    self.dirty[k] = true;
                }
            }
        }
    }

    /// Marks chunk `k` dirty.
    pub fn mark(&mut self, k: UVec3) {
        let c = self.chunks;
        self.dirty[(k.x + c.x * (k.y + c.y * k.z)) as usize] = true;
    }

    pub fn touch_all(&mut self) {
        self.dirty.fill(true);
    }

    /// The dirty chunks, cleared.
    pub fn take_dirty(&mut self) -> Vec<UVec3> {
        let c = self.chunks;
        let mut out = Vec::new();
        for (k, d) in self.dirty.iter_mut().enumerate() {
            if std::mem::take(d) {
                let k = k as u32;
                out.push(UVec3::new(k % c.x, k / c.x % c.y, k / (c.x * c.y)));
            }
        }
        out
    }

    pub fn chunks(&self) -> UVec3 {
        self.chunks
    }

    /// Whether the buffer of chunk `k` holds any water.
    fn any_in(&self, k: UVec3) -> bool {
        let o = (k * STRIDE as u32).as_ivec3();
        for z in 0..CHUNK as i32 {
            for y in 0..CHUNK as i32 {
                let Some(i) = self.index(o + IVec3::new(0, y, z)) else { continue };
                let end = (i + CHUNK).min(self.values.len());
                if self.values[i..end].iter().any(|&v| v != 0) {
                    return true;
                }
            }
        }
        false
    }

    /// The water's density buffer for chunk `k`: wet open samples by their
    /// value; ground samples under water full, and ground beside water at
    /// the highest value round it, so the surface runs on into the ground.
    pub fn buffer(&self, ground: &impl Ground, k: UVec3) -> VoxelBuffer {
        let o = (k * STRIDE as u32).as_ivec3();
        let solid = |c: IVec3| ground.solid(c);
        VoxelBuffer::from_fn(CHUNK, |x, y, z| {
            let c = o + IVec3::new(x as i32, y as i32, z as i32);
            let v = self.value(c);
            let d = if !solid(c) {
                density(v)
            } else if self.value(c + IVec3::Y) > 0 {
                255
            } else {
                let m = [IVec3::X, IVec3::NEG_X, IVec3::NEG_Y, IVec3::Z, IVec3::NEG_Z].iter().map(|&d| self.value(c + d)).max().unwrap_or(0);
                density(m)
            };
            Sample::new(d, if d > 127 { Material::Grass } else { Material::Air })
        })
    }

    /// The wettest sample at the ends of the grid edge `p` lies on (chunk
    /// `o`'s buffer coordinates), else round them: what a vertex shows.
    fn wettest(&self, ground: &impl Ground, p: IVec3, q: IVec3) -> IVec3 {
        let open = |c: IVec3| !ground.solid(c);
        let best = |cs: &mut dyn Iterator<Item = IVec3>| cs.max_by_key(|&c| (self.value(c), open(c) as u8));
        let ends = best(&mut [p, q].into_iter()).unwrap_or(p);
        if self.value(ends) > 0 {
            return ends;
        }
        const AROUND: [IVec3; 6] = [IVec3::X, IVec3::NEG_X, IVec3::Y, IVec3::NEG_Y, IVec3::Z, IVec3::NEG_Z];
        best(&mut [p, q].into_iter().flat_map(|e| AROUND.map(|d| e + d))).filter(|&c| self.value(c) > 0).unwrap_or(ends)
    }

    /// The mesh of chunk `k`'s water (world positions), or `None` where it
    /// has none. `flow(c)`: which way the water at local sample `c` runs.
    pub fn mesh(&self, ground: &impl Ground, k: UVec3, flow: impl Fn(IVec3) -> Vec3) -> Option<Mesh> {
        if !self.any_in(k) {
            return None;
        }
        let buffer = self.buffer(ground, k);
        let surface = flying_edges::mesh_chunk(&buffer);
        if surface.is_empty() {
            return None;
        }
        let o = (k * STRIDE as u32).as_ivec3();
        let world = ground.origin().as_vec3() + o.as_vec3();
        let n = surface.positions.len();
        let (mut uv0, mut uv1, mut colors, mut normals) = (Vec::with_capacity(n), Vec::with_capacity(n), Vec::with_capacity(n), Vec::with_capacity(n));
        for (p, normal) in surface.positions.iter().zip(&surface.normals) {
            let (a, b) = (o + p.floor().as_ivec3(), o + p.ceil().as_ivec3());
            let c = self.wettest(ground, a, b);
            let f = self.flags(c);
            let below_open = !ground.solid(c - IVec3::Y) && self.value(c - IVec3::Y) < FULL;
            let falling = f & FALLING != 0 || (f & MOVING == 0 && below_open);
            let run = if falling { Vec3::NEG_Y } else { flow(c) };
            let n = normal.normalize_or(Vec3::Y);
            let steep = 1.0 - smoothstep(0.35, 0.85, n.y.abs());
            uv0.push([run.x, run.z]);
            uv1.push([run.y, 0.0]);
            let moving = if f & MOVING != 0 || falling { 1.0 } else { 0.0 };
            colors.push([if falling { 1.0 } else { steep }, moving, 0.0, 1.0]);
            normals.push(n.to_array());
        }
        let positions: Vec<[f32; 3]> = surface.positions.iter().map(|p| (*p + world).to_array()).collect();
        Some(
            Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default())
                .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
                .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
                .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uv0)
                .with_inserted_attribute(Mesh::ATTRIBUTE_UV_1, uv1)
                .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, colors)
                .with_inserted_indices(Indices::U32(surface.indices)),
        )
    }
}

fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::voxel_terrain::isosurface::{flying_edges::crossing_t, CROSSING};

    #[test]
    fn the_surface_lies_at_the_amount() {
        // Over full water (density 255), an amount a's surface is a/8 up
        // the cell from half a sample under it.
        for a in 1..=FULL {
            let d = density(a);
            let top = if d as f32 > CROSSING {
                // This sample is inside: the surface is between it and air.
                crossing_t(d, 0)
            } else {
                crossing_t(255, d) - 1.0
            };
            let want = a as f32 / FULL as f32 - 0.5;
            assert!((top - want).abs() < 0.01, "amount {a}: surface at {top}, want {want}");
        }
    }
}
