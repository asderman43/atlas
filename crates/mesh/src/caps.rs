//! Caps: a chunk's rock closed off on a face, so that a chunk is a closed body by itself.
//!
//! A chunk's mesh ends on its faces, along the contour of its samples there. The cap on a face is
//! the part of that plane that is rock by the same samples: its border is that contour, corner
//! for corner. Mesh and six caps together have no open edge (`a_chunk_and_its_caps_are_closed`),
//! whatever lies across the faces. So two chunks of any two levels side by side, each with its
//! cap, leave nothing to see into: where only one side is rock its cap shows, where both are, both
//! caps lie inside the rock.
//!
//! **Nothing of the neighbour is needed**: neither its samples nor its level, only whether to
//! show the cap (`TerrainLod::update_caps`).
//!
//! **When.** A build only takes an [`Outline`] of each face, some 3 KB: its solid samples as bits,
//! and four bytes a vertex (its sun among them). The cap is made of that when it is to be shown, which takes
//! microseconds. Most never are.
//!
//! **How**, as the mesher goes: vertices and triangles counted from the bits, then written
//! straight in the graphics card's format, once each. A vertex' number is its line's first and
//! the bits before it.
//!
//! A cell's rock is one polygon (marching squares; solid corners on a diagonal join, as the
//! mesher has it). Cells wholly rock go by runs, with a corner wherever a cut cell has one, so no
//! edge ends on the middle of another. (But for the chunk's own twelve edges, where two caps meet.)

mod bytes;
mod lines;

use bevy_math::Vec3;

use atlas_voxel::{crossing_t, Material, Sample, VoxelBuffer, APRON};

use crate::{flying_edges::edge_vertex, occlusion::occlude, packed::{light, smooth, sun_torch, Indexes}, sky::{self, Sky}, sun::{self, Sun}, Masks, Packed};

use lines::{count, each, kinds, Line, SIDE};

/// A cell's polygon by its solid corners (a bit each, `(0,0) (1,0) (1,1) (0,1)`): what to walk
/// round it, 0 to 3 a corner, 4 to 7 the crossing after it; and how many.
const POLYGONS: [([u8; 6], u8); 16] = {
    let mut all = [([0; 6], 0); 16];
    let mut case = 0;
    while case < 16 {
        let mut k = 0;
        while k < 4 {
            let (here, next) = (case >> k & 1, case >> ((k + 1) % 4) & 1);
            if here != 0 {
                all[case].0[all[case].1 as usize] = k as u8;
                all[case].1 += 1;
            }
            if here != next {
                all[case].0[all[case].1 as usize] = 4 + k as u8;
                all[case].1 += 1;
            }
            k += 1;
        }
        case += 1;
    }
    all
};

/// How a face lies in the buffer: its plane, and which axes its lines (`u`) and their row (`v`)
/// run along.
#[derive(Clone, Copy)]
struct Plane {
    axes: [usize; 3],
    at: usize,
    /// Whether it is the face at the axis' upper end.
    high: bool,
    /// The number of sample `(0, 0)` in the buffer, and what a step along `u` and `v` adds.
    first: usize,
    strides: [usize; 2],
    /// Whether counter-clockwise in `(u, v)` is seen from inside the chunk.
    inward: bool,
}

impl Plane {
    /// Face `-x, +x, -y, +y, -z, +z` of a buffer of `size` samples a side.
    fn of(face: usize, size: usize) -> Plane {
        // Lines along x where they can be: a mask's rows are.
        let axes = [[1, 2, 0], [0, 2, 1], [0, 1, 2]][face / 2];
        let high = face % 2 == 1;
        let at = if high { size - APRON } else { APRON };
        let [du, dv, across] = axes.map(|axis: usize| size.pow(axis as u32));
        Plane { axes, at, high, first: at * across + APRON * (du + dv), strides: [du, dv], inward: high == (axes[2] == 1) }
    }

    /// The number of sample `(u, v)` in the buffer.
    fn index(&self, u: usize, v: usize) -> usize {
        self.first + u * self.strides[0] + v * self.strides[1]
    }

    fn position(&self, u: f32, v: f32) -> Vec3 {
        let mut p = Vec3::splat(self.at as f32);
        (p[self.axes[0]], p[self.axes[1]]) = (u, v);
        p
    }

    /// Line `v`'s solid samples, of `n`.
    fn solid(&self, masks: &Masks, v: usize, n: usize) -> u64 {
        let row = match self.axes[2] {
            0 => return (0..n).fold(0, |row, u| row | (masks.row(u + APRON, v + APRON) >> self.at & 1) << u),
            1 => masks.row(self.at, v + APRON),
            _ => masks.row(v + APRON, self.at),
        };
        row >> APRON & (u64::MAX >> (64 - n))
    }
}

/// What a chunk keeps of a face, to make its cap of. All of it is the chunk's own.
#[derive(Clone, Debug, PartialEq)]
pub struct Outline {
    size: usize,
    face: usize,
    /// The solid samples, a bit each, a row per line.
    solid: Box<[u64]>,
    /// Per vertex, in the cap's order.
    marks: Box<[Mark]>,
}

/// What the bits don't say of a vertex.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Mark {
    /// The densities its edge goes between; both that of the sample, for a corner.
    ends: [u8; 2],
    /// In the low four bits the channel of its material, [`NONE`] without; in the high ones its
    /// sun `s`.
    kind: u8,
    light: i8,
}

const NONE: u8 = 15;

impl Mark {
    /// `sun` is `s`, 0 to 1; `light` as a normal's w has it.
    fn of(solid: Sample, ends: [Sample; 2], light: i8, sun: f32) -> Mark {
        let channel = solid.material().channel().map_or(NONE, |c| c as u8);
        Mark { ends: ends.map(|s| s.density()), kind: channel | sun::steps(sun) << 4, light }
    }
}

impl Outline {
    /// Of face `face` (`-x, +x, -y, +y, -z, +z`) of a chunk; `None` where that is all air.
    pub fn of(buffer: &VoxelBuffer, masks: &Masks, sky: &Sky, sun: &Sun, face: usize) -> Option<Outline> {
        let size = buffer.size();
        let n = size - 2 * APRON + 1;
        let plane = Plane::of(face, size);
        let solid: Box<[u64]> = (0..n).map(|v| plane.solid(masks, v, n)).collect();
        if solid.iter().all(|&l| l == 0) {
            return None;
        }
        let mut room = [Line::default(); SIDE];
        let (lines, vertices, _) = count(&solid, &mut room);
        let mut marks = Vec::with_capacity(vertices);
        let samples = buffer.samples();
        // One light in all the air: no need to look.
        let even = sky.even();
        let level = |l: u8| light(l as f32 / sky::FULL as f32);
        let [du, dv] = plane.strides;
        for (v, line) in lines.iter().enumerate() {
            // As light as the lightest beside it in the plane: none inside the rock. (The aprons
            // are there beyond the border.)
            marks.extend(each(line.points).map(|u| {
                let at = plane.index(u as usize, v);
                let lightest = even.unwrap_or_else(|| [at - du, at + du, at - dv, at + dv].map(|at| sky.level(at)).into_iter().fold(0, u8::max));
                let p = plane.position((u as usize + APRON) as f32, (v + APRON) as f32);
                Mark::of(samples[at], [samples[at]; 2], level(lightest), sun.beside(masks, [at - du, at + du, at - dv, at + dv], p))
            }));
            // A crossing has the material of its solid end; its light, sky and sun, is that of the
            // chunk's vertex there.
            for (cut, step, axis) in [(line.along, du, 0), (line.across, dv, 1)] {
                marks.extend(each(cut).map(|u| {
                    let at = plane.index(u as usize, v);
                    let ends = [samples[at], samples[at + step]];
                    let mut on = [(u as usize + APRON) as f32, (v + APRON) as f32];
                    on[axis] += crossing_t(ends[0].density(), ends[1].density());
                    let p = plane.position(on[0], on[1]);
                    let mut l = even.map_or_else(|| light(sky.at(masks, p)), level);
                    if sky.occlusion() > 0.0 {
                        // By the normal the mesher gives the vertex.
                        let base = [at % size, at / size % size, at / (size * size)];
                        let mut normal = smooth(edge_vertex(buffer, plane.axes[axis], base).normal, l);
                        occlude(masks, sky.occlusion(), p, &mut normal);
                        l = normal[3];
                    }
                    Mark::of(ends[if ends[0].is_solid() { 0 } else { 1 }], ends, l, sun.at(masks, p))
                }));
            }
        }
        debug_assert_eq!(marks.len(), vertices, "counted another way than written");
        Some(Outline { size, face, solid, marks: marks.into() })
    }

    /// The cap, in buffer-local cells, seen from across the face.
    pub fn cap(&self) -> Packed {
        let plane = Plane::of(self.face, self.size);
        let mut room = [Line::default(); SIDE];
        let (lines, vertices, triangles) = count(&self.solid, &mut room);
        let mut out = Writer::with_room(vertices, 3 * triangles, &plane);
        let mut marks = self.marks.iter();
        let at = |i: usize| (i + APRON) as f32;
        for (v, line) in lines.iter().enumerate() {
            each(line.points).zip(&mut marks).for_each(|(u, m)| out.vertex(plane.position(at(u as usize), at(v)), m));
            // Measured from the lower sample, as the mesher does, so these are its vertices.
            let t = |m: &Mark| crossing_t(m.ends[0], m.ends[1]);
            each(line.along).zip(&mut marks).for_each(|(u, m)| out.vertex(plane.position(at(u as usize) + t(m), at(v)), m));
            each(line.across).zip(&mut marks).for_each(|(u, m)| out.vertex(plane.position(at(u as usize), at(v) + t(m)), m));
        }
        let mut last = &lines[0];
        for line in lines[1..].iter().filter(|l| !l.inside) {
            cells(last, line, lines.len(), &mut out);
            last = line;
        }
        debug_assert_eq!((out.mesh.positions.len(), out.indexes.len()), (vertices, 3 * triangles), "counted another way than written");
        out.done()
    }

    /// Whether all of the face is rock.
    pub fn full(&self) -> bool {
        self.solid.iter().all(|&l| l == u64::MAX >> (64 - self.solid.len()))
    }

    /// Whether a square part of the face is rock: `cells` a side, from owned cell `from` of the
    /// chunk (its axis across the face counts for nothing).
    pub fn rock_over(&self, from: [usize; 3], cells: usize) -> bool {
        let axes = Plane::of(self.face, self.size).axes;
        let part = (u64::MAX >> (63 - cells)) << from[axes[0]];
        self.solid[from[axes[1]]..=from[axes[1]] + cells].iter().all(|l| l & part == part)
    }

    /// What it takes in memory.
    pub fn bytes(&self) -> usize {
        size_of_val(&*self.solid) + size_of_val(&*self.marks)
    }
}

/// The cap of a chunk that is all rock, of one material, in the dark: no sky light, no sun.
pub fn wall(size: usize, face: usize, material: Material) -> Packed {
    let plane = Plane::of(face, size);
    let (lo, hi) = (APRON as f32, (size - APRON) as f32);
    let mut out = Writer::with_room(4, 6, &plane);
    let rock = Sample::new(u8::MAX, material);
    for (u, v) in [(lo, lo), (hi, lo), (hi, hi), (lo, hi)] {
        out.vertex(plane.position(u, v), &Mark::of(rock, [rock, rock], light(0.0), 0.0));
    }
    out.triangle([0, 1, 2]);
    out.triangle([0, 2, 3]);
    out.done()
}

/// The triangles of the cells between lines `a` and `b`.
fn cells(a: &Line, b: &Line, n: usize, out: &mut Writer) {
    let (mut full, cut) = kinds(a.solid, b.solid, n);
    while full != 0 {
        let from = full.trailing_zeros();
        let cells = (full >> from).trailing_ones();
        full &= !(((1 << cells) - 1) << from);
        // From left to right, the corners below and above, whichever is nearer next.
        let run = ((1 << (cells + 1)) - 1) << from;
        let (mut below, mut above) = (a.points & run, b.points & run);
        let (mut l, mut r) = (a.point(from), b.point(from));
        (below, above) = (below & (below - 1), above & (above - 1));
        while below | above != 0 {
            if above == 0 || below != 0 && below.trailing_zeros() <= above.trailing_zeros() {
                out.triangle([l, l + 1, r]);
                l += 1;
                below &= below - 1;
            } else {
                out.triangle([l, r + 1, r]);
                r += 1;
                above &= above - 1;
            }
        }
    }
    for u in each(cut) {
        let case = (a.solid >> u & 3) | (b.solid >> u & 2) << 1 | (b.solid >> u & 1) << 3;
        let (walk, corners) = POLYGONS[case as usize];
        let number = |k: u8| match k {
            0 => a.point(u),
            1 => a.point(u + 1),
            2 => b.point(u + 1),
            3 => b.point(u),
            4 => a.along(u),
            5 => a.across(u + 1),
            6 => b.along(u),
            _ => a.across(u),
        };
        let first = number(walk[0]);
        let mut last = number(walk[1]);
        for &k in &walk[2..corners as usize] {
            let next = number(k);
            out.triangle([first, last, next]);
            last = next;
        }
    }
}

struct Writer {
    mesh: Packed,
    indexes: Vec<u16>,
    inward: bool,
    /// Out of the chunk, across the face.
    outward: [i8; 3],
}

impl Writer {
    fn with_room(vertices: usize, indexes: usize, plane: &Plane) -> Writer {
        // At most two edges and a corner a sample: their numbers fit 16 bits.
        const { assert!(3 * SIDE * SIDE <= u16::MAX as usize) };
        let mesh = Packed {
            positions: Vec::with_capacity(vertices),
            normals: Vec::with_capacity(vertices),
            weights: [Vec::with_capacity(vertices), Vec::with_capacity(vertices)],
            indexes: Indexes::U16(Vec::new()),
            bounds: (Vec3::INFINITY, Vec3::NEG_INFINITY),
        };
        let mut outward = [0; 3];
        outward[plane.axes[2]] = if plane.high { 127 } else { -127 };
        Writer { mesh, indexes: Vec::with_capacity(indexes), inward: plane.inward, outward }
    }

    fn vertex(&mut self, p: Vec3, mark: &Mark) {
        let m = &mut self.mesh;
        m.bounds = (m.bounds.0.min(p), m.bounds.1.max(p));
        m.positions.push(p.to_array());
        // Flat, and no slope but the plane's own, so all of it is textured from one side.
        let [x, y, z] = self.outward;
        m.normals.push([x, y, z, -mark.light]);
        let mut weights = [[0; 4]; 2];
        let channel = (mark.kind & 15) as usize;
        if mark.kind & 15 != NONE {
            weights[channel / 4][channel % 4] = 255;
        }
        weights[1][3] = sun_torch(mark.kind >> 4, 0);
        m.weights[0].push(weights[0]);
        m.weights[1].push(weights[1]);
    }

    /// Counter-clockwise in `(u, v)`.
    fn triangle(&mut self, [a, b, c]: [u32; 3]) {
        let [a, b, c] = [a, b, c].map(|v| v as u16);
        self.indexes.extend(if self.inward { [a, c, b] } else { [a, b, c] });
    }

    fn done(self) -> Packed {
        Packed { indexes: Indexes::U16(self.indexes), ..self.mesh }
    }
}

#[cfg(test)]
mod tests;
