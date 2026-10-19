//! Hard edges for flying edges' welded mesh: crease splitting by face pairs.
//!
//! A mesh edge is **hard** when the two triangles sharing it face more than
//! [`super::CREASE_ANGLE`] apart. Around each vertex, the triangles touching
//! it fall into groups joined across its soft edges; a vertex with more than
//! one group gets one copy per group, and each copy's normal is the
//! area-weighted average of its group's faces. Everything else stays welded,
//! with its gradient normal.
//!
//! Each edge is decided once and the same way from both of its ends: the test
//! only reads the two triangles' raw cross products, computed from the index
//! buffer's own corner order, and is symmetric in them. So the two vertices of
//! an edge always agree on whether it is hard.
//!
//! It runs on the finished welded mesh, in three passes over it:
//!
//! 1. every triangle's raw cross product, and the triangles around each vertex
//!    (counted, prefix-summed, filled: a vertex-to-corner table);
//! 2. per vertex, its triangles grouped across soft edges (union-find over the
//!    pairs that share an edge through it), and how many copies it needs;
//! 3. the copies written after the welded vertices, and every triangle corner
//!    in a group other than the first pointed at its group's copy.
//!
//! Counts come first, so the output grows once, to exactly its final size.
//!
//! Marching cubes needs none of this: every triangle already has its own
//! vertices and face normal.
//!
//! # Limits
//!
//! Marching cubes geometry can't put a vertex on a crease: a 90° edge comes
//! out as a 45° bevel, whose borders bend about 45°, and curved surfaces show
//! face-to-face angles up to about 55° from the staircase. So a crease angle
//! low enough to catch an edge also catches some staircase steps; 40° catches
//! box edges' bevels and leaves gentle curvature smooth. A closed ring with
//! exactly one hard edge stays welded: the crease fades out at its end.

use bevy::math::Vec3;

use super::Surface;

/// The most triangles around one vertex flying edges produces is 20; a ring
/// beyond this is left welded rather than overflowing the stack arrays.
const MAX_RING: usize = 32;

/// The crease pass's working buffers, pooled in [`super::ExtractionScratch`].
///
/// Everything per vertex lives in the per-slot buffers, `slot_*`, which hold
/// each vertex's ring contiguously: no array is set up per vertex, which on a
/// ring of six triangles would cost more than the work.
#[derive(Default, Debug)]
pub(crate) struct CreaseScratch {
    /// Each triangle's raw cross product, `(p1 − p0) × (p2 − p0)`, and its
    /// squared length.
    face: Vec<(Vec3, f32)>,
    /// Vertex `v`'s ring is slots `first[v]..first[v + 1]`.
    first: Vec<u32>,
    /// Per slot: the corner (`3·triangle + k`), and that triangle's vertices
    /// after and before the ring's vertex in winding order.
    slot_corner: Vec<u32>,
    slot_next: Vec<u32>,
    slot_prev: Vec<u32>,
    /// Per slot: union-find parent within the ring, then the group.
    slot_group: Vec<u8>,
    /// Each corner's group around its vertex.
    group: Vec<u8>,
    /// Each vertex's first copy among the extras, prefix-summed; the last
    /// entry is the number of extras.
    extra: Vec<u32>,
}

impl CreaseScratch {
    pub fn capacity_bytes(&self) -> usize {
        use std::mem::size_of;
        self.face.capacity() * size_of::<(Vec3, f32)>()
            + (self.first.capacity()
                + self.slot_corner.capacity()
                + self.slot_next.capacity()
                + self.slot_prev.capacity()
                + self.extra.capacity())
                * size_of::<u32>()
            + self.slot_group.capacity()
            + self.group.capacity()
    }
}

/// Whether the edge between two triangles with raw cross products `a` and `b`
/// is hard: their normals more than the crease apart, `â·b̂ < c`, with no
/// square root or normalising. `c2 = c²`, `c_pos = c ≥ 0`.
///
/// A zero-area triangle has a zero cross product and is never part of a hard
/// edge. Symmetric in its two triangles bit for bit, so both ends of an edge
/// decide it alike.
fn is_hard(a: Vec3, aa: f32, b: Vec3, bb: f32, c2: f32, c_pos: bool) -> bool {
    let d = a.dot(b);
    let ab = aa * bb;
    if c_pos {
        d < 0.0 || d * d < c2 * ab
    } else {
        d < 0.0 && d * d > c2 * ab
    }
}

/// Splits `surface`'s vertices along its hard edges (see the module docs).
/// `crease_cos` is the cosine of the crease angle.
pub(crate) fn split(surface: &mut Surface, crease_cos: f32, scratch: &mut CreaseScratch) {
    let vertices = surface.positions.len();
    let corners = surface.indices.len();
    if corners == 0 {
        return;
    }
    let (c2, c_pos) = (crease_cos * crease_cos, crease_cos >= 0.0);
    let indices = &surface.indices;
    let positions = &surface.positions;

    // Pass 1: faces, and the ring of corners around each vertex. (Written
    // as plain indexed loops: an `extend` over a mapping closure compiled to
    // something several times slower here.)
    let CreaseScratch {
        face,
        first,
        slot_corner,
        slot_next,
        slot_prev,
        slot_group,
        group,
        extra,
    } = scratch;
    face.clear();
    face.resize(corners / 3, (Vec3::ZERO, 0.0));
    for (f, t) in face.iter_mut().zip(indices.chunks_exact(3)) {
        let (p0, p1, p2) = (positions[t[0] as usize], positions[t[1] as usize], positions[t[2] as usize]);
        let a = (p1 - p0).cross(p2 - p0);
        *f = (a, a.dot(a));
    }

    first.clear();
    first.resize(vertices + 1, 0);
    for &v in indices {
        first[v as usize + 1] += 1;
    }
    for v in 0..vertices {
        first[v + 1] += first[v];
    }
    for buffer in [&mut *slot_corner, &mut *slot_next, &mut *slot_prev] {
        buffer.clear();
        buffer.resize(corners, 0);
    }
    // Fill using `first` as the cursors, then shift it back.
    for (t, tri) in indices.chunks_exact(3).enumerate() {
        for k in 0..3 {
            let v = tri[k] as usize;
            let at = first[v] as usize;
            first[v] += 1;
            slot_corner[at] = (3 * t + k) as u32;
            slot_next[at] = tri[(k + 1) % 3];
            slot_prev[at] = tri[(k + 2) % 3];
        }
    }
    for v in (1..=vertices).rev() {
        first[v] = first[v - 1];
    }
    first[0] = 0;

    // Pass 2: groups around each vertex, and its copies.
    slot_group.clear();
    slot_group.resize(corners, 0);
    group.clear();
    group.resize(corners, 0);
    extra.clear();
    extra.resize(vertices + 1, 0);
    for v in 0..vertices {
        let ring = first[v] as usize..first[v + 1] as usize;
        let n = ring.len();
        if n < 2 || n > MAX_RING {
            continue;
        }
        let (corner, next, prev) = (&slot_corner[ring.clone()], &slot_next[ring.clone()], &slot_prev[ring.clone()]);
        let parent = &mut slot_group[ring];
        for (i, p) in parent.iter_mut().enumerate() {
            *p = i as u8;
        }
        fn root(parent: &mut [u8], mut i: usize) -> usize {
            while parent[i] as usize != i {
                parent[i] = parent[parent[i] as usize];
                i = parent[i] as usize;
            }
            i
        }

        // The mesh is consistently wound, so the triangle across the edge
        // from `v` to triangle `i`'s next vertex has that vertex as its
        // previous one: each edge is found once, from the triangle before it.
        // Found as a bitmask over the ring rather than with a branch per
        // candidate: which one matches is unpredictable.
        for i in 0..n {
            let mut across = 0u32;
            for j in 0..n {
                across |= ((prev[j] == next[i]) as u32) << j;
            }
            if across == 0 {
                // An open ring: the edge is on the buffer's boundary.
                continue;
            }
            let j = across.trailing_zeros() as usize;
            let ((a, aa), (b, bb)) = (face[corner[i] as usize / 3], face[corner[j] as usize / 3]);
            if !is_hard(a, aa, b, bb, c2, c_pos) {
                let (ri, rj) = (root(parent, i), root(parent, j));
                parent[ri.max(rj)] = ri.min(rj) as u8;
            }
        }

        // Each group's root is its smallest slot, so numbering roots in slot
        // order numbers groups in order of first appearance: the first slot
        // keeps the welded vertex. A slot after its root takes the root's
        // number, already assigned.
        let mut groups = 0u8;
        for i in 0..n {
            let r = root(parent, i);
            let g = if r == i {
                groups += 1;
                groups - 1
            } else {
                group[corner[r] as usize]
            };
            group[corner[i] as usize] = g;
        }
        extra[v + 1] = groups as u32 - 1;
    }
    for v in 0..vertices {
        extra[v + 1] += extra[v];
    }
    let extras = extra[vertices] as usize;
    if extras == 0 {
        return;
    }

    // Pass 3: write the copies, then point corners at them.
    surface.positions.resize(vertices + extras, Vec3::ZERO);
    surface.normals.resize(vertices + extras, Vec3::ZERO);
    for v in 0..vertices {
        let copies = (extra[v + 1] - extra[v]) as usize + 1;
        if copies == 1 {
            continue;
        }
        let ring = &slot_corner[first[v] as usize..first[v + 1] as usize];
        let mut sum = [Vec3::ZERO; MAX_RING];
        // Each group's largest face, should its faces cancel out.
        let mut largest = [(0.0f32, Vec3::ZERO); MAX_RING];
        for &c in ring {
            let (g, (a, aa)) = (group[c as usize] as usize, face[c as usize / 3]);
            sum[g] += a;
            if aa > largest[g].0 {
                largest[g] = (aa, a);
            }
        }
        let welded_normal = surface.normals[v];
        let position = surface.positions[v];
        for g in 0..copies {
            let normal = sum[g]
                .try_normalize()
                .or_else(|| largest[g].1.try_normalize())
                .unwrap_or(welded_normal);
            let slot = if g == 0 { v } else { vertices + extra[v] as usize + g - 1 };
            surface.positions[slot] = position;
            surface.normals[slot] = normal;
        }
    }
    for c in 0..corners {
        let g = group[c] as usize;
        if g > 0 {
            let v = surface.indices[c] as usize;
            surface.indices[c] = (vertices + extra[v] as usize + g - 1) as u32;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;
    use crate::voxel_terrain::isosurface::{flying_edges, test_maps, VoxelBuffer};

    fn creased(buffer: &VoxelBuffer, angle: f32) -> (Surface, Surface) {
        let welded = flying_edges::extract(buffer, true);
        let mut surface = welded.clone();
        split(&mut surface, angle.to_radians().cos(), &mut CreaseScratch::default());
        (welded, surface)
    }

    /// Copies per welded vertex: how many distinct vertices its corners point
    /// at after splitting.
    fn copies(welded: &Surface, split: &Surface) -> HashMap<u32, Vec<u32>> {
        let mut ids: HashMap<u32, Vec<u32>> = HashMap::new();
        for (c, &v) in welded.indices.iter().enumerate() {
            let list = ids.entry(v).or_default();
            if !list.contains(&split.indices[c]) {
                list.push(split.indices[c]);
            }
        }
        ids
    }

    fn histogram(welded: &Surface, split: &Surface) -> Vec<(usize, usize)> {
        let mut hist: HashMap<usize, usize> = HashMap::new();
        for list in copies(welded, split).values() {
            *hist.entry(list.len()).or_default() += 1;
        }
        let mut hist: Vec<_> = hist.into_iter().collect();
        hist.sort();
        hist
    }

    /// The splitter written the slow, obvious way, sharing no code with
    /// `split` but the hard-edge test: for each vertex, scan every triangle
    /// for the ones around it, find which pairs share an edge by scanning
    /// again, and flood-fill across the soft ones.
    fn reference_groups(welded: &Surface, angle: f32) -> HashMap<u32, Vec<Vec<usize>>> {
        let c = angle.to_radians().cos();
        let tris: Vec<[u32; 3]> = welded.indices.chunks(3).map(|t| [t[0], t[1], t[2]]).collect();
        let cross = |t: &[u32; 3]| {
            let [a, b, c] = t.map(|i| welded.positions[i as usize]);
            (b - a).cross(c - a)
        };
        let mut groups = HashMap::new();
        for v in 0..welded.positions.len() as u32 {
            let around: Vec<usize> = (0..tris.len()).filter(|&t| tris[t].contains(&v)).collect();
            let mut seen = vec![false; around.len()];
            let mut found = Vec::new();
            for start in 0..around.len() {
                if seen[start] {
                    continue;
                }
                seen[start] = true;
                let mut group = vec![around[start]];
                let mut stack = vec![start];
                while let Some(i) = stack.pop() {
                    for j in 0..around.len() {
                        if seen[j] {
                            continue;
                        }
                        let (ti, tj) = (&tris[around[i]], &tris[around[j]]);
                        let shares = ti.iter().any(|&p| p != v && tj.contains(&p));
                        let (a, b) = (cross(ti), cross(tj));
                        if shares && !is_hard(a, a.dot(a), b, b.dot(b), c * c, c >= 0.0) {
                            seen[j] = true;
                            group.push(around[j]);
                            stack.push(j);
                        }
                    }
                }
                group.sort();
                found.push(group);
            }
            found.sort();
            groups.insert(v, found);
        }
        groups
    }

    /// The groups `split` made: for each welded vertex, its triangles by the
    /// copy their corner points at.
    fn split_groups(welded: &Surface, split: &Surface) -> HashMap<u32, Vec<Vec<usize>>> {
        let mut by_copy: HashMap<u32, HashMap<u32, Vec<usize>>> = HashMap::new();
        for (c, &v) in welded.indices.iter().enumerate() {
            by_copy.entry(v).or_default().entry(split.indices[c]).or_default().push(c / 3);
        }
        by_copy
            .into_iter()
            .map(|(v, copies)| {
                let mut groups: Vec<Vec<usize>> = copies.into_values().collect();
                for g in &mut groups {
                    g.sort();
                }
                groups.sort();
                (v, groups)
            })
            .collect()
    }

    #[test]
    fn split_matches_the_reference() {
        for (name, buffer) in [
            ("sphere(16)", test_maps::sphere(16, 5.0)),
            ("box(12)", test_maps::box_sdf(12, 3.3)),
            ("terrain", test_maps::terrain()),
            ("pseudo_random(8)", test_maps::pseudo_random(8, 0xABCD)),
        ] {
            for angle in [20.0, 30.0, 40.0, 60.0, 89.0] {
                let (welded, split) = creased(&buffer, angle);
                assert_eq!(
                    split_groups(&welded, &split),
                    reference_groups(&welded, angle),
                    "{name} at {angle} degrees",
                );
            }
        }
    }

    /// Splitting only duplicates vertices: every triangle is where it was,
    /// every vertex is still used, and a copy sits exactly on its original.
    #[test]
    fn splitting_moves_nothing_and_leaves_nothing_unused() {
        for buffer in [test_maps::sphere(24, 8.0), test_maps::box_sdf(16, 4.3), test_maps::pseudo_random(10, 7)] {
            let (welded, split) = creased(&buffer, 40.0);
            assert_eq!(welded.indices.len(), split.indices.len());
            for (c, &v) in welded.indices.iter().enumerate() {
                assert_eq!(welded.positions[v as usize], split.positions[split.indices[c] as usize]);
            }
            let mut used = vec![false; split.positions.len()];
            for &i in &split.indices {
                used[i as usize] = true;
            }
            assert!(used.iter().all(|&u| u), "an unused vertex");
            assert_eq!(split.normals.len(), split.positions.len());
            for n in &split.normals {
                assert!(n.is_finite() && (n.length() - 1.0).abs() < 1e-4, "{n}");
            }
            // Unsplit vertices keep their gradient normal.
            for (v, list) in copies(&welded, &split) {
                if list.len() == 1 {
                    assert_eq!(split.normals[list[0] as usize], welded.normals[v as usize]);
                }
            }
        }
    }

    /// The box, 8 samples across: below the bevel corners' 35° every edge
    /// vertex splits in two and every corner in four; this is the count the
    /// original design predicted. Above 60° nothing splits.
    #[test]
    fn box_creases() {
        let k = 8;
        let buffer = test_maps::box_sdf(16, 4.3);
        let (welded, split) = creased(&buffer, 30.0);
        assert_eq!(
            histogram(&welded, &split),
            [(1, 6 * (k - 2) * (k - 2)), (2, 24 * (k - 2)), (4, 24)],
        );
        let (welded, split) = creased(&buffer, 60.0);
        assert_eq!(histogram(&welded, &split), [(1, welded.vertex_count())]);
    }

    /// A vertex whose faces are all one flat box face carries exactly that
    /// face's axis, creased or not.
    #[test]
    fn flat_box_faces_have_exact_normals() {
        let (welded, split) = creased(&test_maps::box_sdf(16, 4.3), 40.0);
        let mut checked = 0;
        for (v, list) in copies(&welded, &split) {
            for &copy in &list {
                let faces: Vec<Vec3> = welded
                    .indices
                    .chunks(3)
                    .enumerate()
                    .filter(|(t, _)| split.indices[t * 3..t * 3 + 3].contains(&copy))
                    .map(|(_, t)| {
                        let [a, b, c] = [0, 1, 2].map(|k| welded.positions[t[k] as usize]);
                        (b - a).cross(c - a).normalize()
                    })
                    .collect();
                let axis = faces[0].round();
                if axis.length_squared() == 1.0 && faces.iter().all(|f| (*f - axis).length() < 1e-6) {
                    let n = split.normals[copy as usize];
                    assert!((n - axis).length() < 1e-5, "vertex {v}: {n}, not {axis}");
                    checked += 1;
                }
            }
        }
        assert!(checked > 100, "only {checked} flat-face vertices");
    }
}
