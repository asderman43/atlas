//! Skirts: curtains hung from a chunk mesh's open edges, into the solid, to
//! close the cracks between chunks meshed at different LOD steps.
//!
//! Same-step neighbours meet exactly (same samples, same mesher), so a skirt
//! there hides inside the terrain. Across a step change the two surfaces
//! disagree by up to a cell of the coarser one; skirts of [`SKIRT_CELLS`]
//! (twice that where the coarser neighbour is one level up) cover that.

use bevy::{math::Vec3, platform::collections::HashMap};

use super::{dual::APRON, Surface, VoxelBuffer};

/// Skirt length, in the chunk's own cells: enough for a neighbour one
/// level coarser, whose surface strays up to two of these cells.
pub const SKIRT_CELLS: f32 = 3.0;

/// The six faces of a chunk, as bits of a mask: `-x, +x, -y, +y, -z, +z`.
pub const ALL_FACES: u8 = 0b11_1111;

/// The chunk faces an open edge with midpoint `m` is near, as a mask (see
/// [`ALL_FACES`]), in a buffer of `size` samples: those within a cell and a
/// half of it, so an edge by a chunk's edge or corner is near two or three.
fn faces_near(m: Vec3, size: usize) -> u8 {
    let (lo, hi) = (APRON as f32, (size - APRON) as f32);
    let mut mask = 0;
    for axis in 0..3 {
        for (side, plane) in [lo, hi].into_iter().enumerate() {
            if (m[axis] - plane).abs() < 1.6 {
                mask |= 1 << (axis * 2 + side);
            }
        }
    }
    mask
}

/// Adds skirts to `surface`, `buffer`'s mesh in buffer-local cells, along
/// the open edges by the faces in `faces` (see [`ALL_FACES`]).
///
/// Open edges are found by position, not index: flat-shaded corners are
/// emitted once per triangle, so two triangles sharing an edge needn't share
/// its vertices. Each open edge gets two-sided curtains into the solid: one
/// down the negative vertex normals, and one in the plane of each face it
/// is near ([`hang`]). Neither alone closes every crack: seen square on, a
/// curtain down the normal is edge-on; seen along the face, one in its
/// plane is. Along a chunk's edge, where four chunks meet, the crack runs
/// in both faces' planes. A curtain stops where the buffer says air
/// ([`trim`]), so it never pokes out of a thin wall's far side.
pub fn add_skirts(surface: &mut Surface, buffer: &VoxelBuffer, faces: u8) {
    if faces == 0 || surface.is_empty() {
        return;
    }
    let size = buffer.size();
    // Mesher positions sit on a fine lattice; quantise to find coincident ones.
    let key = |p: Vec3| (p * 64.0).round().as_ivec3();
    let mut edges: HashMap<_, (u32, [u32; 2])> = HashMap::default();
    for t in surface.indices.as_chunks::<3>().0 {
        for e in 0..3 {
            let (a, b) = (t[e], t[(e + 1) % 3]);
            let (ka, kb) = (key(surface.positions[a as usize]), key(surface.positions[b as usize]));
            if ka == kb {
                continue;
            }
            let k = if ka.to_array() < kb.to_array() { (ka, kb) } else { (kb, ka) };
            edges.entry(k).or_insert((0, [a, b])).0 += 1;
        }
    }
    let mut open: Vec<[u32; 2]> = edges.into_values().filter(|(n, _)| *n == 1).map(|(_, e)| e).collect();
    // Deterministic output order.
    open.sort_unstable();
    // One normal per position: a flat-shaded corner has a copy per
    // triangle, each with its face's normal, and curtains hung from the
    // copies would splay apart and open wedges between them.
    let mut smooth: HashMap<_, Vec3> = HashMap::default();
    for &v in open.iter().flatten() {
        *smooth.entry(key(surface.positions[v as usize])).or_default() += surface.normals[v as usize];
    }
    for n in smooth.values_mut() {
        *n = n.normalize_or_zero();
    }
    for [a, b] in open {
        let (pa, pb) = (surface.positions[a as usize], surface.positions[b as usize]);
        let near = faces_near((pa + pb) * 0.5, size) & faces;
        if near == 0 {
            continue;
        }
        let mut curtain = |offset: &dyn Fn(Vec3) -> Vec3| {
            let base = surface.positions.len() as u32;
            for v in [a, b] {
                let (p, n, w) = (surface.positions[v as usize], surface.normals[v as usize], surface.weights[v as usize]);
                surface.positions.push(p + trim(buffer, p, offset(smooth[&key(p)])));
                surface.normals.push(n);
                surface.weights.push(w);
            }
            let (da, db) = (base, base + 1);
            surface.indices.extend_from_slice(&[b, a, da, b, da, db, a, b, da, da, b, db]);
        };
        curtain(&|n| -n * SKIRT_CELLS);
        for axis in 0..3 {
            if near & (0b11 << (axis * 2)) != 0 {
                curtain(&|n| hang(n, axis));
            }
        }
    }
}

/// `offset`, a curtain's from its edge vertex `p`, cut short where the
/// buffer's nearest sample along it is air (after the first cell, which is
/// the surface itself), by half a cell, down to 3/4 of a cell: inside a
/// wall thinner than the curtain, it stops before the wall's far side.
/// Outside the buffer the rock is taken to go on.
fn trim(buffer: &VoxelBuffer, p: Vec3, offset: Vec3) -> Vec3 {
    let len = offset.length();
    if len <= 1.0 {
        return offset;
    }
    let d = offset / len;
    let n = buffer.size() as i32;
    let mut t = 1.0;
    while t < len {
        let q = (p + d * t).round().as_ivec3();
        let inside = q.cmpge(bevy::math::IVec3::ZERO).all() && q.cmplt(bevy::math::IVec3::splat(n)).all();
        if inside && !buffer.get(q.x as usize, q.y as usize, q.z as usize).is_solid() {
            return d * (t - 0.5).max(0.75);
        }
        t += 0.5;
    }
    offset
}

/// Where an in-plane curtain's vertex goes from its edge vertex, of normal
/// `n`, on a face across `axis`: into the solid within the face's plane.
///
/// The crack between two chunks lies in the plane of the face they share,
/// between the two meshes' ragged edges. A curtain down the normal stands
/// across that plane: enough where the surface crosses the face steeply,
/// but where it crosses at a slant (a slope through a horizontal face) the
/// two chunks' curtains stand apart and the crack shows between them. The
/// more the surface grazes the plane, the further its edge strays in it, so
/// the longer the curtain (up to 4×).
fn hang(n: Vec3, axis: usize) -> Vec3 {
    let mut d = -n;
    d[axis] = 0.0;
    let across = d.length();
    if across < 1e-3 {
        return -n * SKIRT_CELLS;
    }
    d / across * SKIRT_CELLS / across.max(0.25)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::voxel_terrain::isosurface::{
        density_from_distance,
        dual::{self, MeshOptions},
        Material, Sample, VoxelBuffer,
    };

    fn slope_chunk() -> (Surface, VoxelBuffer) {
        let size = 20;
        let buffer = VoxelBuffer::from_fn(size, |x, y, z| {
            let h = 7.0 + 0.3 * x as f32 + 0.2 * z as f32;
            Sample::new(density_from_distance(h - y as f32), Material::Grass)
        });
        (dual::mesh(&buffer, &MeshOptions::chunk(size, dual::SNAP)), buffer)
    }

    #[test]
    fn skirts_hang_from_the_open_edges_only() {
        let (plain, buffer) = slope_chunk();
        let mut skirted = plain.clone();
        add_skirts(&mut skirted, &buffer, ALL_FACES);
        // A heightfield chunk is open on its four sides: 4 × 16 cells of edge,
        // give or take, each with a two-sided quad (4 triangles).
        let added = skirted.triangle_count() - plain.triangle_count();
        assert!(added.is_multiple_of(4) && added >= 4 * 4 * 14, "{added}");
        // Every new vertex is below the surface it hangs from.
        for i in plain.vertex_count()..skirted.vertex_count() {
            let p = skirted.positions[i];
            let h = 7.0 + 0.3 * p.x + 0.2 * p.z;
            assert!(p.y < h, "skirt vertex {p} above the surface");
        }
        // No skirt on the top and bottom faces: the surface never meets them.
        let mut sides = plain.clone();
        add_skirts(&mut sides, &buffer, ALL_FACES & !0b00_1100);
        assert_eq!(sides.triangle_count(), skirted.triangle_count());
    }

    #[test]
    fn masked_faces_get_no_skirt() {
        let (plain, buffer) = slope_chunk();
        let mut one = plain.clone();
        add_skirts(&mut one, &buffer, 0b00_0001);
        let mut all = plain.clone();
        add_skirts(&mut all, &buffer, ALL_FACES);
        let n = one.triangle_count() - plain.triangle_count();
        assert!(n > 0 && n < (all.triangle_count() - plain.triangle_count()) / 2);
        // Open edges within a cell and a half of the face (x = 2), and
        // curtains down the normal at most a skirt's length further in.
        for i in plain.vertex_count()..one.vertex_count() {
            assert!(one.positions[i].x < 3.6 + SKIRT_CELLS * 0.3, "skirt off the -x face at {}", one.positions[i]);
        }
    }

    /// A wall a cell and a half thick (across x, through the chunk's y
    /// and z faces): curtains 3 cells long, hung into it from its open
    /// edges, stop inside it instead of poking out of its far side.
    #[test]
    fn curtains_stay_inside_thin_walls() {
        let size = 20;
        let buffer = VoxelBuffer::from_fn(size, |x, _, _| {
            let d = 0.75 - (x as f32 - 10.0).abs();
            Sample::new(density_from_distance(d), Material::Stone)
        });
        let plain = dual::mesh(&buffer, &MeshOptions::chunk(size, dual::SNAP));
        let mut skirted = plain.clone();
        add_skirts(&mut skirted, &buffer, ALL_FACES);
        assert!(skirted.vertex_count() > plain.vertex_count());
        for i in plain.vertex_count()..skirted.vertex_count() {
            let x = skirted.positions[i].x;
            assert!((x - 10.0).abs() <= 1.0, "a curtain pokes out of the wall at {}", skirted.positions[i]);
        }
    }

    #[test]
    fn a_closed_surface_gets_no_skirt() {
        let size = 24;
        let buffer = VoxelBuffer::from_fn(size, |x, y, z| {
            let d = 6.0 - (Vec3::new(x as f32, y as f32, z as f32) - 12.0).length();
            Sample::new(density_from_distance(d), Material::Stone)
        });
        let plain = dual::mesh(&buffer, &MeshOptions::chunk(size, dual::SNAP));
        let mut skirted = plain.clone();
        add_skirts(&mut skirted, &buffer, ALL_FACES);
        assert_eq!(plain, skirted);
    }
}
