//! A patch straight in the graphics card's format: what
//! [`Packed::of_surface`](crate::Packed::of_surface) makes of [`add_patch`](super::add_patch)'s,
//! number for number.

use std::cell::RefCell;

use bevy_math::Vec3;

use atlas_voxel::VoxelBuffer;

use crate::{packed::{smooth, Indexes, FULL, SAME}, Packed};

use super::{each_triangle, Sheet};

/// Where vertices are looked for by what they are: numbers, one more than the vertex', 0 for
/// none. A power of two, more than twice as many as there can be.
#[derive(Default)]
struct Found {
    places: Vec<u32>,
    /// Per vertex, its position's bits and its material's channel, 0 for a vertex not to be
    /// found again.
    keys: Vec<[u32; 4]>,
}

thread_local!(static FOUND: RefCell<Found> = RefCell::default());

/// The patch on face `face` of `buffer`'s node, as [`add_patch`](super::add_patch) has it;
/// `None` if it is empty. In full light: [`Packed::light`] gives it its node's.
pub fn packed_patch(buffer: &VoxelBuffer, face: usize, coarse: &Sheet) -> Option<Packed> {
    let fine = Sheet::of_face(buffer, face);
    let mut out = Packed { positions: Vec::new(), normals: Vec::new(), weights: [Vec::new(), Vec::new()], indexes: Indexes::U16(Vec::new()), bounds: (Vec3::INFINITY, Vec3::NEG_INFINITY) };
    let mut indexes: Vec<u32> = Vec::new();
    FOUND.with_borrow_mut(|found| {
        found.start();
        each_triangle(&fine, coarse, buffer.size(), face, |tri, normal, solid| {
            // Slivers may have no normal of their own, or another: these keep the patch's.
            let [a, b, c] = tri;
            let flat = normal.dot((b - a).cross(c - a).normalize_or_zero()) > SAME;
            let channel = solid.material().channel();
            for p in tri {
                out.bounds = (out.bounds.0.min(p), out.bounds.1.max(p));
                let new = out.positions.len() as u32;
                let v = if flat { found.find(p, channel, new) } else { found.keys.push([0; 4]); new };
                indexes.push(v);
                if v < new {
                    continue;
                }
                out.positions.push(p.to_array());
                out.normals.push(smooth(normal, if flat { -FULL } else { FULL }));
                let mut weights = [0; 8];
                if let Some(c) = channel {
                    weights[c] = 255;
                }
                let [a, b, c, d, e, f, g, h] = weights;
                out.weights[0].push([a, b, c, d]);
                out.weights[1].push([e, f, g, h]);
            }
        });
    });
    if indexes.is_empty() {
        return None;
    }
    out.indexes = if out.positions.len() <= u16::MAX as usize + 1 { Indexes::U16(indexes.iter().map(|&i| i as u16).collect()) } else { Indexes::U32(indexes) };
    Some(out)
}

impl Found {
    fn start(&mut self) {
        self.keys.clear();
        self.places.clear();
        self.places.resize(1 << 11, 0);
    }

    /// The flat vertex at `p` of that material, `new` if there is none yet: then it is that.
    fn find(&mut self, p: Vec3, channel: Option<usize>, new: u32) -> u32 {
        if 2 * self.keys.len() >= self.places.len() {
            let room = 4 * self.places.len();
            self.places.clear();
            self.places.resize(room, 0);
            for (v, key) in self.keys.iter().enumerate().filter(|(_, k)| k[3] != 0) {
                let mut at = Self::place(key, room);
                while self.places[at] != 0 {
                    at = (at + 1) % room;
                }
                self.places[at] = v as u32 + 1;
            }
        }
        let [x, y, z] = p.to_array().map(f32::to_bits);
        let key = [x, y, z, 1 + channel.map_or(8, |c| c as u32)];
        let mut at = Self::place(&key, self.places.len());
        loop {
            match self.places[at] {
                0 => break,
                v if self.keys[v as usize - 1] == key => return v - 1,
                _ => at = (at + 1) % self.places.len(),
            }
        }
        self.places[at] = new + 1;
        self.keys.push(key);
        new
    }

    fn place(key: &[u32; 4], room: usize) -> usize {
        let mixed = key.iter().fold(0u64, |h, &k| (h.rotate_left(25) ^ k as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15));
        (mixed >> 32) as usize & (room - 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{test_maps, transition::add_patch, Surface};
    use atlas_voxel::{Material, Sample, CHUNK};

    /// Slopes and noise on both sides, few corners and enough to make the table grow, one
    /// material and many.
    #[test]
    fn a_patch_is_the_plain_one_packed() {
        for size in [CHUNK, 64] {
            let noise = test_maps::pseudo_random(size, 3);
            let hills = test_maps::hills(size, Material::Grass);
            let ball = test_maps::sphere(size, size as f32 / 2.0 - 2.5, Material::Stone);
            let coarse_of = |b: &VoxelBuffer, face: usize| {
                let fine = Sheet::of_face(b, face);
                let n = fine.n.div_ceil(2);
                let shifted = |u: usize| (2 * u + 1).min(fine.n - 1);
                Sheet { n, samples: (0..n * n).map(|i| fine.get(shifted(i % n), 2 * (i / n))).collect() }
            };
            let air = test_maps::filled(size, Sample::AIR);
            let mut patches = 0;
            for (name, fine, other) in [("hills", &hills, &hills), ("ball", &ball, &ball), ("noise", &noise, &noise), ("noise on hills", &hills, &noise), ("hills on air", &air, &hills)] {
                for face in 0..6 {
                    let coarse = coarse_of(other, face);
                    let mut surface = Surface::default();
                    add_patch(&mut surface, fine, face, &coarse);
                    let want = Packed::of_surface(&surface, |_| 1.0);
                    let got = packed_patch(fine, face, &coarse);
                    assert!(got == want, "{size} a side, {name}, face {face}: {:?} triangles, {:?} in the plain one, or other vertices", got.map(|g| g.triangle_count()), want.map(|w| w.triangle_count()));
                    patches += got.is_some() as usize;
                }
            }
            assert!(patches > 15, "{size} a side: only {patches} patches had anything to compare");
        }
    }
}
