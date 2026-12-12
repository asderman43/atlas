//! Skirts: curtains hung from a chunk mesh's open edges, into the solid, to
//! close the cracks between chunks meshed at different LOD steps.
//!
//! Same-step neighbours meet exactly (same samples, same mesher), so a skirt
//! there hides inside the terrain. Across a step change the two surfaces
//! disagree by up to a cell of the coarser one; skirts of [`SKIRT_CELLS`]
//! (twice that where the coarser neighbour is one level up) cover that.

use bevy_math::{IVec3, Vec3};
use bevy_platform::collections::HashMap;

use atlas_voxel::{VoxelBuffer, APRON};

use crate::Surface;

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

/// Quantised position, to find coincident ones (flat-shaded copies are
/// exact, but be safe).
fn key(p: Vec3) -> IVec3 {
    (p * 64.0).round().as_ivec3()
}

/// The edges only one triangle has (by position), sorted. The mesh ends on
/// the faces of the owned cells and is closed inside them, so an open edge
/// lies in one of those planes: only edges with both ends on one are
/// counted (every triangle's, so the counts are exact), a few thousand
/// rather than every edge of the node.
fn open_edges(surface: &Surface, size: usize) -> Vec<[u32; 2]> {
    // On a face by the same quantised key that matches positions, so
    // coincident ones agree.
    let (lo, hi) = (key(Vec3::splat(APRON as f32)).x, key(Vec3::splat((size - APRON) as f32)).x);
    let on_face: Vec<u8> = surface
        .positions
        .iter()
        .map(|&p| {
            let k = key(p);
            (0..3).fold(0u8, |m, i| m | ((k[i] == lo) as u8) << (2 * i) | ((k[i] == hi) as u8) << (2 * i + 1))
        })
        .collect();
    let mut edges: HashMap<_, (u32, [u32; 2])> = HashMap::default();
    for t in surface.indices.as_chunks::<3>().0 {
        for e in 0..3 {
            let (a, b) = (t[e], t[(e + 1) % 3]);
            if on_face[a as usize] & on_face[b as usize] == 0 {
                continue;
            }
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
    open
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
///
/// Returns, per triangle added (in order, after the surface's own), the
/// faces it hangs by (those its edge is near, within `faces`): it is needed
/// only while a neighbour across one of them is at another step, since
/// same-step neighbours meet exactly.
pub fn add_skirts(surface: &mut Surface, buffer: &VoxelBuffer, faces: u8) -> Vec<u8> {
    let mut hung_by = Vec::new();
    if faces == 0 || surface.is_empty() {
        return hung_by;
    }
    let size = buffer.size();
    let open = open_edges(surface, size);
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
        let (na, nb) = (smooth[&key(pa)], smooth[&key(pb)]);
        // Each new quad: the two vertices it hangs from `a` and `b` to.
        let mut quads: Vec<[Vec3; 2]> = Vec::new();
        let hung = |offset: &dyn Fn(Vec3) -> Vec3| [pa + trim(buffer, pa, offset(na)), pb + trim(buffer, pb, offset(nb))];
        quads.push(hung(&|n| -n * SKIRT_CELLS));
        for axis in 0..3 {
            if near & (0b11 << (axis * 2)) != 0 {
                quads.push(hung(&|n| hang(n, axis)));
            }
            // A high face: a small lip over the seam.
            if near & (0b10 << (axis * 2)) != 0 {
                let plane = (size - APRON) as f32;
                if let (Some(fa), Some(fb)) = (flange(pa, na, axis, plane), flange(pb, nb, axis, plane)) {
                    quads.push([fa, fb]);
                }
            }
        }
        for [qa, qb] in quads {
            let base = surface.positions.len() as u32;
            for (v, q) in [(a, qa), (b, qb)] {
                let (n, w) = (surface.normals[v as usize], surface.weights[v as usize]);
                surface.positions.push(q);
                surface.normals.push(n);
                surface.weights.push(w);
            }
            let (da, db) = (base, base + 1);
            surface.indices.extend_from_slice(&[b, a, da, b, da, db, a, b, da, da, b, db]);
            hung_by.extend_from_slice(&[near; 4]);
        }
    }
    hung_by
}

/// Where a flange's vertex goes from edge vertex `p` (normal `n`) by a high
/// face across `axis` at `plane`: on along the surface to just past the
/// plane, dipping a little under it. `None` where the surface runs nearly
/// along the face (its curtain closes that) or already reaches it.
///
/// Meshes end exactly on their chunk faces, so same-step neighbours meet
/// exactly; between levels the coarser surface can still cross the face at
/// another height than the finer one. Curtains close that only underneath:
/// the flange (to `FLANGE_PAST` past the face) is a small lip over the seam
/// from above. It was needed when dual contouring ended meshes half a cell
/// short of their high faces.
fn flange(p: Vec3, n: Vec3, axis: usize, plane: f32) -> Option<Vec3> {
    // The axis's direction along the surface.
    let mut d = -n * n[axis];
    d[axis] += 1.0;
    if d[axis] < 0.3 {
        return None;
    }
    let t = (plane + FLANGE_PAST - p[axis]) / d[axis];
    (t > 0.0).then(|| p + d * t - n * (FLANGE_DIP * t))
}

/// How far a flange reaches past its face, in cells.
const FLANGE_PAST: f32 = 0.05;
/// How far a flange dips under the surface's plane per cell it reaches.
const FLANGE_DIP: f32 = 0.25;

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
        let inside = q.cmpge(IVec3::ZERO).all() && q.cmplt(IVec3::splat(n)).all();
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
    use crate::flying_edges;
    use atlas_voxel::{density_from_distance, Material, Sample};

    /// Every edge counted, as before [`open_edges`] looked at the faces only.
    fn open_edges_everywhere(surface: &Surface) -> Vec<[u32; 2]> {
        let mut edges: HashMap<_, (u32, [u32; 2])> = HashMap::default();
        for t in surface.indices.as_chunks::<3>().0 {
            for e in 0..3 {
                let (a, b) = (t[e], t[(e + 1) % 3]);
                let (ka, kb) = (key(surface.positions[a as usize]), key(surface.positions[b as usize]));
                if ka != kb {
                    let k = if ka.to_array() < kb.to_array() { (ka, kb) } else { (kb, ka) };
                    edges.entry(k).or_insert((0, [a, b])).0 += 1;
                }
            }
        }
        let mut open: Vec<[u32; 2]> = edges.into_values().filter(|(n, _)| *n == 1).map(|(_, e)| e).collect();
        open.sort_unstable();
        open
    }

    #[test]
    fn open_edges_lie_on_the_faces() {
        use crate::test_maps;
        let mut buffers = vec![test_maps::hills(64, Material::Grass), test_maps::sphere(64, 40.0, Material::Stone), test_maps::tilted_box(40, 25.0, Material::Stone), slope_chunk().1];
        buffers.extend((1..6).map(|seed| test_maps::pseudo_random(64, seed)));
        for buffer in &buffers {
            let surface = flying_edges::mesh_chunk(buffer);
            let open = open_edges(&surface, buffer.size());
            assert!(!open.is_empty() || surface.is_empty());
            let all = open_edges_everywhere(&surface);
            let missing: Vec<_> = all.iter().filter(|e| !open.contains(e)).map(|[a, b]| (surface.positions[*a as usize], surface.positions[*b as usize])).take(4).collect();
            let extra = open.iter().filter(|e| !all.contains(e)).count();
            assert!(missing.is_empty() && extra == 0, "buffer size {}: {} open, {} found; missing e.g. {:?}; {} extra", buffer.size(), all.len(), open.len(), missing, extra);
        }
    }

    fn slope_chunk() -> (Surface, VoxelBuffer) {
        let size = 20;
        let buffer = VoxelBuffer::from_fn(size, |x, y, z| {
            let h = 7.0 + 0.3 * x as f32 + 0.2 * z as f32;
            Sample::new(density_from_distance(h - y as f32), Material::Grass)
        });
        (flying_edges::mesh_chunk(&buffer), buffer)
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
        // Every new vertex is below the surface it hangs from: curtains
        // well below; flanges, which carry the surface on past its high
        // faces, within a little of it.
        for i in plain.vertex_count()..skirted.vertex_count() {
            let p = skirted.positions[i];
            let h = 7.0 + 0.3 * p.x + 0.2 * p.z;
            let flange = p.x > 18.0 || p.z > 18.0;
            assert!(p.y < h + if flange { 0.2 } else { 0.0 }, "skirt vertex {p} above the surface");
        }
        // No skirt on the top and bottom faces: the surface never meets them.
        let mut sides = plain.clone();
        add_skirts(&mut sides, &buffer, ALL_FACES & !0b00_1100);
        assert_eq!(sides.triangle_count(), skirted.triangle_count());
    }

    #[test]
    fn each_skirt_triangle_says_the_faces_it_hangs_by() {
        let (plain, buffer) = slope_chunk();
        let mut skirted = plain.clone();
        let hung_by = add_skirts(&mut skirted, &buffer, ALL_FACES & !0b00_0001);
        assert_eq!(hung_by.len(), skirted.triangle_count() - plain.triangle_count());
        assert!(hung_by.iter().all(|&m| m != 0 && m & 0b00_0001 == 0));
        // Every quad (four triangles, both sides) hangs from an open edge,
        // its first triangle's first two vertices, near each of its faces.
        let size = buffer.size();
        let tris = skirted.indices.as_chunks::<3>().0;
        for (quad, masks) in tris[plain.triangle_count()..].chunks(4).zip(hung_by.chunks(4)) {
            assert!(masks.iter().all(|&m| m == masks[0]));
            let m = (skirted.positions[quad[0][0] as usize] + skirted.positions[quad[0][1] as usize]) * 0.5;
            assert_eq!(faces_near(m, size) & masks[0], masks[0], "edge at {m} hangs by faces {:06b}", masks[0]);
        }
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
        // Open edges with their midpoint within 1.6 cells of the face
        // (x = 2), so an end at most a cell further, and curtains down the
        // normal at most a skirt's length further in.
        for i in plain.vertex_count()..one.vertex_count() {
            assert!(one.positions[i].x < 4.6 + SKIRT_CELLS * 0.3, "skirt off the -x face at {}", one.positions[i]);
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
        let plain = flying_edges::mesh_chunk(&buffer);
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
        let plain = flying_edges::mesh_chunk(&buffer);
        let mut skirted = plain.clone();
        add_skirts(&mut skirted, &buffer, ALL_FACES);
        assert_eq!(plain, skirted);
    }

    /// Flat ground meshed at step 2 below (in x) the same ground at step 1,
    /// as two LOD nodes meet: looking straight down across the seam, the
    /// surface is there, not a gap with the curtains far below it.
    #[test]
    fn a_coarse_chunk_meets_a_finer_one_at_the_surface() {
        let (size, h) = (20, 9.3);
        // World x of buffer index 0: the coarse chunk's high face (index
        // `size - APRON`, x = 36) is the fine chunk's low face (index `APRON`).
        let (coarse_o, fine_o) = (0.0, 34.0);
        let mesh = |step: f32| {
            let buffer = VoxelBuffer::from_fn(size, |_, y, _| Sample::new(density_from_distance((h - y as f32 * step) / step), Material::Sand));
            let mut s = flying_edges::mesh_chunk(&buffer);
            add_skirts(&mut s, &buffer, ALL_FACES);
            s
        };
        let mut tris = Vec::new();
        for (s, step, o) in [(mesh(2.0), 2.0, coarse_o), (mesh(1.0), 1.0, fine_o)] {
            for t in s.indices.as_chunks::<3>().0 {
                tris.push(t.map(|i| s.positions[i as usize] * step + Vec3::new(o, 0.0, 0.0)));
            }
        }
        // The highest surface straight down from above (x, z).
        let top = |x: f32, z: f32| {
            let mut best: Option<f32> = None;
            for [a, b, c] in &tris {
                let d = (b.x - a.x) * (c.z - a.z) - (c.x - a.x) * (b.z - a.z);
                if d.abs() < 1e-9 {
                    continue;
                }
                let u = ((x - a.x) * (c.z - a.z) - (c.x - a.x) * (z - a.z)) / d;
                let v = ((b.x - a.x) * (z - a.z) - (x - a.x) * (b.z - a.z)) / d;
                if u >= 0.0 && v >= 0.0 && u + v <= 1.0 {
                    let y = a.y + u * (b.y - a.y) + v * (c.y - a.y);
                    best = Some(best.map_or(y, |m: f32| m.max(y)));
                }
            }
            best
        };
        let mut x = 33.0;
        while x < 38.0 {
            let y = top(x, 10.0);
            assert!(y.is_some_and(|y| (y - h).abs() < 0.3), "at x {x} the surface is at {y:?}, not {h}");
            x += 0.05;
        }
    }
}
