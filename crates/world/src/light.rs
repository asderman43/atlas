//! Sky light (`docs/design/caves-and-mountains.md` §3), after Minecraft's: a
//! node's open samples under open sky are fully lit; light spreads from
//! them through open samples, one level less per sample, so a cave mouth
//! glows and fades inward and an overhang is dim beneath. Rock is dark.
//!
//! It is baked per vertex with each node's mesh (`stream.rs`), from the
//! node's own buffer, so it follows edits. This is the plain way, for tests; builds use
//! `atlas_mesh::sky`. Light does not cross node edges here: the graphics card
//! spreads it on from one to the next (`around.rs`).

use std::collections::VecDeque;

use bevy_math::prelude::*;

use atlas_voxel::VoxelBuffer;

/// Full sky light; a level less per sample it spreads.
pub const FULL: u8 = 15;

/// Light per sample of `buffer` (X-major, as its samples): [`FULL`] in open
/// samples with open sky above them, spread from there through open
/// samples, 0 in rock. `open_top`: whether an open sample on the buffer's
/// top face has sky above it (false for a node wholly under the ground).
/// `loss`: levels lost a sample.
pub fn sky_light(buffer: &VoxelBuffer, open_top: bool, loss: u8) -> Vec<u8> {
    let n = buffer.size();
    let index = |x: usize, y: usize, z: usize| x + n * (y + n * z);
    let mut light = vec![0u8; n * n * n];
    let samples = buffer.samples();
    if open_top {
        for z in 0..n {
            for x in 0..n {
                for y in (0..n).rev() {
                    let i = index(x, y, z);
                    if samples[i].is_solid() {
                        break;
                    }
                    light[i] = FULL;
                }
            }
        }
    }
    spread(buffer, &mut light, loss);
    light
}

/// Torch light per sample of `buffer`: [`FULL`] in the open corners of the cells flames are in
/// (which may lie outside), spread as the sky's. As the graphics card does it (`light.wesl`), but
/// within the buffer: for cards that can't.
pub fn torch_light(buffer: &VoxelBuffer, flames: &[IVec3], loss: u8) -> Vec<u8> {
    let n = buffer.size() as i32;
    let mut light = vec![0u8; buffer.samples().len()];
    for flame in flames {
        let corners = |up: i32| {
            (0..8).map(move |i| flame + IVec3::new(i & 1, (i >> 1 & 1) + up, i >> 2)).filter(move |p| p.min_element() >= 0 && p.max_element() < n).map(move |p| (p.x + n * (p.y + n * p.z)) as usize)
        };
        let open = |i: &usize| !buffer.samples()[*i].is_solid();
        // In rock, as coarse samples have the ground otherwise: just under or over it.
        if let Some(up) = [0, -1, 1, -2, 2].into_iter().find(|up| corners(*up).any(|i| open(&i))) {
            corners(up).filter(open).for_each(|i| light[i] = FULL);
        }
    }
    spread(buffer, &mut light, loss);
    light
}

/// Spreads the light there is, breadth first: each step `loss` levels dimmer.
fn spread(buffer: &VoxelBuffer, light: &mut [u8], loss: u8) {
    let (n, samples) = (buffer.size(), buffer.samples());
    // The queue's memory is kept per thread: a build a frame would grow a
    // new one by doubling to a few MB each time.
    thread_local!(static QUEUE: std::cell::RefCell<VecDeque<u32>> = const { std::cell::RefCell::new(VecDeque::new()) });
    let mut queue = QUEUE.with(|q| std::mem::take(&mut *q.borrow_mut()));
    queue.clear();
    queue.extend((0..light.len() as u32).filter(|i| light[*i as usize] > 0));
    let (sy, sz) = (n, n * n);
    while let Some(i) = queue.pop_front() {
        let i = i as usize;
        let l = light[i];
        if l <= loss {
            continue;
        }
        let (x, y, z) = (i % n, i / n % n, i / sz);
        let mut visit = |j: usize| {
            if light[j] < l - loss && !samples[j].is_solid() {
                light[j] = l - loss;
                queue.push_back(j as u32);
            }
        };
        if x > 0 {
            visit(i - 1);
        }
        if x + 1 < n {
            visit(i + 1);
        }
        if y > 0 {
            visit(i - sy);
        }
        if y + 1 < n {
            visit(i + sy);
        }
        if z > 0 {
            visit(i - sz);
        }
        if z + 1 < n {
            visit(i + sz);
        }
    }
    QUEUE.with(|q| *q.borrow_mut() = queue);
}

/// The light at buffer point `p` (in samples), 0 to 1: the open corners of
/// its cell, weighted trilinearly (rock corners don't count, so a surface
/// vertex takes the light of the air beside it).
pub fn light_at(light: &[u8], buffer: &VoxelBuffer, p: Vec3) -> f32 {
    let n = buffer.size();
    let top = (n - 2) as f32;
    let q = p.clamp(Vec3::ZERO, Vec3::splat(top));
    let c = q.floor();
    let f = q - c;
    let (x, y, z) = (c.x as usize, c.y as usize, c.z as usize);
    let (mut sum, mut weight) = (0.0, 0.0);
    for k in 0..8 {
        let (dx, dy, dz) = (k & 1, k >> 1 & 1, k >> 2 & 1);
        let (sx, sy, sz) = (x + dx, y + dy, z + dz);
        if buffer.get(sx, sy, sz).is_solid() {
            continue;
        }
        let w = (if dx == 1 { f.x } else { 1.0 - f.x }) * (if dy == 1 { f.y } else { 1.0 - f.y }) * (if dz == 1 { f.z } else { 1.0 - f.z });
        let w = w.max(1e-4);
        sum += w * light[sx + n * (sy + n * sz)] as f32;
        weight += w;
    }
    if weight == 0.0 {
        return 0.0;
    }
    sum / weight / FULL as f32
}

#[cfg(test)]
mod tests {
    use super::*;
    use atlas_voxel::{Material, Sample};

    /// A slab of rock from y 10 to 20 with a hole at x, z 8..10, over open
    /// space.
    fn slab() -> VoxelBuffer {
        VoxelBuffer::from_fn(32, |x, y, z| {
            let rock = (10..20).contains(&y) && !((8..10).contains(&x) && (8..10).contains(&z));
            if rock {
                Sample::new(255, Material::Stone)
            } else {
                Sample::AIR
            }
        })
    }

    #[test]
    fn light_falls_in_through_a_hole_and_fades_under_the_rock() {
        let b = slab();
        let light = sky_light(&b, true, 1);
        let at = |x: usize, y: usize, z: usize| light[x + 32 * (y + 32 * z)];
        assert_eq!(at(3, 25, 3), FULL, "open sky");
        assert_eq!(at(3, 15, 3), 0, "rock");
        assert_eq!(at(8, 5, 8), FULL, "straight under the hole");
        // Under the slab, a sample away from the hole's column is a level
        // dimmer per sample.
        assert_eq!(at(12, 5, 8), FULL - 3);
        assert!(at(30, 5, 30) < 3, "far under the slab: dark");
    }

    #[test]
    fn a_torch_lights_what_can_be_got_to_from_it() {
        let b = slab();
        let light = torch_light(&b, &[IVec3::new(12, 4, 8), IVec3::new(-1, 30, 30)], 1);
        let at = |x: usize, y: usize, z: usize| light[x + 32 * (y + 32 * z)];
        assert_eq!((at(12, 4, 8), at(13, 5, 9), at(18, 4, 8)), (FULL, FULL, FULL - 5));
        assert_eq!((at(12, 15, 8), at(12, 20, 8)), (0, 0), "rock, and over it");
        assert_eq!((at(0, 30, 30), at(4, 30, 30)), (FULL, FULL - 4), "from a cell on the border");
        // In the slab: the cell under it is all open again.
        assert!(torch_light(&b, &[IVec3::new(20, 11, 20)], 1)[20 + 32 * (9 + 32 * 20)] == FULL);
    }

    #[test]
    fn a_buried_node_is_dark() {
        let b = slab();
        let light = sky_light(&b, false, 1);
        assert!(light.iter().all(|&l| l == 0));
    }

    #[test]
    fn surface_points_take_the_light_of_the_air_beside_them() {
        let b = slab();
        let light = sky_light(&b, true, 1);
        // The slab's top face, in the open: lit; its underside far from
        // the hole: dim.
        assert!(light_at(&light, &b, Vec3::new(3.0, 19.6, 3.0)) > 0.95);
        assert!(light_at(&light, &b, Vec3::new(28.0, 9.4, 28.0)) < 0.2);
    }
}
