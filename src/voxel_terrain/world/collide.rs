//! Collision with the terrain's meshes (`docs/character.md`): a level-0
//! node's triangles in world coordinates, bucketed into a grid, and a
//! capsule pushed out of them.
//!
//! Pure: built on the pool with the mesh ([`TriCollider::from_surface`]),
//! queried by the character ([`resolve_capsule`]).

use bevy::prelude::*;

use crate::voxel_terrain::isosurface::Surface;

/// Grid cell size, in world units.
const CELL: f32 = 4.0;

/// One node's triangles, bucketed by the grid cells their bounds touch.
#[derive(Debug, Default)]
pub struct TriCollider {
    origin: Vec3,
    cells: IVec3,
    /// Per cell, where its triangles start in `list` (one more at the end).
    starts: Vec<u32>,
    list: Vec<u32>,
    tris: Vec<[Vec3; 3]>,
}

impl TriCollider {
    /// The triangles of `surface`, moved by `offset` into world space.
    /// Degenerate triangles are left out.
    pub fn from_surface(surface: &Surface, offset: Vec3) -> Self {
        Self::from_triangles(surface.indices.as_chunks::<3>().0.iter().map(|t| t.map(|i| surface.positions[i as usize] + offset)))
    }

    /// World-space triangles (degenerate ones are left out).
    pub fn from_triangles(tris: impl IntoIterator<Item = [Vec3; 3]>) -> Self {
        let tris: Vec<[Vec3; 3]> = tris.into_iter().filter(|[a, b, c]| (*b - *a).cross(*c - *a).length_squared() > 1e-12).collect();
        if tris.is_empty() {
            return TriCollider::default();
        }
        let (lo, hi) = tris.iter().flatten().fold((Vec3::MAX, Vec3::MIN), |(lo, hi), p| (lo.min(*p), hi.max(*p)));
        let origin = (lo / CELL).floor() * CELL;
        let cells = (((hi - origin) / CELL).floor().as_ivec3() + IVec3::ONE).max(IVec3::ONE);
        let n = (cells.x * cells.y * cells.z) as usize;
        let range = |t: &[Vec3; 3]| {
            let (a, b) = t.iter().fold((Vec3::MAX, Vec3::MIN), |(lo, hi), p| (lo.min(*p), hi.max(*p)));
            let a = ((a - origin) / CELL).floor().as_ivec3().clamp(IVec3::ZERO, cells - 1);
            let b = ((b - origin) / CELL).floor().as_ivec3().clamp(IVec3::ZERO, cells - 1);
            (a, b)
        };
        let index = |c: IVec3| (c.x + cells.x * (c.y + cells.y * c.z)) as usize;
        let mut counts = vec![0u32; n + 1];
        for t in &tris {
            let (a, b) = range(t);
            for z in a.z..=b.z {
                for y in a.y..=b.y {
                    for x in a.x..=b.x {
                        counts[index(IVec3::new(x, y, z)) + 1] += 1;
                    }
                }
            }
        }
        for i in 0..n {
            counts[i + 1] += counts[i];
        }
        let starts = counts.clone();
        let mut fill = counts;
        let mut list = vec![0u32; starts[n] as usize];
        for (k, t) in tris.iter().enumerate() {
            let (a, b) = range(t);
            for z in a.z..=b.z {
                for y in a.y..=b.y {
                    for x in a.x..=b.x {
                        let i = index(IVec3::new(x, y, z));
                        list[fill[i] as usize] = k as u32;
                        fill[i] += 1;
                    }
                }
            }
        }
        TriCollider { origin, cells, starts, list, tris }
    }

    pub fn is_empty(&self) -> bool {
        self.tris.is_empty()
    }

    pub fn triangle_count(&self) -> usize {
        self.tris.len()
    }

    /// Calls `f` with every triangle whose cells meet the box `min..=max`
    /// (a triangle may come more than once).
    pub fn for_each_near(&self, min: Vec3, max: Vec3, mut f: impl FnMut(&[Vec3; 3])) {
        if self.tris.is_empty() {
            return;
        }
        let a = ((min - self.origin) / CELL).floor().as_ivec3();
        let b = ((max - self.origin) / CELL).floor().as_ivec3();
        if b.cmplt(IVec3::ZERO).any() || a.cmpge(self.cells).any() {
            return;
        }
        let (a, b) = (a.max(IVec3::ZERO), b.min(self.cells - 1));
        for z in a.z..=b.z {
            for y in a.y..=b.y {
                for x in a.x..=b.x {
                    let i = (x + self.cells.x * (y + self.cells.y * z)) as usize;
                    for &k in &self.list[self.starts[i] as usize..self.starts[i + 1] as usize] {
                        f(&self.tris[k as usize]);
                    }
                }
            }
        }
    }
}

/// The point of triangle `abc` closest to `p` (Ericson, *Real-Time
/// Collision Detection*, 5.1.5).
pub fn closest_on_triangle(p: Vec3, [a, b, c]: [Vec3; 3]) -> Vec3 {
    let (ab, ac, ap) = (b - a, c - a, p - a);
    let (d1, d2) = (ab.dot(ap), ac.dot(ap));
    if d1 <= 0.0 && d2 <= 0.0 {
        return a;
    }
    let bp = p - b;
    let (d3, d4) = (ab.dot(bp), ac.dot(bp));
    if d3 >= 0.0 && d4 <= d3 {
        return b;
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        return a + ab * (d1 / (d1 - d3));
    }
    let cp = p - c;
    let (d5, d6) = (ab.dot(cp), ac.dot(cp));
    if d6 >= 0.0 && d5 <= d6 {
        return c;
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        return a + ac * (d2 / (d2 - d6));
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && d4 - d3 >= 0.0 && d5 - d6 >= 0.0 {
        return b + (c - b) * ((d4 - d3) / ((d4 - d3) + (d5 - d6)));
    }
    let denom = 1.0 / (va + vb + vc);
    a + ab * (vb * denom) + ac * (vc * denom)
}

/// A capsule: the segment from `bottom` to `top`, grown by `radius`.
#[derive(Clone, Copy, Debug)]
pub struct Capsule {
    pub bottom: Vec3,
    pub top: Vec3,
    pub radius: f32,
}

impl Capsule {
    /// Spheres along the segment, at most a radius apart: their union is
    /// the capsule to within a few hundredths of its radius.
    fn spheres(&self) -> impl Iterator<Item = Vec3> + '_ {
        let n = ((self.top - self.bottom).length() / self.radius).ceil().max(1.0) as usize;
        (0..=n).map(move |i| self.bottom.lerp(self.top, i as f32 / n as f32))
    }
}

/// Gives the triangles near a box (`min`, `max`) to a callback.
pub type Near<'a> = dyn Fn(Vec3, Vec3, &mut dyn FnMut(&[Vec3; 3])) + 'a;

/// A contact found by [`resolve_capsule`]: the direction it was pushed.
#[derive(Clone, Copy, Debug)]
pub struct Contact {
    pub normal: Vec3,
}

/// Pushes `capsule` out of the triangles `near` gives for a box, in up to
/// `rounds` rounds (each takes the deepest overlap). Faces are wound toward
/// the empty side: a sphere behind a face it overlaps (inside the rock) is
/// pushed out along the face's normal. Returns how far it moved and the
/// contacts.
pub fn resolve_capsule(
    capsule: Capsule,
    rounds: usize,
    near: &Near,
) -> (Vec3, Vec<Contact>) {
    let mut moved = Vec3::ZERO;
    let mut contacts = Vec::new();
    let r = capsule.radius;
    for _ in 0..rounds {
        let c = Capsule { bottom: capsule.bottom + moved, top: capsule.top + moved, radius: r };
        let lo = c.bottom.min(c.top) - Vec3::splat(r);
        let hi = c.bottom.max(c.top) + Vec3::splat(r);
        // The deepest overlap of any sphere with any triangle.
        let mut best: Option<(f32, Vec3)> = None;
        near(lo, hi, &mut |t: &[Vec3; 3]| {
            let face = (t[1] - t[0]).cross(t[2] - t[0]).normalize_or_zero();
            for s in c.spheres() {
                let q = closest_on_triangle(s, *t);
                let d = s - q;
                let dist = d.length();
                if dist >= r {
                    continue;
                }
                let front = d.dot(face) >= 0.0;
                let (depth, normal) = if front && dist > 1e-5 { (r - dist, d / dist) } else { (r + dist, face) };
                if best.is_none_or(|(b, _)| depth > b) {
                    best = Some((depth, normal));
                }
            }
        });
        let Some((depth, normal)) = best else { break };
        moved += normal * (depth + 1e-4);
        contacts.push(Contact { normal });
    }
    (moved, contacts)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A flat floor at height `y`, facing up, from -10 to 10.
    fn floor(y: f32) -> Surface {
        let p = |x: f32, z: f32| Vec3::new(x, y, z);
        Surface {
            positions: vec![p(-10.0, -10.0), p(10.0, -10.0), p(10.0, 10.0), p(-10.0, 10.0)],
            normals: vec![Vec3::Y; 4],
            weights: vec![[1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]; 4],
            // Counter-clockwise seen from above.
            indices: vec![0, 2, 1, 0, 3, 2],
        }
    }

    fn near(c: &TriCollider) -> Box<Near<'_>> {
        Box::new(move |lo, hi, f| c.for_each_near(lo, hi, |t| f(t)))
    }

    #[test]
    fn the_floor_faces_up() {
        let s = floor(0.0);
        let t: Vec<Vec3> = s.indices[..3].iter().map(|&i| s.positions[i as usize]).collect();
        assert!((t[1] - t[0]).cross(t[2] - t[0]).y > 0.0);
    }

    #[test]
    fn closest_points_on_a_triangle() {
        let t = [Vec3::ZERO, Vec3::X, Vec3::Z];
        assert!((closest_on_triangle(Vec3::new(0.2, 5.0, 0.2), t) - Vec3::new(0.2, 0.0, 0.2)).length() < 1e-6);
        assert_eq!(closest_on_triangle(Vec3::new(-1.0, 0.0, -1.0), t), Vec3::ZERO);
        assert!((closest_on_triangle(Vec3::new(1.0, 0.0, 1.0), t) - Vec3::new(0.5, 0.0, 0.5)).length() < 1e-6);
    }

    #[test]
    fn a_capsule_sinking_into_the_floor_is_pushed_up_onto_it() {
        let c = TriCollider::from_surface(&floor(2.0), Vec3::ZERO);
        let capsule = Capsule { bottom: Vec3::new(1.0, 2.1, 1.0), top: Vec3::new(1.0, 3.1, 1.0), radius: 0.4 };
        let (moved, contacts) = resolve_capsule(capsule, 4, &near(&c));
        assert!((capsule.bottom.y + moved.y - 2.4).abs() < 1e-3, "rests at {}", capsule.bottom.y + moved.y);
        assert!(moved.x.abs() < 1e-5 && moved.z.abs() < 1e-5);
        assert!(contacts.iter().all(|c| c.normal.y > 0.99));
    }

    #[test]
    fn a_capsule_fallen_just_under_the_floor_comes_back_up() {
        // Behind the face (inside the rock): out along the normal.
        let c = TriCollider::from_surface(&floor(0.0), Vec3::ZERO);
        let capsule = Capsule { bottom: Vec3::new(0.0, -0.1, 0.0), top: Vec3::new(0.0, 0.9, 0.0), radius: 0.4 };
        let (moved, _) = resolve_capsule(capsule, 6, &near(&c));
        assert!(capsule.bottom.y + moved.y >= 0.399, "bottom at {}", capsule.bottom.y + moved.y);
    }

    #[test]
    fn a_capsule_clear_of_the_floor_stays_put() {
        let c = TriCollider::from_surface(&floor(0.0), Vec3::new(0.0, 0.0, 0.0));
        let capsule = Capsule { bottom: Vec3::new(0.0, 0.5, 0.0), top: Vec3::new(0.0, 1.5, 0.0), radius: 0.4 };
        let (moved, contacts) = resolve_capsule(capsule, 4, &near(&c));
        assert_eq!(moved, Vec3::ZERO);
        assert!(contacts.is_empty());
    }

    #[test]
    fn the_grid_finds_triangles_only_near_the_box() {
        let c = TriCollider::from_surface(&floor(0.0), Vec3::new(100.0, 0.0, 0.0));
        let mut n = 0;
        c.for_each_near(Vec3::new(100.0, -1.0, 0.0), Vec3::new(101.0, 1.0, 1.0), |_| n += 1);
        assert!(n > 0);
        let mut far = 0;
        c.for_each_near(Vec3::new(0.0, -1.0, 0.0), Vec3::new(1.0, 1.0, 1.0), |_| far += 1);
        assert_eq!(far, 0);
    }
}
