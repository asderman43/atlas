//! Octant links: which faces a straight line can join through an octant
//! (`docs/occluder/octant-connectivity.md`).
//!
//! **Components.** The triangle table keeps empty corners apart on every
//! ambiguous face, and no cell joins two empty corners that no path of
//! empty edges joins (`atlas_mesh` test
//! `empty_corners_join_only_along_empty_edges`). So two empty samples lie in
//! one piece of open space only if a chain of empty samples, each a step
//! along one axis from the last, joins them: open space splits into the
//! 6-connected **components** of empty samples ([`Components`]), and the
//! closed surface between two of them stops every line from one to the
//! other.
//!
//! **Links.** A straight line moves one way along each axis. Through an
//! octant (30 cells a side) it passes a chain of cells, each a step in one
//! of its directions from the last, crossing each time a cell square whose
//! empty part holds the crossing point: a square with an empty corner of
//! the line's component `K` (an empty point on a square joins, inside it,
//! an empty corner; on an edge, along the edge). So for a set of signs, an
//! entry face `a` and an exit face `b`, [`OctantLinks`] holds whether some
//! component has such a monotone chain of squares from `a` to `b`. A full
//! face has no square with an empty corner: the full-face rule
//! (`zones.rs`) is a special case.
//!
//! **The walk** ([`link_walk`]): entered through face `a`, an octant is
//! left only through a face `b` it links `a` to, for some signs a line from
//! the eye box can have there. Same-level neighbours share the samples of
//! their face, so the line's point there is empty on both sides. Across a
//! change of level it may not be (a fine tunnel ending on a coarse face):
//! the octant entered is then taken as entered from anywhere, left through
//! any face that isn't full, as the octants round the eye are.

use bevy_math::prelude::*;
use bevy_platform::collections::HashMap;

use atlas_mesh::Masks;
use atlas_voxel::APRON;
use atlas_world::lod::NodeKey;

use crate::{
    occlusion::{Tree, CELLS},
    zones::{zone_box, zone_index, zone_of, ZoneReach},
};

/// Cells an octant side.
pub const HALF: usize = CELLS / 2;

/// Samples a side of an octant's rows: its cells and the far face.
const SIDE: usize = HALF + 1;

/// Faces in order `−x +x −y +y −z +z`: `2 axis + high`.
pub const fn face(axis: usize, high: bool) -> usize {
    2 * axis + high as usize
}

/// The 6-connected components of the empty samples in a box of a buffer:
/// `n + 1` samples a side from `lo` (`n` cells), labelled by runs along x.
pub struct Components {
    lo: UVec3,
    n: usize,
    /// Per local row (`y + (n + 1) z`), where its runs start in `runs`.
    starts: Vec<u32>,
    /// Each run's samples, as the buffer's bits.
    runs: Vec<u64>,
    /// Each run's component.
    label: Vec<u32>,
    /// Per component, the box faces it has a sample on ([`face`] bits).
    pub faces: Vec<u8>,
}

/// Union-find over runs, by index.
fn find(parent: &mut [u32], mut i: u32) -> u32 {
    while parent[i as usize] != i {
        let up = parent[parent[i as usize] as usize];
        parent[i as usize] = up;
        i = up;
    }
    i
}

impl Components {
    /// The empty samples `lo ..= lo + n` of `masks` (`lo.x + n` < 64).
    pub fn of_box(masks: &Masks, lo: UVec3, n: usize) -> Components {
        let s = n + 1;
        let xs = (u64::MAX >> (63 - n)) << lo.x;
        Self::of_layers(lo, n, &[(0..s * s).map(|r| !masks.row(lo.y as usize + r % s, lo.z as usize + r / s) & xs).collect()])
    }

    /// Those of several sets of samples of the box, apart (a row per (y, z),
    /// the buffer's bits; no sample in two sets): samples of two sets are in
    /// two components, however they touch.
    pub(crate) fn of_layers(lo: UVec3, n: usize, layers: &[Vec<u64>]) -> Components {
        let s = n + 1;
        let (x0, x1) = (lo.x as usize, lo.x as usize + n);
        let mut starts = Vec::with_capacity(s * s + 1);
        let (mut runs, mut layer) = (Vec::new(), Vec::new());
        for row in 0..s * s {
            starts.push(runs.len() as u32);
            for (l, rows) in layers.iter().enumerate() {
                let mut bits = rows[row];
                while bits != 0 {
                    let start = bits.trailing_zeros();
                    let len = (!(bits >> start)).trailing_zeros();
                    let run = (u64::MAX >> (64 - len)) << start;
                    runs.push(run);
                    layer.push(l as u8);
                    bits &= !run;
                }
            }
        }
        starts.push(runs.len() as u32);
        let mut parent: Vec<u32> = (0..runs.len() as u32).collect();
        let row_runs = |row: usize| starts[row] as usize..starts[row + 1] as usize;
        for z in 0..s {
            for y in 0..s {
                let row = y + s * z;
                for i in row_runs(row) {
                    for other in [(y > 0).then(|| row - 1), (z > 0).then(|| row - s)].into_iter().flatten() {
                        for j in row_runs(other) {
                            if runs[i] & runs[j] != 0 && layer[i] == layer[j] {
                                let (a, b) = (find(&mut parent, i as u32), find(&mut parent, j as u32));
                                parent[a.max(b) as usize] = a.min(b);
                            }
                        }
                    }
                }
            }
        }
        // Dense labels in order of first run, and each component's faces.
        let mut label = vec![u32::MAX; runs.len()];
        let mut faces = Vec::new();
        for z in 0..s {
            for y in 0..s {
                for i in row_runs(y + s * z) {
                    let root = find(&mut parent, i as u32) as usize;
                    if label[root] == u32::MAX {
                        label[root] = faces.len() as u32;
                        faces.push(0u8);
                    }
                    let c = label[root];
                    label[i] = c;
                    let run = runs[i];
                    let f = &mut faces[c as usize];
                    *f |= (run >> x0 & 1) as u8 | ((run >> x1 & 1) as u8) << 1;
                    *f |= ((y == 0) as u8) << 2 | ((y == n) as u8) << 3 | ((z == 0) as u8) << 4 | ((z == n) as u8) << 5;
                }
            }
        }
        Components { lo, n, starts, runs, label, faces }
    }

    /// Components, of all sizes.
    pub fn len(&self) -> usize {
        self.faces.len()
    }

    pub fn is_empty(&self) -> bool {
        self.faces.is_empty()
    }

    /// The component of sample `p` (local to the box), if it is empty.
    pub fn at(&self, p: UVec3) -> Option<u32> {
        let row = p.y as usize + (self.n + 1) * p.z as usize;
        let bit = 1u64 << (self.lo.x + p.x);
        (self.starts[row] as usize..self.starts[row + 1] as usize).find(|&i| self.runs[i] & bit != 0).map(|i| self.label[i])
    }

    /// The runs of local sample row (`y`, `z`), as the buffer's bits, each
    /// with its component.
    pub fn row_runs(&self, y: usize, z: usize) -> impl Iterator<Item = (u64, u32)> + '_ {
        let row = y + (self.n + 1) * z;
        (self.starts[row] as usize..self.starts[row + 1] as usize).map(|i| (self.runs[i], self.label[i]))
    }

    /// Per component touching at least two faces (the only ones that can
    /// link), its rows.
    fn linking_rows(&self) -> Vec<(u32, Vec<u64>)> {
        let s = self.n + 1;
        let mut out: Vec<(u32, Vec<u64>)> = Vec::new();
        let mut slot = vec![u32::MAX; self.len()];
        for (c, f) in self.faces.iter().enumerate() {
            if f.count_ones() >= 2 {
                slot[c] = out.len() as u32;
                out.push((c as u32, vec![0; s * s]));
            }
        }
        for row in 0..s * s {
            for i in self.starts[row] as usize..self.starts[row + 1] as usize {
                if let Some((_, rows)) = out.get_mut(slot[self.label[i] as usize] as usize) {
                    rows[row] |= self.runs[i];
                }
            }
        }
        out
    }
}

/// How tightly a link is worked out (`docs/occluder/octant-connectivity.md`, the
/// census compares them).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rule {
    /// Monotone through squares with any empty corner.
    Open,
    /// [`Rule::Open`], and some component touches both faces.
    Touch,
    /// Monotone through squares with a corner of one component.
    Tight,
}

/// Per octant, 36 link bits: 4 sign sets (+x, ±y, ±z) × entry axis × exit
/// axis, bit `9 set + 3 entry + exit` ([`OctantLinks::bit`]). The other 4
/// sign sets are these reversed: a monotone chain backwards is one for the
/// opposite signs. Bits 36–41: per [`face`], whether it has an empty
/// sample (not full), for an octant entered from anywhere.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OctantLinks(pub [u64; 8]);

/// Every link of an octant.
const ALL_LINKS: u64 = (1 << 36) - 1;

/// Where the open-face bits start.
const FACES: u32 = 36;

/// Every link and face of an octant.
const ALL: u64 = (1 << (FACES + 6)) - 1;

impl OctantLinks {
    /// No solid sample: everything links. All solid: nothing does.
    pub fn uniform(solid: bool) -> OctantLinks {
        OctantLinks([if solid { 0 } else { ALL }; 8])
    }

    /// Whether face `f` of octant `o` has an empty sample.
    pub fn open_face(&self, o: usize, f: usize) -> bool {
        self.0[o] >> (FACES as usize + f) & 1 == 1
    }

    /// Sign set `set`: bit 0 set for −y, bit 1 for −z (x is +).
    const fn bit(set: usize, entry: usize, exit: usize) -> u64 {
        1 << (9 * set + 3 * entry + exit)
    }

    /// Whether a line with `signs` (true: +) along x, y, z crossing octant
    /// `o` can enter through its face across axis `entry` and leave through
    /// its face across `exit` (the faces its signs put first and last).
    pub fn joins(&self, o: usize, signs: [bool; 3], entry: usize, exit: usize) -> bool {
        let w = self.0[o];
        if signs[0] {
            w & Self::bit(!signs[1] as usize | (!signs[2] as usize) << 1, entry, exit) != 0
        } else {
            // Reversed: the opposite signs, exit and entry swapped.
            w & Self::bit(signs[1] as usize | (signs[2] as usize) << 1, exit, entry) != 0
        }
    }

    /// Links set, of all.
    pub fn count(&self) -> (usize, usize) {
        (self.0.iter().map(|w| (w & ALL_LINKS).count_ones() as usize).sum(), 8 * 36)
    }

    /// Octant `o`'s links set, of 36.
    pub fn count_of(&self, o: usize) -> usize {
        (self.0[o] & ALL_LINKS).count_ones() as usize
    }

    /// From a chunk buffer's masks.
    pub fn of_masks(masks: &Masks, rule: Rule) -> OctantLinks {
        let mut out = OctantLinks::default();
        for o in 0..8 {
            out.0[o] = octant_links(masks, zone_index(2, o), rule);
        }
        out
    }
}

/// One octant's bits.
fn octant_links(masks: &Masks, o: UVec3, rule: Rule) -> u64 {
    let lo = UVec3::splat(APRON as u32) + o * HALF as u32;
    let xs = (u64::MAX >> (63 - HALF)) << lo.x;
    let empty = |y: usize, z: usize| !masks.row(lo.y as usize + y, lo.z as usize + z) & xs;
    let mut faces = 0u64;
    for i in 0..SIDE {
        for j in 0..SIDE {
            let (yz, y0, y1, z0, z1) = (empty(i, j), empty(0, i), empty(HALF, i), empty(i, 0), empty(i, HALF));
            faces |= (yz >> lo.x & 1) | (yz >> (lo.x + HALF as u32) & 1) << 1;
            faces |= ((y0 != 0) as u64) << 2 | ((y1 != 0) as u64) << 3 | ((z0 != 0) as u64) << 4 | ((z1 != 0) as u64) << 5;
        }
    }
    links(masks, o, rule) & ALL_LINKS | faces << FACES
}

/// One octant's 36 link bits.
fn links(masks: &Masks, o: UVec3, rule: Rule) -> u64 {
    let lo = UVec3::splat(APRON as u32) + o * HALF as u32;
    // Uniform octants first: no sweep needed.
    let (mut and, mut or) = (u64::MAX, 0u64);
    for z in 0..SIDE {
        for y in 0..SIDE {
            let r = masks.row(lo.y as usize + y, lo.z as usize + z);
            and &= r;
            or |= r;
        }
    }
    let xs = (u64::MAX >> (63 - HALF)) << lo.x;
    if and & xs == xs {
        return 0;
    }
    if or & xs == 0 {
        return ALL_LINKS;
    }
    let empty: Vec<u64> = (0..SIDE * SIDE).map(|r| !masks.row(lo.y as usize + r % SIDE, lo.z as usize + r / SIDE) & xs).collect();
    if rule == Rule::Open {
        return links_of(&empty, lo.x, ALL_LINKS);
    }
    let comps = Components::of_box(masks, lo, HALF);
    let linking = comps.linking_rows();
    // The pairs some component touches.
    let mut touched = 0u64;
    for (c, _) in &linking {
        touched |= pairs_touched(comps.faces[*c as usize]);
    }
    if rule == Rule::Touch {
        return links_of(&empty, lo.x, touched) & touched;
    }
    // One component holding every empty sample: its links are the open ones.
    if comps.len() == 1 {
        return links_of(&empty, lo.x, ALL_LINKS);
    }
    let mut out = 0;
    for (c, rows) in &linking {
        let want = pairs_touched(comps.faces[*c as usize]) & !out;
        if want != 0 {
            out |= links_of(rows, lo.x, want);
        }
    }
    out
}

/// The entry and exit faces of sign set `set` across each axis.
const fn set_faces(set: usize) -> ([usize; 3], [usize; 3]) {
    let (ny, nz) = (set & 1 == 1, set & 2 == 2);
    ([face(0, false), face(1, ny), face(2, nz)], [face(0, true), face(1, !ny), face(2, !nz)])
}

/// The link bits whose entry and exit faces are both among `faces`.
fn pairs_touched(faces: u8) -> u64 {
    let mut out = 0;
    for set in 0..4 {
        let (entries, exits) = set_faces(set);
        for (e, entry) in entries.iter().enumerate() {
            for (x, exit) in exits.iter().enumerate() {
                if faces >> entry & 1 == 1 && faces >> exit & 1 == 1 {
                    out |= OctantLinks::bit(set, e, x);
                }
            }
        }
    }
    out
}

/// The links of sample rows `s` (an octant's, local (y, z), bits at the
/// buffer's x from `x0`): one sweep per sign set and entry axis that
/// `want` asks a bit of.
fn links_of(s: &[u64], x0: u32, want: u64) -> u64 {
    let mut out = 0;
    // Each local row's quad: the samples its cells read.
    let quad: Vec<u64> = (0..HALF * HALF).map(|i| {
        let (y, z) = (i % HALF, i / HALF);
        s[y + SIDE * z] | s[y + 1 + SIDE * z] | s[y + SIDE * (z + 1)] | s[y + 1 + SIDE * (z + 1)]
    }).collect();
    let mut reached = vec![0u64; HALF * HALF];
    for set in 0..4 {
        for entry in 0..3 {
            let bits = (0..3).fold(0, |m, x| m | OctantLinks::bit(set, entry, x));
            if want & bits == 0 {
                continue;
            }
            let exits = sweep(s, &quad, &mut reached, x0, set, entry);
            for x in 0..3 {
                if exits >> x & 1 == 1 {
                    out |= OctantLinks::bit(set, entry, x);
                }
            }
        }
    }
    out
}

/// Spreads the cells `seed` along +x, from a cell to the next only where
/// the square between them (bit x + 1 of `step`) has an empty corner;
/// Kogge–Stone, 6 rounds.
fn fill_right(seed: u64, mut step: u64) -> u64 {
    let mut f = seed;
    for s in [1, 2, 4, 8, 16, 32] {
        f |= (f << s) & step;
        step &= step << s;
    }
    f
}

/// One sweep: the cells a monotone chain (sign set `set`: +x, ±y, ±z)
/// reaches from the squares of the entry face across `entry` that have a
/// corner in `s`; returns the exit axes reached (bit per axis).
fn sweep(s: &[u64], quad: &[u64], r: &mut [u64], x0: u32, set: usize, entry: usize) -> u8 {
    let (ny, nz) = (set & 1 == 1, set & 2 == 2);
    let cells = (u64::MAX >> (64 - HALF)) << x0;
    let inner = (u64::MAX >> (64 - (HALF - 1))) << (x0 + 1);
    let (last_x, far_x) = (x0 + HALF as u32 - 1, x0 + HALF as u32);
    // The cells over a square with a corner in `s`, from the two sample
    // rows bounding it.
    let square = |a: u64, b: u64| {
        let m = a | b;
        (m | m >> 1) & cells
    };
    // A y plane at local sample y, for cells of row z; a z plane at z, for
    // cells of row y.
    let y_plane = |y: usize, z: usize| square(s[y + SIDE * z], s[y + SIDE * (z + 1)]);
    let z_plane = |y: usize, z: usize| square(s[y + SIDE * z], s[y + 1 + SIDE * z]);
    let order = |neg: bool, i: usize| if neg { HALF - 1 - i } else { i };
    let mut exits = 0u8;
    for zi in 0..HALF {
        let z = order(nz, zi);
        for yi in 0..HALF {
            let y = order(ny, yi);
            let q = quad[y + HALF * z];
            let mut seed = 0;
            match entry {
                0 => seed |= q & (1 << x0),
                1 if yi == 0 => seed |= y_plane(if ny { HALF } else { 0 }, z),
                2 if zi == 0 => seed |= z_plane(y, if nz { HALF } else { 0 }),
                _ => {}
            }
            if yi > 0 {
                let (from, plane) = if ny { (y + 1, y + 1) } else { (y - 1, y) };
                seed |= r[from + HALF * z] & y_plane(plane, z);
            }
            if zi > 0 {
                let (from, plane) = if nz { (z + 1, z + 1) } else { (z - 1, z) };
                seed |= r[y + HALF * from] & z_plane(y, plane);
            }
            let f = if seed == 0 { 0 } else { fill_right(seed, q & inner) };
            r[y + HALF * z] = f;
            if f == 0 {
                continue;
            }
            if f >> last_x & q >> far_x & 1 == 1 {
                exits |= 1;
            }
            if yi == HALF - 1 && f & y_plane(if ny { 0 } else { HALF }, z) != 0 {
                exits |= 2;
            }
            if zi == HALF - 1 && f & z_plane(y, if nz { 0 } else { HALF }) != 0 {
                exits |= 4;
            }
        }
    }
    exits
}

/// The octants a line of sight from any eye in `eyes` (a box, all of it in
/// open space) can reach, moving only away from the eyes and leaving an
/// octant entered through face `a` only through a face it links `a` to
/// ([`mod@self`]). An octant round the eyes, or entered across a change of
/// level, is left through any face that isn't full: from the eye no line
/// crosses rock unstopped, and across levels this is the full-face rule's
/// assumption (`zones.rs`). `links` gives a leaf's links; leaves without (still
/// building) are open. `None` if some of the box is in no leaf.
pub fn link_walk(eyes: (Vec3, Vec3), tree: &Tree, links: impl Fn(NodeKey) -> Option<OctantLinks>) -> Option<ZoneReach> {
    /// Entered from anywhere: every face that isn't full is an exit.
    const ANY: u8 = 6;
    let (elo, ehi) = (eyes.0.floor().as_ivec3(), eyes.1.floor().as_ivec3());
    for c in 0..8 {
        let p = IVec3::new([elo.x, ehi.x][c & 1], [elo.y, ehi.y][c >> 1 & 1], [elo.z, ehi.z][c >> 2]);
        tree.leaf_at(p)?;
    }
    let open = OctantLinks::uniform(false);
    // Per (leaf, octant), the faces it was entered through (bit 6: any).
    let mut entered: HashMap<(NodeKey, u8), u8> = HashMap::default();
    let mut queue: Vec<(NodeKey, u8, u8)> = Vec::new();
    let meeting = |key: NodeKey, lo: IVec3, hi: IVec3| {
        let side = HALF as i32 * key.step();
        let at = |p: IVec3| ((p - key.min()).div_euclid(IVec3::splat(side))).clamp(IVec3::ZERO, IVec3::ONE);
        let (a, c) = (at(lo), at(hi - 1));
        (a.z..=c.z).flat_map(move |k| (a.y..=c.y).flat_map(move |j| (a.x..=c.x).map(move |i| zone_of(2, UVec3::new(i as u32, j as u32, k as u32)) as u8)))
    };
    let enter = |entered: &mut HashMap<(NodeKey, u8), u8>, queue: &mut Vec<(NodeKey, u8, u8)>, key: NodeKey, o: u8, via: u8| {
        let bits = entered.entry((key, o)).or_default();
        if *bits & (1 << via | 1 << ANY) == 0 {
            *bits |= 1 << via;
            queue.push((key, o, via));
        }
    };
    let mut near = Vec::new();
    tree.leaves_in(elo, ehi + 1, &mut near);
    for &key in &near {
        for o in meeting(key, elo.max(key.min()), (ehi + 1).min(key.max())) {
            enter(&mut entered, &mut queue, key, o, ANY);
        }
    }
    while let Some((key, o, via)) = queue.pop() {
        let l = links(key).unwrap_or(open);
        let (lo, hi) = zone_box(key, 2, o as usize);
        // Per axis, the signs a line from the eyes can have in the octant.
        let plus = |a: usize| hi[a] as f32 >= eyes.0[a];
        let minus = |a: usize| lo[a] as f32 <= eyes.1[a];
        let mut exits = 0u8;
        if via == ANY {
            for a in 0..3 {
                exits |= (plus(a) as u8) << face(a, true) | (minus(a) as u8) << face(a, false);
            }
            exits &= (0..6).fold(0, |m, f| m | (l.open_face(o as usize, f) as u8) << f);
        } else {
            // Entered across axis `ea` through its low face: moving +.
            let (ea, sign) = (via as usize / 2, via % 2 == 0);
            for set in 0..8 {
                if set >> ea & 1 == 1 {
                    continue; // each choice of the other two signs once
                }
                let mut signs = [set & 1 == 1, set & 2 == 2, set & 4 == 4];
                signs[ea] = sign;
                if (0..3).any(|a| a != ea && !(if signs[a] { plus(a) } else { minus(a) })) {
                    continue;
                }
                for b in 0..3 {
                    if l.joins(o as usize, signs, ea, b) {
                        exits |= 1 << face(b, signs[b]);
                    }
                }
            }
        }
        for f in 0..6 {
            if exits >> f & 1 == 0 {
                continue;
            }
            let (axis, high) = (f / 2, f % 2 == 1);
            let plane = if high { hi[axis] } else { lo[axis] };
            let (mut plo, mut phi) = (lo, hi);
            if high {
                plo[axis] = plane;
                phi[axis] = plane + 1;
            } else {
                plo[axis] = plane - 1;
                phi[axis] = plane;
            }
            near.clear();
            tree.leaves_in(plo, phi, &mut near);
            for &next in &near {
                let via = if next.level == key.level { face(axis, !high) as u8 } else { ANY };
                for q in meeting(next, plo.max(next.min()), phi.min(next.max())) {
                    enter(&mut entered, &mut queue, next, q, via);
                }
            }
        }
    }
    let mut reach = ZoneReach { b: 2, reached: HashMap::default() };
    for (key, o) in entered.keys() {
        reach.reached.entry(*key).or_default().insert(*o as usize);
    }
    Some(reach)
}

#[cfg(test)]
mod tests;
