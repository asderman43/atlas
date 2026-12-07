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
        flying_edges::{self, crossing_t, APRON},
        Material, Sample, VoxelBuffer, ISO,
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
    density_of(a.min(FULL) as f32 / FULL as f32)
}

/// [`density`] of a share `f` (0..=1) of a full sample.
fn density_of(f: f32) -> u8 {
    if f <= 0.0 {
        return 0;
    }
    let v = if f >= 0.5 { 0.5 / (1.5 - f) } else { 1.0 - 0.5 / (f + 0.5) };
    (v * 255.0).round().clamp(1.0, 255.0) as u8
}

/// The ground the water is drawn on, in its local samples (outside it
/// counts as ground).
pub trait Ground {
    fn dims(&self) -> [usize; 3];
    /// The terrain's density (255 outside).
    fn density(&self, c: IVec3) -> u8;
    fn solid(&self, c: IVec3) -> bool {
        self.density(c) > ISO
    }
    /// World position of local sample 0.
    fn origin(&self) -> IVec3 {
        IVec3::ZERO
    }
}

impl Ground for Terrain {
    fn dims(&self) -> [usize; 3] {
        Terrain::dims(self)
    }
    fn density(&self, c: IVec3) -> u8 {
        self.get_i(c).map_or(255, |s| s.density())
    }
    fn origin(&self) -> IVec3 {
        Terrain::origin(self)
    }
}

impl Ground for VoxelBuffer {
    fn dims(&self) -> [usize; 3] {
        [self.size(); 3]
    }
    fn density(&self, c: IVec3) -> u8 {
        let n = self.size() as i32;
        if c.cmpge(IVec3::ZERO).all() && c.cmplt(IVec3::splat(n)).all() {
            self.get(c.x as usize, c.y as usize, c.z as usize).density()
        } else {
            255
        }
    }
}

/// The amount `a` (0..=8) on the drawn scale (0..=255).
fn scaled(a: u8) -> u8 {
    (a.min(FULL) as u32 * 255 / FULL as u32) as u8
}

/// The least depth drawn over the ground, in samples: thin water shows as a
/// film on it, not under it.
const FILM: f32 = 0.08;

/// How far inside the ground a water vertex that would come out of it is
/// put (a share of the edge), so the two surfaces don't fight.
const UNDER: f32 = 0.04;

/// How quickly the drawn water follows the simulated (per second, as the
/// rate of an exponential approach): the mesh moves every frame, not in a
/// step per water tick.
const EASE: f32 = 14.0;

/// The water drawn, per window sample (window-local).
pub struct WaterGrid {
    dims: [usize; 3],
    /// The simulated amount (0..=8).
    values: Vec<u8>,
    /// The amount drawn (0..=255 for 0..=8 levels), easing toward the
    /// simulated.
    shown: Vec<u8>,
    /// Samples whose drawn density hasn't reached the amount's.
    easing: Vec<usize>,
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
        WaterGrid { dims, values: vec![0; n], shown: vec![0; n], easing: Vec::new(), flags: vec![0; n], dirty: vec![false; (chunks.x * chunks.y * chunks.z) as usize], chunks }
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

    fn shown_at(&self, c: IVec3) -> u8 {
        self.index(c).map_or(0, |i| self.shown[i])
    }

    /// Sets local sample `c`: its drawn density starts easing toward the
    /// new amount's ([`animate`](Self::animate)).
    pub fn set(&mut self, c: IVec3, value: u8, flags: u8) {
        let Some(i) = self.index(c) else { return };
        if self.values[i] == value && self.flags[i] == flags {
            return;
        }
        let was_easing = self.shown[i] != scaled(self.values[i]);
        self.values[i] = value;
        if self.flags[i] != flags {
            self.flags[i] = flags;
            self.touch(c, c);
        }
        if !was_easing && self.shown[i] != scaled(value) {
            self.easing.push(i);
        }
    }

    /// Moves the drawn water `dt` seconds toward the simulated, and marks
    /// the chunks that moved dirty.
    pub fn animate(&mut self, dt: f32) {
        if self.easing.is_empty() {
            return;
        }
        let k = 1.0 - (-EASE * dt).exp();
        let d = self.dims;
        let easing = std::mem::take(&mut self.easing);
        let mut left = Vec::with_capacity(easing.len());
        for i in easing {
            let (from, to) = (self.shown[i] as f32, scaled(self.values[i]) as f32);
            // At least 3 a step, so it arrives.
            let step = (to - from) * k;
            let next = if (to - from).abs() <= 3.0 { to } else { from + step.signum() * step.abs().max(3.0) };
            self.shown[i] = next.round() as u8;
            let c = IVec3::new((i % d[0]) as i32, (i / d[0] % d[1]) as i32, (i / (d[0] * d[1])) as i32);
            self.touch(c, c);
            if self.shown[i] != scaled(self.values[i]) {
                left.push(i);
            }
        }
        self.easing = left;
    }

    /// The drawn water at once at the simulated (no easing).
    pub fn snap(&mut self) {
        for i in std::mem::take(&mut self.easing) {
            self.shown[i] = scaled(self.values[i]);
        }
        self.touch_all();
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
                let end = (i + CHUNK).min(self.shown.len());
                if self.shown[i..end].iter().any(|&v| v != 0) {
                    return true;
                }
            }
        }
        false
    }

    /// The water's densities at open sample `c` and at the ground sample
    /// under it, if there is one. Over water or air, the surface is the
    /// amount's share of the sample's cell up from half a sample under it.
    /// Over ground it is that high, or [`FILM`] over the ground's own
    /// surface if that is higher: thin water lies on the ground, not in it.
    fn column(&self, ground: &impl Ground, c: IVec3) -> (u8, Option<u8>) {
        let f = self.shown_at(c) as f32 / 255.0;
        if f <= 0.0 {
            return (0, None);
        }
        let below = c - IVec3::Y;
        let (dg, dc) = (ground.density(below), ground.density(c));
        if dg <= ISO {
            return (density_of(f), None);
        }
        // The surface's height over sample `c`, in samples (-1..1).
        let floor = crossing_t(dg, dc) - 1.0;
        let h = (f - 0.5).max(floor + FILM.min(f)).min(0.98);
        if h > 0.0 {
            // Between `c` (inside) and the sample over it.
            ((127.5 / (1.0 - h)).min(255.0) as u8, Some(255))
        } else {
            // Between the ground (inside) and `c`: `t` up from the ground.
            let t = 1.0 + h;
            if t >= 0.5 {
                ((255.0 - 127.5 / t).max(0.0) as u8, Some(255))
            } else {
                (0, Some((127.5 / (1.0 - t)).min(255.0) as u8))
            }
        }
    }

    /// The water's density buffer for chunk `k`: open samples by
    /// [`column`](Self::column); ground under water as it says, ground beside
    /// water at the highest round it, so the surface runs on into the ground
    /// (where it would come out again, [`mesh`](Self::mesh) keeps it in).
    pub fn buffer(&self, ground: &impl Ground, k: UVec3) -> VoxelBuffer {
        let o = (k * STRIDE as u32).as_ivec3();
        VoxelBuffer::from_fn(CHUNK, |x, y, z| {
            let c = o + IVec3::new(x as i32, y as i32, z as i32);
            let d = if !ground.solid(c) {
                self.column(ground, c).0
            } else if let (_, Some(d)) = self.column(ground, c + IVec3::Y) {
                d
            } else {
                [IVec3::X, IVec3::NEG_X, IVec3::NEG_Y, IVec3::Z, IVec3::NEG_Z]
                    .iter()
                    .filter(|&&d| !ground.solid(c + d))
                    .map(|&d| self.column(ground, c + d).0)
                    .max()
                    .unwrap_or(0)
            };
            Sample::new(d, if d > ISO { Material::Grass } else { Material::Air })
        })
    }

    /// A water vertex at `p` (local) kept inside the ground: on an edge
    /// between a ground sample and a dry open one, never past the terrain's
    /// own crossing toward the open end. (Water running on into the ground
    /// came out of it where the ground is lower than the water: bumps on
    /// walls, bulges out of slopes.) Edges into wet samples carry the
    /// water's own surface and are left.
    fn keep_in(&self, ground: &impl Ground, p: Vec3) -> Vec3 {
        let a = p.floor();
        let f = p - a;
        let axis = if f.x > 1e-5 { Vec3::X } else if f.y > 1e-5 { Vec3::Y } else if f.z > 1e-5 { Vec3::Z } else { return p };
        let (ia, ib) = (a.as_ivec3(), (a + axis).as_ivec3());
        let (da, db) = (ground.density(ia), ground.density(ib));
        if (da > ISO) == (db > ISO) {
            return p;
        }
        let (s, e, ds, de) = if da > ISO { (a, a + axis, da, db) } else { (a + axis, a, db, da) };
        if self.shown_at(e.as_ivec3()) > 0 {
            return p;
        }
        let terrain = crossing_t(ds, de);
        let water = (p - s).length();
        if water > terrain - UNDER {
            s + (e - s) * (terrain - UNDER).max(0.0)
        } else {
            p
        }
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
        let og = o.as_vec3();
        let positions: Vec<[f32; 3]> = surface.positions.iter().map(|p| (self.keep_in(ground, *p + og) - og + world).to_array()).collect();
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
