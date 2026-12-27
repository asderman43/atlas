//! A mesh as the graphics card gets it: 24 bytes a vertex and 16-bit indices where they fit.
//! The game only puts a [`Packed`] into its own mesh type (`src/render/terrain/material.rs`).

use bevy_math::Vec3;
use bevy_platform::collections::HashMap;

use crate::{occlusion::occlude, sky::Sky, sun, Masks, Surface};

/// Three a triangle.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Indexes {
    U16(Vec<u16>),
    U32(Vec<u32>),
}

impl Indexes {
    pub fn len(&self) -> usize {
        match self {
            Indexes::U16(v) => v.len(),
            Indexes::U32(v) => v.len(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn iter(&self) -> impl Iterator<Item = usize> + '_ {
        (0..self.len()).map(|i| match self {
            Indexes::U16(v) => v[i] as usize,
            Indexes::U32(v) => v[i] as usize,
        })
    }
}

/// The vertices' parts run side by side.
#[derive(Clone, Debug, PartialEq)]
pub struct Packed {
    pub positions: Vec<[f32; 3]>,
    /// The smooth normal in xyz, a flat vertex's too ([`Surface::gradients`]): the sides of the
    /// textures are blended by it. w: the sky light, less its ambient occlusion, as 1 to 127, negative for a flat vertex,
    /// whose triangles take their face's normal.
    pub normals: Vec<[i8; 4]>,
    /// How much of each material, channels 0 to 3 and 4 to 6. The last byte of the second is no
    /// weight: moss, channel 7, is what the others leave of 1. It holds two lights of four bits
    /// each, 0 to 15 ([`sun_torch`]): low, `s`, how much of the sun reaches the vertex
    /// ([`crate::sun`]); high, `t`, torch light (0 but by [`Packed::torch_by`]: the graphics card writes it).
    pub weights: [Vec<[u8; 4]>; 2],
    pub indexes: Indexes,
    /// The box round the positions.
    pub bounds: (Vec3, Vec3),
}

/// Full light in a normal's w.
pub(crate) const FULL: i8 = 127;

/// Light (0 to 1) as a normal's w has it.
pub(crate) fn light(light: f32) -> i8 {
    1 + (light.clamp(0.0, 1.0) * 126.0).round() as i8
}

/// A smooth normal with its light, negative for a flat vertex.
pub(crate) fn smooth(normal: Vec3, light: i8) -> [i8; 4] {
    let [x, y, z] = normal.to_array().map(|v| (v.clamp(-1.0, 1.0) * 127.0).round() as i8);
    [x, y, z, light]
}

/// The last byte of a vertex's second weights: sun `s` in the low four bits, torch light `t` in
/// the high ones.
pub(crate) fn sun_torch(s: u8, t: u8) -> u8 {
    debug_assert!(s <= sun::FULL && t <= 15, "sun {s}, torch {t}: four bits each");
    s | t << 4
}

/// Whether a normal is that of a face, near enough for the vertex to count as flat.
pub(crate) const SAME: f32 = 0.9999;

impl Packed {
    pub fn triangle_count(&self) -> usize {
        self.indexes.len() / 3
    }

    pub fn is_empty(&self) -> bool {
        self.indexes.is_empty()
    }

    /// Lights every vertex by the sky light of its node, occluded as `sky` says.
    pub fn light(&mut self, masks: &Masks, sky: &Sky) {
        self.light_by(masks, sky.occlusion(), |p| sky.at(masks, p));
    }

    /// Lights every vertex by the light (0 to 1) `at` gives at its place, occluded with this
    /// strength ([`Sky::occluding`]).
    pub fn light_by(&mut self, masks: &Masks, occlusion: f32, at: impl Fn(Vec3) -> f32) {
        for (n, p) in self.normals.iter_mut().zip(&self.positions) {
            let l = light(at(Vec3::from(*p)));
            n[3] = if n[3] < 0 { -l } else { l };
            occlude(masks, occlusion, Vec3::from(*p), n);
        }
    }

    /// Gives every vertex the torch light (0 to 1) `at` gives at its place.
    pub fn torch_by(&mut self, at: impl Fn(Vec3) -> f32) {
        for (w, p) in self.weights[1].iter_mut().zip(&self.positions) {
            w[3] = sun_torch(w[3] & 15, (at(Vec3::from(*p)) * 15.0).round() as u8);
        }
    }

    /// `s` of vertex `v`, 0 to [`sun::FULL`].
    pub fn sun(&self, v: usize) -> u8 {
        self.weights[1][v][3] & 15
    }

    /// Torch light at vertex `v`, 0 to 15.
    pub fn torch(&self, v: usize) -> u8 {
        self.weights[1][v][3] >> 4
    }

    /// Everything about vertex `v`, as bits.
    pub fn vertex(&self, v: usize) -> [u32; 6] {
        let [x, y, z] = self.positions[v].map(f32::to_bits);
        [x, y, z, u32::from_le_bytes(self.normals[v].map(|n| n as u8)), u32::from_le_bytes(self.weights[0][v]), u32::from_le_bytes(self.weights[1][v])]
    }

    /// Packs a surface, `light` (0 to 1) giving the sky light at a point and `sun` (0 to 1) its
    /// `s`; `None` if it has no triangles. A vertex whose normal is the face normal of every triangle using it is a
    /// flat-shaded corner: copies of it at one position with the same weights become one.
    pub fn of_surface(surface: &Surface, light: impl Fn(Vec3) -> f32, sun: impl Fn(Vec3) -> f32) -> Option<Packed> {
        let Surface { positions, normals, gradients, weights, indices } = surface;
        if indices.is_empty() {
            return None;
        }
        let face = |t: &[u32]| {
            let [a, b, c] = [0, 1, 2].map(|i| positions[t[i] as usize]);
            (b - a).cross(c - a).normalize_or_zero()
        };
        let mut flat = vec![true; positions.len()];
        for t in indices.as_chunks::<3>().0 {
            let f = face(t);
            for &v in t {
                flat[v as usize] &= normals[v as usize].dot(f) > SAME;
            }
        }
        let unorm = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        let mut remap = vec![u32::MAX; positions.len()];
        let mut welded: HashMap<([u32; 3], [u8; 8]), u32> = HashMap::default();
        let (mut pos, mut nor, mut wei, mut wei2) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        for v in 0..positions.len() {
            let w = weights[v].map(unorm);
            if flat[v] {
                let key = (positions[v].to_array().map(f32::to_bits), w);
                if let Some(&i) = welded.get(&key) {
                    remap[v] = i;
                    continue;
                }
                welded.insert(key, pos.len() as u32);
            }
            remap[v] = pos.len() as u32;
            pos.push(positions[v].to_array());
            let l = self::light(light(positions[v]));
            nor.push(smooth(gradients[v], if flat[v] { -l } else { l }));
            wei.push([w[0], w[1], w[2], w[3]]);
            wei2.push([w[4], w[5], w[6], sun_torch(sun::steps(sun(positions[v])), 0)]);
        }
        let indexes = if pos.len() <= u16::MAX as usize + 1 {
            Indexes::U16(indices.iter().map(|&i| remap[i as usize] as u16).collect())
        } else {
            Indexes::U32(indices.iter().map(|&i| remap[i as usize]).collect())
        };
        let bounds = positions.iter().fold((Vec3::INFINITY, Vec3::NEG_INFINITY), |(lo, hi), &p| (lo.min(p), hi.max(p)));
        Some(Packed { positions: pos, normals: nor, weights: [wei, wei2], indexes, bounds })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sun_and_torch_share_a_byte_and_come_apart() {
        for (s, t) in (0..=15).flat_map(|s| (0..=15).map(move |t| (s, t))) {
            let p = Packed { positions: vec![[0.0; 3]], normals: vec![[0; 4]], weights: [vec![[0; 4]], vec![[0, 0, 0, sun_torch(s, t)]]], indexes: Indexes::U16(Vec::new()), bounds: (Vec3::ZERO, Vec3::ZERO) };
            assert_eq!((p.sun(0), p.torch(0)), (s, t));
        }
        for s in 0..=sun::FULL {
            assert_eq!(sun::steps(s as f32 / sun::FULL as f32), s);
        }
    }
}
