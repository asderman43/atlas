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

/// In the list of a layer's cells, `x + N y`, the bits from here on are its case.
const CASE: u32 = 12;
const _: () = assert!(N * N <= 1 << CASE);

/// A cell of that list: where it is, and its case.
#[inline(always)]
fn listed(cell: u32) -> (usize, usize, usize) {
    let at = cell as usize & ((1 << CASE) - 1);
    (at % N, at / N, cell as usize >> CASE)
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

/// Of a row's edges, those at flat-shaded rock, and of these those with [`FACE`]: a bit each, in
/// the edges' order.
struct Kinds {
    sharp: u64,
    faced: u64,
}

impl Kinds {
    #[inline(always)]
    fn of<const EIGHT: bool>(cut: u64, sharp: u64, faced: u64) -> Kinds {
        #[cfg(target_arch = "x86_64")]
        if EIGHT {
            // SAFETY: the processor has BMI2 where `EIGHT` is asked for.
            return unsafe { Kinds { sharp: std::arch::x86_64::_pext_u64(sharp, cut), faced: std::arch::x86_64::_pext_u64(faced, cut) } };
        }
        let (mut out, mut left, mut k) = (Kinds { sharp: 0, faced: 0 }, cut, 0);
        while left != 0 {
            let x = left.trailing_zeros();
            left &= left - 1;
            out.sharp |= (sharp >> x & 1) << k;
            out.faced |= (faced >> x & 1) << k;
            k += 1;
        }
        out
    }

    /// The next eight's: [`OWN`], or [`SHARP`] and maybe [`FACE`].
    #[inline(always)]
    fn eight<const EIGHT: bool>(&mut self) -> [u8; 8] {
        const ONES: u64 = u64::from_ne_bytes([1; 8]);
        // A byte for each of the lowest eight bits.
        let bytes = |bits: u64| {
            #[cfg(target_arch = "x86_64")]
            if EIGHT {
                // SAFETY: as in `of`.
                return unsafe { std::arch::x86_64::_pdep_u64(bits, ONES) };
            }
            (0..8).fold(0, |all, k| all | (bits >> k & 1) << (8 * k))
        };
        let all = ONES * OWN as u64 + bytes(self.sharp) * (SHARP - OWN) as u64 + bytes(self.faced) * FACE as u64;
        self.sharp >>= 8;
        self.faced >>= 8;
        all.to_le_bytes()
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
    /// Where the triangles start of those with corners of both kinds.
    borders: &'a mut Vec<u32>,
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
    s.borders.resize(5 * N * N, 0);
    s.own.clear();
    s.mixed.clear();
    // A cell's triangles are its cut edges less two for each loop they make. An edge is in
    // four cells at most.
    let most = 4 * v.total - 2 * counts.cells;
    s.own.reserve(most + 5 * N * N);
    s.mixed.reserve(most);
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
    #[allow(clippy::needless_range_loop)] // z is a place in more than `ends`.
    for z in FIRST..=LAST {
        let here = if z < LAST { Layer::of(w.rows, w.faceted, z) } else { Layer::NONE };
        let start = w.next;
        w.number::<0, EIGHT>(z, &below, &here);
        v.ends[z][0] = w.next;
        w.number::<1, EIGHT>(z, &below, &here);
        v.ends[z][1] = w.next;
        if z > FIRST {
            // Both planes of the layer below have their numbers now, and its z-edges still.
            w.triangles::<EIGHT>(z - 1, &below, first);
        }
        w.number::<2, EIGHT>(z, &below, &here);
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
    fn number<const AXIS: usize, const EIGHT: bool>(&mut self, z: usize, below: &Layer, here: &Layer) {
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
            // their face's normal. Others may be in such a triangle too: `borders` finds these.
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
            // The kinds, in the edges' order.
            let mut kinds = Kinds::of::<EIGHT>(cut, sharp, sharp & faced);
            // Eight are written whatever there is, so that there is nothing to guess: what is
            // written past the last is written over by the next row.
            while at < n {
                let v = self.next + at;
                let (edges, uses): (&mut [u32; 8], &mut [u8; 8]) = ((&mut self.edges[v..v + 8]).try_into().unwrap(), (&mut self.uses[v..v + 8]).try_into().unwrap());
                *uses = kinds.eight::<EIGHT>();
                for (k, edge) in edges.iter_mut().enumerate() {
                    // (No bit left: 64, taken as 0, a place no edge has.)
                    let x = bits.trailing_zeros() as usize & 63;
                    bits &= bits.wrapping_sub(1);
                    *edge = (N * i + x) as u32;
                    ids[place(AXIS, x, y)] = (v + k) as u16;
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
        // In three short loops, each with little to keep in mind: the cases, the indexes, and
        // which triangles have vertices of what kind.
        let rows: &[u64; 2 * N] = self.rows[N * z..][..2 * N].try_into().unwrap();
        let cells = &mut self.cells[..n];
        for cell in &mut *cells {
            let (x, y, _) = listed(*cell);
            let four = |i: usize| (rows[i % (2 * N)] >> x) as u32 & 3;
            let case = 255 ^ (four(y) | four(y + 1) << 2 | four(y + N) << 4 | four(y + N + 1) << 6);
            *cell |= case << CASE;
        }
        let start = self.out.len();
        
        // SAFETY: `plain` made room for every triangle there can be and 16 indexes more; what is
        // written past the end isn't counted.
        unsafe {
            let mut to = self.out.as_mut_ptr().add(start);
            for &cell in &*cells {
                let (x, y, case) = listed(cell);
                #[cfg(target_arch = "x86_64")]
                if EIGHT {
                    eight::cell(self.ids, z & 1, x, y, case, first, to);
                }
                if !EIGHT {
                    for k in 0..LENGTH[case] as usize {
                        let (axis, at) = EDGES[TRIANGLE_TABLE[case][k] as usize];
                        let id = self.ids[N * N * block(z & 1, axis, at[2]) + place(axis, x + at[0], y + at[1])];
                        to.add(k).write(I::of(first + id.wrapping_sub(first as u16) as usize));
                    }
                }
                to = to.add(LENGTH[case] as usize);
            }
            let have = to.offset_from(self.out.as_ptr()) as usize;
            debug_assert!(have + 16 <= self.out.capacity(), "{have} indexes, room for {}", self.out.capacity());
            self.out.set_len(have);
        }
        let mut have = start as u32;
        let (mut own, mut borders) = (self.own.len(), 0);
        assert!(own + 5 * n <= self.own.capacity() && 5 * n + 5 <= self.borders.len());
        // SAFETY: there is room for five triangles of every cell.
        unsafe {
            let (all_own, all_borders) = (self.own.as_mut_ptr(), self.borders.as_mut_ptr());
            for &cell in &*cells {
                let (x, y, case) = listed(cell);
                let (soft, sharp) = (layer.soft[y] >> x & 1, layer.sharp[y] >> x & 1);
                for t in 0..5 {
                    all_own.add(own + t).write(have + 3 * t as u32);
                    all_borders.add(borders + t).write(have + 3 * t as u32);
                }
                let length = LENGTH[case] as usize;
                own += (soft & !sharp) as usize * (length / 3);
                borders += (soft & sharp) as usize * (length / 3);
                have += length as u32;
            }
            self.own.set_len(own);
        }
        self.borders(borders);
    }

    /// The first so many triangles of `borders`, of cells with corners of both kinds.
    #[inline(always)]
    fn borders(&mut self, n: usize) {
        assert!(self.own.len() + n <= self.own.capacity() && self.mixed.len() + n <= self.mixed.capacity());
        for &t in &self.borders[..n] {
            let i = t as usize;
            let v = [self.out[i].at(), self.out[i + 1].at(), self.out[i + 2].at()];
            let uses = &mut *self.uses;
            let kinds = [uses[v[0]], uses[v[1]], uses[v[2]]];
            let face = kinds[0] & kinds[1] & kinds[2] & SHARP != 0;
            let any = (kinds[0] | kinds[1] | kinds[2]) & SHARP != 0;
            let kind = if face { FACE } else { OWN };
            for (v, had) in v.into_iter().zip(kinds) {
                uses[v] = had | kind;
            }
            // SAFETY: there is room for all.
            unsafe {
                self.own.as_mut_ptr().add(self.own.len()).write(t);
                self.own.set_len(self.own.len() + !face as usize);
                self.mixed.as_mut_ptr().add(self.mixed.len()).write(t);
                self.mixed.set_len(self.mixed.len() + (!face & any) as usize);
            }
        }
    }
}
