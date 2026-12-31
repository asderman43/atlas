//! A face as lines of bits: which vertices a cap has, their numbers, and how many triangles.

use atlas_voxel::APRON;

/// The most samples a side of a face: a buffer's [`MAX_SIZE`](crate::flying_edges::MAX_SIZE)
/// without its aprons.
pub(super) const SIDE: usize = crate::flying_edges::MAX_SIZE - 2 * APRON + 1;

/// A line of samples across a face, and the vertices that count as its.
#[derive(Clone, Copy, Default)]
pub(super) struct Line {
    pub(super) solid: u64,
    /// The solid samples that are corners.
    pub(super) points: u64,
    /// The cut edges along it, and from it to the next, a bit at their first sample.
    pub(super) along: u64,
    pub(super) across: u64,
    /// All rock, and so are the lines before and after: no vertex, no row of cells ends here.
    pub(super) inside: bool,
    /// The number of its first vertex: points, then `along`, then `across`.
    pub(super) first: u32,
}

impl Line {
    pub(super) fn count(&self) -> u32 {
        self.points.count_ones() + self.along.count_ones() + self.across.count_ones()
    }

    pub(super) fn point(&self, u: u32) -> u32 {
        self.first + before(self.points, u)
    }

    pub(super) fn along(&self, u: u32) -> u32 {
        self.first + self.points.count_ones() + before(self.along, u)
    }

    pub(super) fn across(&self, u: u32) -> u32 {
        self.first + self.points.count_ones() + self.along.count_ones() + before(self.across, u)
    }
}

/// How many bits are set below bit `u`.
pub(super) fn before(bits: u64, u: u32) -> u32 {
    (bits & ((1 << u) - 1)).count_ones()
}

/// The set bits, lowest first.
pub(super) fn each(mut bits: u64) -> impl Iterator<Item = u32> {
    std::iter::from_fn(move || {
        let u = (bits != 0).then(|| bits.trailing_zeros())?;
        bits &= bits - 1;
        Some(u)
    })
}

/// The cells between two lines all rock, and those cut, a bit at their first sample.
pub(super) fn kinds(a: u64, b: u64, n: usize) -> (u64, u64) {
    let cells = u64::MAX >> (65 - n);
    let full = a & a >> 1 & b & b >> 1 & cells;
    (full, (a | a >> 1 | b | b >> 1) & cells & !full)
}

/// Finds the vertices of the lines with these solid samples and numbers them; the lines, and how
/// many vertices and triangles the cap has.
pub(super) fn count<'a>(solid: &[u64], room: &'a mut [Line; SIDE]) -> (&'a [Line], usize, usize) {
    let n = solid.len();
    let lines = &mut room[..n];
    lines.iter_mut().zip(solid).for_each(|(l, s)| l.solid = *s);
    let (ends, all) = (1 | 1 << (n - 1), u64::MAX >> (65 - n));
    let (mut first, mut triangles) = (0, 0);
    let mut under = (0, 0);
    for v in 0..n {
        let solid = lines[v].solid;
        let over = if v + 1 < n { kinds(solid, lines[v + 1].solid, n) } else { (0, 0) };
        let inside = v > 0 && v + 1 < n && under.0 == all && over.0 == all;
        let cut = under.1 | over.1;
        let line = &mut lines[v];
        line.inside = inside;
        line.points = if inside { 0 } else { solid & (cut | cut << 1 | ends) };
        line.along = (solid ^ solid >> 1) & all;
        line.first = first;
        // A run of rock has as many triangles as corners, less two; a row of them ends at `v`,
        // another starts there.
        for (full, _) in [under, over] {
            triangles += (line.points & (full | full << 1)).count_ones() as usize;
        }
        if !inside {
            triangles -= 2 * (over.0 & !(over.0 << 1)).count_ones() as usize;
        }
        // A cut cell's polygon has a corner for each solid one and two crossings, less two; four
        // crossings where the solid ones are on a diagonal.
        for (_, cut) in [under, over] {
            triangles += (solid & cut).count_ones() as usize + (solid >> 1 & cut).count_ones() as usize;
        }
        if v + 1 < n {
            let next = lines[v + 1].solid;
            lines[v].across = solid ^ next;
            let crossed = (solid ^ solid >> 1) & (next ^ next >> 1) & (solid ^ next) & over.1;
            triangles += 2 * crossed.count_ones() as usize;
        }
        first += lines[v].count();
        under = over;
    }
    (lines, first as usize, triangles)
}
