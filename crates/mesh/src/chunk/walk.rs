//! Numbers for the cut edges, and the triangles of the cut cells, from bits alone.
//!
//! A layer's triangles need the numbers of the edges round it: those in its lower and upper
//! plane and those between. Only these are kept.

use crate::{flying_edges::EDGES, sky::Sky, tables::TRIANGLE_TABLE, Masks};

use super::{count::{Counts, CELLS, CORNERS}, Index, Scratch, FACE, FIRST, LAST, N, OWN, SHARP};

/// Room for the edge numbers kept, `N²` each for the x-edges of an even and an odd plane, the
/// y-edges the same, and the z-edges of the layer between them: a power of two, so that a place
/// in it needs no check.
const ROOM: usize = 1 << 15;

/// Where an edge's number is, from the first sample of its cell on: by whether the cell's lower
/// plane is odd, the axis, and the edge's place in the cell.
const fn slot(odd: usize, axis: usize, at: [usize; 3]) -> u16 {
    let block = match axis {
        0 => odd ^ at[2],
        1 => 2 + (odd ^ at[2]),
        _ => 4,
    };
    (block * N * N + at[0] + N * at[1]) as u16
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

/// Per lower plane odd or not and per case, the [`slot`]s of its triangles' corners.
static SLOTS: [[[u16; 16]; 256]; 2] = {
    let mut out = [[[0; 16]; 256]; 2];
    let mut i = 0;
    while i < 512 {
        let (odd, case) = (i / 256, i % 256);
        let mut k = 0;
        while k < LENGTH[case] as usize {
            let (axis, at) = EDGES[TRIANGLE_TABLE[case][k] as usize];
            out[odd][case][k] = slot(odd, axis, at);
            k += 1;
        }
        i += 1;
    }
    out
};

/// Fills `vertices` but for their normals, `own`, `mixed` and `dim`; returns the triangles.
/// `eight` asks for BMI1 and BMI2.
pub(super) fn walk<I: Index>(masks: &Masks, sky: &Sky, counts: &Counts, ids: &mut Vec<I>, s: &mut Scratch, eight: bool) -> Vec<I> {
    #[cfg(target_arch = "x86_64")]
    if eight {
        // SAFETY: the processor has both.
        return unsafe { walk_bmi(masks, sky, counts, ids, s) };
    }
    let _ = eight;
    plain(masks, sky, counts, ids, s)
}

/// The same code with one operation for a bit's place, and for dropping it.
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "bmi1,bmi2")]
fn walk_bmi<I: Index>(masks: &Masks, sky: &Sky, counts: &Counts, ids: &mut Vec<I>, s: &mut Scratch) -> Vec<I> {
    plain(masks, sky, counts, ids, s)
}

/// What is asked of each row, and where it goes.
struct Walk<'a, I> {
    rows: &'a [u64],
    /// The solid samples that are flat-shaded.
    faceted: &'a [u64],
    /// Per plane, the rows with a cut edge.
    any: &'a [u64; N],
    ids: &'a mut [I; ROOM],
    edges: &'a mut [u32],
    uses: &'a mut [u8],
    /// The next edge along each axis.
    next: [usize; 3],
    own: &'a mut Vec<u32>,
    mixed: &'a mut Vec<u32>,
    out: Vec<I>,
}

#[inline(always)]
fn plain<I: Index>(masks: &Masks, sky: &Sky, counts: &Counts, ids: &mut Vec<I>, s: &mut Scratch) -> Vec<I> {
    let v = &mut s.vertices;
    v.counts = counts.edges;
    let total = v.total();
    // Whole eights are read from any vertex on.
    if v.edges.len() < total + 8 {
        v.edges.resize(total + 8, 0);
        v.uses.resize(total + 8, 0);
    }
    ids.resize(ROOM, I::default());
    s.dim.clear();
    s.own.clear();
    s.mixed.clear();
    // A cell's triangles are its cut edges less two for each loop they make. An edge is in
    // four cells at most.
    let most = 4 * total - 2 * counts.cells;
    s.own.reserve(most + 5);
    let mut w = Walk {
        rows: masks.rows(),
        faceted: masks.faceted(),
        any: &counts.rows,
        ids: ids.as_mut_slice().try_into().unwrap(),
        edges: &mut v.edges,
        uses: &mut v.uses,
        next: [0, counts.edges[0], counts.edges[0] + counts.edges[1]],
        own: &mut s.own,
        mixed: &mut s.mixed,
        out: Vec::with_capacity(3 * most + 16),
    };
    for z in FIRST..=LAST {
        let dim = sky.even().is_none().then_some((masks, sky));
        w.number::<0>(z, dim, &mut s.dim);
        w.number::<1>(z, dim, &mut s.dim);
        if z > FIRST {
            // Both planes of the layer below have their numbers now, and its z-edges still.
            w.cells(z - 1);
        }
        if z < LAST {
            w.number::<2>(z, dim, &mut s.dim);
        }
    }
    w.out
}

impl<I: Index> Walk<'_, I> {
    /// The cells of row (y, z) with all solid corners flat-shaded: of its triangles, all have
    /// their face's normal. Nothing outside the chunk's own cells.
    #[inline(always)]
    fn faces(&self, y: usize, z: usize) -> u64 {
        if y < FIRST || y >= LAST || z < FIRST || z >= LAST {
            return 0;
        }
        let i = y + N * z;
        let four = [i, i + 1, i + N, i + N + 1];
        let (mut soft, mut sharp) = (0, 0);
        for i in four {
            soft |= self.rows[i] & !self.faceted[i];
            sharp |= self.faceted[i];
        }
        !(soft | soft >> 1) & (sharp | sharp >> 1) & CELLS
    }

    /// Numbers the cut edges along `AXIS` that start in plane `z`.
    #[inline(always)]
    fn number<const AXIS: usize>(&mut self, z: usize, dim: Option<(&Masks, &Sky)>, dims: &mut Vec<u32>) {
        let step = [0, 1, N][AXIS];
        let base = slot(z & 1, AXIS, [0; 3]) as usize;
        let mut next = self.next[AXIS];
        let mut left = self.any[z] & if AXIS == 1 { CELLS } else { CORNERS };
        while left != 0 {
            let y = left.trailing_zeros() as usize;
            left &= left - 1;
            let i = y + N * z;
            let (r, f) = (self.rows[i], self.faceted[i]);
            let (cut, sharp) = if AXIS == 0 { ((r ^ r >> 1) & CELLS, f | f >> 1) } else { ((r ^ self.rows[i + step]) & CORNERS, f | self.faceted[i + step]) };
            if cut == 0 {
                continue;
            }
            // Those in a cell all of whose triangles are faces. The others that are sharp may
            // be in such a triangle too: `cells` finds these.
            let faced = if cut & sharp == 0 {
                0
            } else {
                match AXIS {
                    0 => self.faces(y, z) | self.faces(y - 1, z) | self.faces(y, z - 1) | self.faces(y - 1, z - 1),
                    1 => {
                        let c = self.faces(y, z) | self.faces(y, z - 1);
                        c | c << 1
                    }
                    _ => {
                        let c = self.faces(y, z) | self.faces(y - 1, z);
                        c | c << 1
                    }
                }
            };
            let first = next;
            let mut bits = cut;
            let (ids, edges, uses) = (&mut *self.ids, &mut *self.edges, &mut *self.uses);
            while bits != 0 {
                let x = bits.trailing_zeros() as usize;
                bits &= bits - 1;
                edges[next] = (x + N * i) as u32;
                uses[next] = if sharp >> x & 1 != 0 { SHARP | (faced >> x & 1) as u8 * FACE } else { OWN };
                ids[(base + x + N * y) & (ROOM - 1)] = I::of(next);
                next += 1;
            }
            if let Some((masks, sky)) = dim {
                let d = sky.dim(masks, y, z) | sky.dim(masks, y + 1, z) | sky.dim(masks, y, z + 1) | sky.dim(masks, y + 1, z + 1);
                let d = (d | d >> 1) & cut;
                if d != 0 {
                    dims.extend((first..next).filter(|&v| d >> (self.edges[v] & 63) & 1 != 0).map(|v| v as u32));
                }
            }
        }
        self.next[AXIS] = next;
    }

    /// The triangles of the cells of layer `z`.
    #[inline(always)]
    fn cells(&mut self, z: usize) {
        let slots = &SLOTS[z & 1];
        // A cut cell of row y has a cut edge in one of its four rows.
        let any = self.any[z] | self.any[z + 1];
        let mut left = (any | any >> 1) & CELLS;
        while left != 0 {
            let y = left.trailing_zeros() as usize;
            left &= left - 1;
            let i = y + N * z;
            let four = [i, i + 1, i + N, i + N + 1];
            let r = four.map(|i| !self.rows[i]);
            let (all, some) = (r[0] & r[1] & r[2] & r[3], r[0] | r[1] | r[2] | r[3]);
            let mut cut = !(all & all >> 1) & (some | some >> 1) & CELLS;
            // Cells with a corner of one kind, and of the other.
            let sharp = four.iter().fold(0, |s, &i| s | self.faceted[i]);
            let soft = four.iter().fold(0, |s, &i| s | self.rows[i] & !self.faceted[i]);
            let (sharp, soft) = (sharp | sharp >> 1, soft | soft >> 1);
            while cut != 0 {
                let x = cut.trailing_zeros() as usize;
                cut &= cut - 1;
                let case = (r[0] >> x & 3 | (r[1] >> x & 3) << 2 | (r[2] >> x & 3) << 4 | (r[3] >> x & 3) << 6) as usize;
                let (slots, length) = (&slots[case], LENGTH[case] as usize);
                let base = x + N * y;
                let ids = &*self.ids;
                let id = |k: usize| ids[(base + slots[k] as usize) & (ROOM - 1)];
                let have = self.out.len();
                debug_assert!(have + 16 <= self.out.capacity(), "{have} indexes, room for {}", self.out.capacity());
                // SAFETY: `plain` made room for every triangle there can be and 16 indexes more;
                // what is written past `length` isn't counted.
                unsafe {
                    let to = self.out.as_mut_ptr().add(have);
                    for k in 0..6 {
                        to.add(k).write(id(k));
                    }
                    if length > 6 {
                        for k in 6..15 {
                            to.add(k).write(id(k));
                        }
                    }
                    self.out.set_len(have + length);
                }
                if soft >> x & 1 != 0 {
                    if sharp >> x & 1 != 0 {
                        self.mixed_cell(have, length);
                    } else {
                        self.own.extend((0..length / 3).map(|t| (have + 3 * t) as u32));
                    }
                }
            }
        }
    }

    /// The triangles of a cell with corners of both kinds: from index `from` on.
    #[inline(always)]
    fn mixed_cell(&mut self, from: usize, length: usize) {
        for t in (from..from + length).step_by(3) {
            let v = [self.out[t].at(), self.out[t + 1].at(), self.out[t + 2].at()];
            let uses = &mut *self.uses;
            let kinds = [uses[v[0]] & SHARP, uses[v[1]] & SHARP, uses[v[2]] & SHARP];
            let face = kinds[0] & kinds[1] & kinds[2] != 0;
            for v in v {
                uses[v] |= if face { FACE } else { OWN };
            }
            if !face {
                self.own.push(t as u32);
                if kinds != [0; 3] {
                    self.mixed.push(t as u32);
                }
            }
        }
    }
}
