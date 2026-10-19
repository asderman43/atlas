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
//! 2. per vertex, its triangles grouped across soft edges: the triangle
//!    across each edge found by a lookup on the vertex across it, then the
//!    ring walked in order and cut at its hard edges (a ring with none is one
//!    group, at once), and how many copies it needs;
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
    /// Vertex `v`'s ring is slots `first[v]..first[v + 1]`.
    first: Vec<u32>,
    /// Per slot: the corner (`3·triangle + k`), that triangle's vertices after
    /// and before the ring's vertex in winding order, and its raw cross
    /// product with its squared length. Copied into ring order once, so the
    /// passes over the rings read them in sequence instead of jumping around
    /// the mesh: the rings' triangles come from cells rows apart, and those
    /// scattered reads were most of the cost.
    slot_corner: Vec<u32>,
    slot_next: Vec<u32>,
    slot_prev: Vec<u32>,
    slot_face: Vec<(Vec3, f32)>,
    /// Per slot: which arc of its ring the walk put it in (or its
    /// union-find root, for rings that aren't one cycle or chain).
    slot_parent: Vec<u8>,
    /// Per slot: its group around the ring's vertex.
    slot_group: Vec<u8>,
    /// Per vertex `w`, while vertex `v`'s ring is being grouped: the ring
    /// slot whose previous vertex is `w`, valid when `across_of[w] == v`.
    /// Finds the triangle across an edge with one lookup by vertex number;
    /// the stamp means it never needs clearing between rings.
    across_slot: Vec<u8>,
    across_of: Vec<u32>,
    /// Each vertex's first copy among the extras, prefix-summed; the last
    /// entry is the number of extras.
    extra: Vec<u32>,
}

impl CreaseScratch {
    pub fn capacity_bytes(&self) -> usize {
        use std::mem::size_of;
        (self.first.capacity()
            + self.slot_corner.capacity()
            + self.slot_next.capacity()
            + self.slot_prev.capacity()
            + self.across_of.capacity()
            + self.extra.capacity())
            * size_of::<u32>()
            + self.slot_face.capacity() * size_of::<(Vec3, f32)>()
            + self.slot_parent.capacity()
            + self.slot_group.capacity()
            + self.across_slot.capacity()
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

    // Pass 1: the ring of corners around each vertex, with each triangle's
    // face copied into its three slots. (Plain indexed loops: an `extend`
    // over a mapping closure compiled to something several times slower
    // here.)
    let CreaseScratch {
        first,
        slot_corner,
        slot_next,
        slot_prev,
        slot_face,
        slot_parent,
        slot_group,
        across_slot,
        across_of,
        extra,
    } = scratch;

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
    slot_face.clear();
    slot_face.resize(corners, (Vec3::ZERO, 0.0));
    // Fill using `first` as the cursors, then shift it back.
    for (t, tri) in indices.chunks_exact(3).enumerate() {
        let (p0, p1, p2) = (positions[tri[0] as usize], positions[tri[1] as usize], positions[tri[2] as usize]);
        let a = (p1 - p0).cross(p2 - p0);
        let face = (a, a.dot(a));
        for k in 0..3 {
            let v = tri[k] as usize;
            let at = first[v] as usize;
            first[v] += 1;
            slot_corner[at] = (3 * t + k) as u32;
            slot_next[at] = tri[(k + 1) % 3];
            slot_prev[at] = tri[(k + 2) % 3];
            slot_face[at] = face;
        }
    }
    for v in (1..=vertices).rev() {
        first[v] = first[v - 1];
    }
    first[0] = 0;

    // Pass 2: groups around each vertex, and its copies.
    slot_parent.clear();
    slot_parent.resize(corners, 0);
    slot_group.clear();
    slot_group.resize(corners, 0);
    extra.clear();
    extra.resize(vertices + 1, 0);
    across_slot.resize(vertices, 0);
    across_of.clear();
    across_of.resize(vertices, u32::MAX);
    for v in 0..vertices {
        let ring = first[v] as usize..first[v + 1] as usize;
        let n = ring.len();
        if n < 2 || n > MAX_RING {
            continue;
        }
        let (next, prev, faces) = (&slot_next[ring.clone()], &slot_prev[ring.clone()], &slot_face[ring.clone()]);
        let labels = &mut slot_group[ring.clone()];
        let walk = &mut slot_parent[ring];

        // The mesh is consistently wound, so the triangle across the edge
        // from `v` to triangle `i`'s next vertex has that vertex as its
        // previous one. Found by vertex number: record which slot has which
        // previous vertex, then look each next vertex up. Recorded backwards,
        // so the lowest slot wins should a vertex ever repeat in a ring.
        for j in (0..n).rev() {
            across_slot[prev[j] as usize] = j as u8;
            across_of[prev[j] as usize] = v as u32;
        }
        // Per slot: the slot across its edge, whether that edge is hard, and
        // whether there is none (the buffer's boundary).
        let mut across = [0u8; MAX_RING];
        let (mut hard, mut open, mut odd) = (0u32, 0u32, false);
        for i in 0..n {
            let w = next[i] as usize;
            if across_of[w] != v as u32 {
                open |= 1 << i;
                continue;
            }
            let j = across_slot[w] as usize;
            odd |= j == i;
            across[i] = j as u8;
            let ((a, aa), (b, bb)) = (faces[i], faces[j]);
            hard |= (is_hard(a, aa, b, bb, c2, c_pos) as u32) << i;
        }

        // Almost every vertex: a closed ring with no hard edge is one group,
        // and its labels are already zero.
        if hard == 0 && open == 0 && !odd {
            continue;
        }

        // Otherwise walk the ring, triangle to triangle across each edge,
        // starting a new group after every hard edge: the groups are the
        // ring's arcs between hard edges. Closed, the walk starts just after
        // a hard edge, so no arc wraps; a closed ring with one hard edge stays
        // one group. Open, it starts at the one triangle nothing leads to.
        // Anything else -- a ring that isn't one cycle or one chain -- is
        // grouped by union-find instead.
        let all = if n == 32 { u32::MAX } else { (1u32 << n) - 1 };
        let mut walked = !odd;
        let mut components = 0usize;
        if walked {
            let start = if open == 0 {
                across[hard.trailing_zeros() as usize] as usize
            } else {
                let mut led_to = 0u32;
                for i in 0..n {
                    if open >> i & 1 == 0 {
                        led_to |= 1 << across[i];
                    }
                }
                let starts = all & !led_to;
                walked = starts.count_ones() == 1;
                starts.trailing_zeros() as usize
            };
            let (mut at, mut component, mut visited) = (start, 0usize, 0usize);
            while walked {
                walk[at] = component as u8;
                visited += 1;
                if open >> at & 1 == 1 || visited > n {
                    break;
                }
                component += (hard >> at & 1) as usize;
                at = across[at] as usize;
                if open == 0 && at == start {
                    break;
                }
            }
            walked &= visited == n;
            components = if open == 0 { hard.count_ones().max(1) as usize } else { component + 1 };
            // Closed with no hard edge but an odd ring can't reach here, and
            // closed with hard edges ends its walk on the last hard edge,
            // whose increment is the wrap back into the first arc.
            if open == 0 && walked {
                for i in 0..n {
                    walk[i] = (walk[i] as usize % components) as u8;
                }
            }
        }

        if !walked {
            // The general case: union-find over the soft edges.
            for (i, p) in walk.iter_mut().enumerate() {
                *p = i as u8;
            }
            fn root(parent: &mut [u8], mut i: usize) -> usize {
                while parent[i] as usize != i {
                    parent[i] = parent[parent[i] as usize];
                    i = parent[i] as usize;
                }
                i
            }
            for i in 0..n {
                if open >> i & 1 == 1 || hard >> i & 1 == 1 || across[i] as usize == i {
                    continue;
                }
                let (ri, rj) = (root(walk, i), root(walk, across[i] as usize));
                walk[ri.max(rj)] = ri.min(rj) as u8;
            }
            for i in 0..n {
                walk[i] = root(walk, i) as u8;
            }
            components = n;
        }

        // Number the groups in order of first appearance by slot, so the
        // first slot keeps the welded vertex.
        let mut number = [u8::MAX; MAX_RING];
        let mut groups = 0u8;
        for i in 0..n {
            let c = walk[i] as usize;
            if number[c] == u8::MAX {
                number[c] = groups;
                groups += 1;
            }
            labels[i] = number[c];
        }
        debug_assert!(groups as usize <= components);
        extra[v + 1] = groups as u32 - 1;
    }
    for v in 0..vertices {
        extra[v + 1] += extra[v];
    }
    let extras = extra[vertices] as usize;
    if extras == 0 {
        return;
    }

    // Pass 3: each split vertex's copies, its normals summed straight into
    // the output, and its corners pointed at them.
    surface.positions.resize(vertices + extras, Vec3::ZERO);
    surface.normals.resize(vertices + extras, Vec3::ZERO);
    for v in 0..vertices {
        let copies = (extra[v + 1] - extra[v]) as usize + 1;
        if copies == 1 {
            continue;
        }
        let ring = first[v] as usize..first[v + 1] as usize;
        let (corner, faces, labels) = (&slot_corner[ring.clone()], &slot_face[ring.clone()], &slot_group[ring]);
        let copy = |g: usize| if g == 0 { v } else { vertices + extra[v] as usize + g - 1 };

        let welded_normal = surface.normals[v];
        let position = surface.positions[v];
        for g in 0..copies {
            surface.positions[copy(g)] = position;
            surface.normals[copy(g)] = Vec3::ZERO;
        }
        for i in 0..faces.len() {
            let g = labels[i] as usize;
            surface.normals[copy(g)] += faces[i].0;
            if g > 0 {
                surface.indices[corner[i] as usize] = copy(g) as u32;
            }
        }
        for g in 0..copies {
            let slot = copy(g);
            surface.normals[slot] = surface.normals[slot].try_normalize().unwrap_or_else(|| {
                // The group's faces cancel out: its largest face, else the
                // welded normal.
                let mut largest = (0.0f32, Vec3::ZERO);
                for i in 0..faces.len() {
                    if labels[i] as usize == g && faces[i].1 > largest.0 {
                        largest = (faces[i].1, faces[i].0);
                    }
                }
                largest.1.try_normalize().unwrap_or(welded_normal)
            });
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
