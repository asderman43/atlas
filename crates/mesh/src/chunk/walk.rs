//! Numbers for the cut edges, and the triangles of the cut cells, from bits alone.
//!
//! A layer's triangles need the numbers of the edges round it: those in its lower and upper
//! plane and those between. Only these are kept.

#[cfg(target_arch = "x86_64")]
mod eight;

use crate::{flying_edges::EDGES, tables::TRIANGLE_TABLE, Masks};

use super::{count::{Counts, CELLS, CORNERS}, Index, Scratch, FACE, FIRST, LAST, N, OWN, SHARP};

/// Edge numbers are kept in blocks of `N²`: x-edges of an even plane and of an odd one, y-edges
/// the same, and the z-edges of the layer between them. Only the lower 16 bits: a layer has far
/// fewer edges.
const BLOCKS: usize = 5;
/// Eight are written at a time, past a row's last one too.
const ROOM: usize = BLOCKS * N * N + 64;

/// The block of an edge, in a cell whose lower plane is odd or not.
const fn block(odd: usize, axis: usize, up: usize) -> usize {
    match axis {
        0 => odd ^ up,
        1 => 2 + (odd ^ up),
        _ => 4,
    }
}

/// The place of an edge that starts at (x, y) in its block. Along x and y the two edges of a
/// cell that lie side by side are neighbours.
#[inline(always)]
const fn place(axis: usize, x: usize, y: usize) -> usize {
    if axis == 0 { y + N * x } else { x + N * y }
}

/// Per case, how many indexes its triangles have.
const LENGTH: [u8; 256] = {
    let mut out = [0; 256];
    let mut case = 0;
    while case < 256 {
        while (out[case] as usize) < 15 && TRIANGLE_TABLE[case][out[case] as usize] >= 0 {
            out[case] += 1;
        }
        case += 1;
    }
    out
};

/// Fills `vertices` but for their normals, `own` and `mixed`; returns the triangles.
/// `eight` asks for AVX2, BMI1, BMI2 and popcnt.
pub(super) fn walk<I: Index>(masks: &Masks, counts: &Counts, s: &mut Scratch, eight: bool) -> Vec<I> {
    #[cfg(target_arch = "x86_64")]
    if eight {
        // SAFETY: the processor has them.
        return unsafe { walk_avx2(masks, counts, s) };
    }
    let _ = eight;
    plain::<I, false>(masks, counts, s)
}

/// The same code with one operation for a bit's place and four rows at once, but for a cell's
/// triangles.
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,bmi1,bmi2,popcnt")]
fn walk_avx2<I: Index>(masks: &Masks, counts: &Counts, s: &mut Scratch) -> Vec<I> {
    plain::<I, true>(masks, counts, s)
}

/// The cells of a layer that belong to the chunk, a row of bits per y.
struct Layer {
    /// The surface cuts them.
    cut: [u64; N],
    /// They have a solid corner that is flat-shaded, or one that isn't.
    sharp: [u64; N],
    soft: [u64; N],
}

impl Layer {
    const NONE: Layer = Layer { cut: [0; N], sharp: [0; N], soft: [0; N] };

    #[inline(always)]
    fn of(rows: &[u64], faceted: &[u64], z: usize) -> Layer {
        let plane = |rows: &[u64], z: usize| -> [u64; N] { rows[N * z..][..N].try_into().unwrap() };
        let (r, r_) = (plane(rows, z), plane(rows, z + 1));
        let (f, f_) = (plane(faceted, z), plane(faceted, z + 1));
        let mut out = Layer::NONE;
        for y in FIRST..LAST {
            let (all, some) = (r[y] & r[y + 1] & r_[y] & r_[y + 1], r[y] | r[y + 1] | r_[y] | r_[y + 1]);
            let sharp = f[y] | f[y + 1] | f_[y] | f_[y + 1];
            let soft = r[y] & !f[y] | r[y + 1] & !f[y + 1] | r_[y] & !f_[y] | r_[y + 1] & !f_[y + 1];
            out.cut[y] = !(all & all >> 1) & (some | some >> 1) & CELLS;
            out.sharp[y] = (sharp | sharp >> 1) & CELLS;
            out.soft[y] = (soft | soft >> 1) & CELLS;
        }
        out
    }

    /// The cells of row y all of whose triangles have their face's normal.
    #[inline(always)]
    fn faces(&self, y: usize) -> u64 {
        self.sharp[y] & !self.soft[y]
    }
}

/// What is asked of each plane and layer, and where it goes.
struct Walk<'a, I> {
    rows: &'a [u64],
    /// The solid samples that are flat-shaded.
    faceted: &'a [u64],
    /// Per plane, the rows with a cut edge.
    any: &'a [u64; N],
    /// The kept edge numbers.
    ids: &'a mut [u16; ROOM],
    edges: &'a mut [u32],
    uses: &'a mut [u8],
    /// The number of the next vertex.
    next: usize,
    own: &'a mut Vec<u32>,
    mixed: &'a mut Vec<u32>,
    /// The cut cells of a layer.
    cells: &'a mut Vec<u32>,
    /// Those with corners of both kinds: where their triangles start, and end.
    borders: &'a mut Vec<[u32; 2]>,
    out: Vec<I>,
}

#[inline(always)]
fn plain<I: Index, const EIGHT: bool>(masks: &Masks, counts: &Counts, s: &mut Scratch) -> Vec<I> {
    let v = &mut s.vertices;
    v.total = counts.edges;
    // Whole eights are written from any vertex on.
    v.edges.resize(v.edges.len().max(v.total + 8), 0);
    v.uses.resize(v.uses.len().max(v.total + 8), 0);
    s.ids.resize(ROOM, 0);
    s.cells.resize(N * N + 8, 0);
    s.borders.resize(N * N + 1, [0; 2]);
    s.own.clear();
    s.mixed.clear();
    // A cell's triangles are its cut edges less two for each loop they make. An edge is in
    // four cells at most.
    let most = 4 * v.total - 2 * counts.cells;
    s.own.reserve(most + 8);
    s.mixed.reserve(most + 8);
    let mut w = Walk {
        rows: masks.rows(),
        faceted: masks.faceted(),
        any: &counts.rows,
        ids: s.ids.as_mut_slice().try_into().unwrap(),
        edges: &mut v.edges,
        uses: &mut v.uses,
        next: 0,
        own: &mut s.own,
        mixed: &mut s.mixed,
        cells: &mut s.cells,
        borders: &mut s.borders,
        out: Vec::with_capacity(3 * most + 16),
    };
    let mut below = Layer::NONE;
    // Where the numbers of the plane before start.
    let mut first = 0;
    for z in FIRST..=LAST {
        let here = if z < LAST { Layer::of(w.rows, w.faceted, z) } else { Layer::NONE };
        let start = w.next;
        w.number::<0>(z, &below, &here);
        v.ends[z][0] = w.next;
        w.number::<1>(z, &below, &here);
        v.ends[z][1] = w.next;
        if z > FIRST {
            // Both planes of the layer below have their numbers now, and its z-edges still.
            w.triangles::<EIGHT>(z - 1, &below, first);
        }
        w.number::<2>(z, &below, &here);
        v.ends[z][2] = w.next;
        (below, first) = (here, start);
    }
    debug_assert_eq!(w.next, counts.edges);
    w.out
}

impl<I: Index> Walk<'_, I> {
    /// Numbers the cut edges along `AXIS` that start in plane `z`, between the layers `below`
    /// and `here`.
    #[inline(always)]
    fn number<const AXIS: usize>(&mut self, z: usize, below: &Layer, here: &Layer) {
        let step = [0, 1, N][AXIS];
        let mut left = self.any[z] & if AXIS == 1 { CELLS } else { CORNERS };
        if AXIS == 2 && z == LAST {
            return;
        }
        let ids: &mut [u16] = &mut self.ids[N * N * block(z & 1, AXIS, 0)..][..N * N + 64];
        while left != 0 {
            let y = left.trailing_zeros() as usize;
            left &= left - 1;
            let i = y + N * z;
            let (r, f) = (self.rows[i], self.faceted[i]);
            let cut = if AXIS == 0 { (r ^ r >> 1) & CELLS } else { (r ^ self.rows[i + step]) & CORNERS };
            // The edges at flat-shaded rock, and those in a cell all of whose triangles have
            // their face's normal. Others may be in such a triangle too: `border` finds these.
            let sharp = if AXIS == 0 { f | f >> 1 } else { f | self.faceted[i + step] };
            let mut faced = match AXIS {
                0 => here.faces(y) | here.faces(y - 1) | below.faces(y) | below.faces(y - 1),
                1 => here.faces(y) | below.faces(y),
                _ => here.faces(y) | here.faces(y - 1),
            };
            if AXIS != 0 {
                faced |= faced << 1;
            }
            let (n, mut bits, mut at) = (cut.count_ones() as usize, cut, 0);
            // Eight are written whatever there is, so that there is nothing to guess: what is
            // written past the last is written over by the next row.
            while at < n {
                let v = self.next + at;
                let (edges, uses): (&mut [u32; 8], &mut [u8; 8]) = ((&mut self.edges[v..v + 8]).try_into().unwrap(), (&mut self.uses[v..v + 8]).try_into().unwrap());
                for k in 0..8 {
                    let x = bits.trailing_zeros() as usize;
                    bits &= bits.wrapping_sub(1);
                    edges[k] = (N * i + x) as u32;
                    // (No bit left: x is 64, a place no edge has.)
                    ids[place(AXIS, x, y)] = (v + k) as u16;
                    // OWN, or SHARP and maybe FACE.
                    let (sharp, faced) = (sharp >> (x & 63) & 1, (sharp & faced) >> (x & 63) & 1);
                    uses[k] = OWN + sharp as u8 * (SHARP - OWN) + faced as u8 * FACE;
                }
                at += 8;
            }
            self.next += n;
        }
    }

    /// The triangles of layer `z`, whose vertices are numbered from `first` on.
    #[inline(always)]
    fn triangles<const EIGHT: bool>(&mut self, z: usize, layer: &Layer, first: usize) {
        let mut n = 0;
        // A cut cell of row y has a cut edge in one of its four rows.
        let any = self.any[z] | self.any[z + 1];
        let mut left = (any | any >> 1) & CELLS;
        while left != 0 {
            let y = left.trailing_zeros() as usize;
            left &= left - 1;
            let mut bits = layer.cut[y];
            let (end, mut at) = (n + bits.count_ones() as usize, n);
            while at < end {
                for cell in &mut self.cells[at..at + 8] {
                    *cell = (N * y) as u32 + bits.trailing_zeros();
                    bits &= bits.wrapping_sub(1);
                }
                at += 8;
            }
            n = end;
        }
        let rows: &[u64; 2 * N] = self.rows[N * z..][..2 * N].try_into().unwrap();
        let mut borders = 0;
        for &cell in &self.cells[..n] {
            let (x, y) = (cell as usize % N, cell as usize / N % N);
            let four = |i: usize| (rows[i % (2 * N)] >> x & 3) as usize;
            let case = 255 ^ (four(y) | four(y + 1) << 2 | four(y + N) << 4 | four(y + N + 1) << 6);
            let length = LENGTH[case] as usize;
            let (soft, sharp) = (layer.soft[y] >> x & 1, layer.sharp[y] >> x & 1);
            let have = self.out.len();
            debug_assert!(have + 16 <= self.out.capacity() && self.own.len() + 8 <= self.own.capacity(), "{have} indexes, room for {}", self.out.capacity());
            // SAFETY: `plain` made room for every triangle there can be and 16 indexes more, 8
            // triangles in `own`; what is written past the ends isn't counted.
            unsafe {
                let to = self.out.as_mut_ptr().add(have);
                #[cfg(target_arch = "x86_64")]
                if EIGHT {
                    eight::cell(self.ids, z & 1, x, y, case, first, to);
                }
                if !EIGHT {
                    for k in 0..length {
                        let (axis, at) = EDGES[TRIANGLE_TABLE[case][k] as usize];
                        let id = self.ids[N * N * block(z & 1, axis, at[2]) + place(axis, x + at[0], y + at[1])];
                        to.add(k).write(I::of(first + id.wrapping_sub(first as u16) as usize));
                    }
                }
                self.out.set_len(have + length);
                let own = self.own.as_mut_ptr().add(self.own.len());
                for t in 0..5 {
                    own.add(t).write((have + 3 * t) as u32);
                }
                self.own.set_len(self.own.len() + if soft & !sharp != 0 { length / 3 } else { 0 });
            }
            self.borders[borders] = [have as u32, (have + length) as u32];
            borders += (soft & sharp) as usize;
        }
        for k in 0..borders {
            let [from, to] = self.borders[k];
            self.border(from as usize, to as usize);
        }
    }

    /// The triangles of a cell with corners of both kinds: indexes `from..to`.
    #[inline(always)]
    fn border(&mut self, from: usize, to: usize) {
        for t in (from..to).step_by(3) {
            let v = [self.out[t].at(), self.out[t + 1].at(), self.out[t + 2].at()];
            let uses = &mut *self.uses;
            let kinds = [uses[v[0]] & SHARP, uses[v[1]] & SHARP, uses[v[2]] & SHARP];
            let face = kinds[0] & kinds[1] & kinds[2] != 0;
            for v in v {
                uses[v] |= if face { FACE } else { OWN };
            }
            debug_assert!(self.own.len() < self.own.capacity() && self.mixed.len() < self.mixed.capacity());
            // SAFETY: there is room for every triangle.
            unsafe {
                self.own.as_mut_ptr().add(self.own.len()).write(t as u32);
                self.own.set_len(self.own.len() + !face as usize);
                self.mixed.as_mut_ptr().add(self.mixed.len()).write(t as u32);
                self.mixed.set_len(self.mixed.len() + (!face && kinds != [0; 3]) as usize);
            }
        }
    }
}
