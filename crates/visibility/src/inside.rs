//! Straight lines inside a node: which squares of its faces a line that came
//! in by given squares can leave it by.
//!
//! A space is everything joined to it, any way round, so a hole dug into a
//! cave makes one space of the cave and the air over the ground: the sight
//! walk came in over the ground and left by the cave's far ends, whichever
//! way they lay, and whole cave systems were drawn (`docs/culling.md`,
//! "Holes"). A line of sight can't turn.
//!
//! **The rule.** A straight line goes one way along each axis. So through a
//! node it passes a chain of cells, each a step in one of its three
//! directions from the last, and each square between two of them has an
//! empty corner of the space the line is in (`octants.rs`, "Links"). For each
//! of the eight sets of directions [`flood`] follows all such chains at once,
//! a row of cells at a time. What no chain reaches, no line does.
//!
//! It costs tens of microseconds a set of directions, so only nodes holding
//! edits keep what it reads ([`crate::occlusion::CullData::inside`]): in the
//! generator's own caves it was measured to hide nothing more. The eye's own
//! node is always asked ([`SampleSpaces::exits_from`]).

use bevy_math::prelude::*;

use atlas_voxel::APRON;

use crate::{
    occlusion::{Face, Space, CELLS, FACES, FULL_ROW, NO_SPACE},
    regions::SampleSpaces,
};

const N: usize = CELLS;

/// Every set of directions, for [`flood`].
pub(crate) const EVERY_WAY: u8 = u8::MAX;

/// The bits reached from `from`, going up from bit `i` to `i + 1` only where
/// `pass` has bit `i`.
fn fill_up(mut from: u64, mut pass: u64) -> u64 {
    for s in [1, 2, 4, 8, 16, 32] {
        from |= (from & pass) << s;
        pass &= pass >> s;
    }
    from
}

/// The same going down, from bit `i + 1` to `i` only where `pass` has bit `i`.
fn fill_down(from: u64, pass: u64) -> u64 {
    // Mirrored, the step from `i + 1` to `i` is the one from `62 - i` up.
    fill_up(from.reverse_bits(), pass.reverse_bits() >> 1).reverse_bits()
}

/// The empty samples of some of a node's open space: a bit per x in a row
/// per (y, z), 61 a side.
struct Samples(Vec<u64>);

impl Samples {
    fn at(&self, y: usize, z: usize) -> u64 {
        self.0[y + (N + 1) * z]
    }

    /// The squares with a corner among them across x, of cell row (y, z):
    /// bit `x` is the square on sample plane `x`.
    fn across_x(&self, y: usize, z: usize) -> u64 {
        self.at(y, z) | self.at(y + 1, z) | self.at(y, z + 1) | self.at(y + 1, z + 1)
    }

    /// Those across y on plane `y`, of cells z; across z on plane `z`, of
    /// cells y: a bit per cell x.
    fn across_y(&self, y: usize, z: usize) -> u64 {
        let r = self.at(y, z) | self.at(y, z + 1);
        (r | r >> 1) & FULL_ROW
    }

    fn across_z(&self, y: usize, z: usize) -> u64 {
        let r = self.at(y, z) | self.at(y + 1, z);
        (r | r >> 1) & FULL_ROW
    }
}

/// The squares lines can leave by, going the ways `ways` (bit `s`: up along
/// x, y, z where `s` has bits 0, 1, 2), having come in by `entries` or begun
/// in the cells `begin` (first and last).
fn flood(samples: &Samples, entries: &[Face; FACES], begin: Option<(UVec3, UVec3)>, ways: u8) -> [Face; FACES] {
    let mut out = [[0; CELLS]; FACES];
    let mut reach = vec![0u64; N * N];
    for way in (0..8).filter(|w| ways >> w & 1 != 0) {
        let up = [way & 1 != 0, way & 2 != 0, way & 4 != 0];
        // Per axis the face lines come in by, and the one they leave by.
        let (enter, leave) = ([0, 1, 2].map(|a| 2 * a + !up[a] as usize), [0, 1, 2].map(|a| 2 * a + up[a] as usize));
        let order = |up: bool| (0..N).map(move |i| if up { i } else { N - 1 - i });
        for (iz, z) in order(up[2]).enumerate() {
            for (iy, y) in order(up[1]).enumerate() {
                let mut r = match begin {
                    Some((lo, hi)) if (lo.y..=hi.y).contains(&(y as u32)) && (lo.z..=hi.z).contains(&(z as u32)) => (u64::MAX >> (63 - (hi.x - lo.x))) << lo.x,
                    _ => 0,
                };
                // Across y and z, from the rows before or the faces.
                let before_y = if iy == 0 { entries[enter[1]][z] } else { reach[if up[1] { y - 1 } else { y + 1 } + N * z] };
                let before_z = if iz == 0 { entries[enter[2]][y] } else { reach[y + N * if up[2] { z - 1 } else { z + 1 }] };
                r |= before_y & samples.across_y(if up[1] { y } else { y + 1 }, z);
                r |= before_z & samples.across_z(y, if up[2] { z } else { z + 1 });
                // Across x, along the row.
                let squares = samples.across_x(y, z);
                let between = squares >> 1 & (FULL_ROW >> 1);
                let entered = entries[enter[0]][z] >> y & 1;
                r = if up[0] { fill_up(r | entered & squares, between) } else { fill_down(r | (entered & squares >> N) << (N - 1), between) };
                reach[y + N * z] = r;
                let (last, plane) = if up[0] { (N - 1, N) } else { (0, 0) };
                out[leave[0]][z] |= (r >> last & squares >> plane & 1) << y;
                if iy == N - 1 {
                    out[leave[1]][z] |= r & samples.across_y(if up[1] { N } else { 0 }, z);
                }
                if iz == N - 1 {
                    out[leave[2]][y] |= r & samples.across_z(y, if up[2] { N } else { 0 });
                }
            }
        }
    }
    out
}

impl SampleSpaces {
    /// The samples of the components `keep` takes.
    fn samples_of(&self, keep: impl Fn(u32) -> bool) -> Samples {
        let mut rows = Vec::with_capacity((N + 1) * (N + 1));
        for z in 0..=N {
            for y in 0..=N {
                rows.push(self.comps.row_runs(y, z).filter(|&(_, c)| keep(c)).fold(0, |a, (run, _)| a | run >> APRON));
            }
        }
        Samples(rows)
    }

    /// The squares space `s` can be left by on lines going `ways` that came
    /// in by its squares `entries`.
    pub(crate) fn exits(&self, s: u16, entries: &[Face; FACES], ways: u8) -> [Face; FACES] {
        flood(&self.samples_of(|c| self.space[c as usize] == s), entries, None, ways)
    }

    /// The eye's space ([`Self::space_at`], for the eye's cell `cell`) with
    /// only the squares a line from an eye in the cells `lo..=hi` can leave
    /// the node by. Those cells may lie past the node's faces: such an eye
    /// looks in anywhere through them.
    pub fn exits_from(&self, cell: UVec3, lo: IVec3, hi: IVec3) -> Option<Space> {
        let space = self.space_at(cell)?;
        let ours: Vec<u32> = self.corner_components(cell).collect();
        let spaces: Vec<u16> = ours.iter().map(|&c| self.space[c as usize]).filter(|&s| s != NO_SPACE).collect();
        let samples = self.samples_of(|c| ours.contains(&c) || spaces.contains(&self.space[c as usize]));
        let last = IVec3::splat(N as i32 - 1);
        let mut entries = [[0; CELLS]; FACES];
        for a in 0..3 {
            if lo[a] < 0 {
                entries[2 * a] = [FULL_ROW; CELLS];
            }
            if hi[a] > last[a] {
                entries[2 * a + 1] = [FULL_ROW; CELLS];
            }
        }
        let (a, b) = (lo.max(IVec3::ZERO), hi.min(last));
        let begin = a.cmple(b).all().then(|| (a.as_uvec3(), b.as_uvec3()));
        Some(Space { faces: flood(&samples, &entries, begin, EVERY_WAY), pieces: space.pieces })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::occlusion::tests::buffer;
    use atlas_mesh::Masks;

    fn spaces(solid: impl Fn(usize, usize, usize) -> bool) -> SampleSpaces {
        SampleSpaces::of_masks(&Masks::of_buffer(&buffer(solid)))
    }

    #[test]
    fn fills_follow_the_open_steps() {
        let mut seed = 1u64;
        for _ in 0..2000 {
            let mut next = || {
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                seed ^ seed >> 31
            };
            let (from, pass) = (next() & next() & next(), next() | next());
            let (mut up, mut down) = (from, from);
            for i in 0..63 {
                up |= (up >> i & pass >> i & 1) << (i + 1);
            }
            for i in (0..63).rev() {
                down |= (down >> (i + 1) & pass >> i & 1) << i;
            }
            assert_eq!((fill_up(from, pass), fill_down(from, pass)), (up, down), "{from:b} {pass:b}");
        }
    }

    /// In open air every square of every face is an exit, from anywhere.
    #[test]
    fn open_air_stops_nothing() {
        let air = spaces(|_, _, _| false);
        let c = IVec3::new(12, 40, 3);
        assert_eq!(air.exits_from(c.as_uvec3(), c, c), Some(Space::ALL));
    }

    /// A shaft down from the ground, a tunnel off its foot along +x, and one
    /// that leaves −x halfway and doubles back over the shaft's far side:
    /// one space, but no line turns round.
    #[test]
    fn a_line_does_not_turn_round_in_a_cave() {
        let shaft = |x: usize, y: usize, z: usize| (30..34).contains(&x) && (30..34).contains(&z) && y > 10;
        let foot = |x: usize, y: usize, z: usize| x >= 30 && (11..15).contains(&y) && (30..34).contains(&z);
        // Down past the foot, then up and out by the far face: a U.
        let bend = |x: usize, y: usize, z: usize| (30..34).contains(&x) && ((z >= 30 && (11..15).contains(&y)) || (z >= 50 && (11..30).contains(&y)));
        let s = spaces(|x, y, z| y < 50 && !shaft(x, y, z) && !foot(x, y, z) && !bend(x, y, z));
        // An eye over the ground.
        let eye = IVec3::new(5, 55, 29);
        let all = s.space_at(eye.as_uvec3()).expect("open");
        let out = s.exits_from(eye.as_uvec3(), eye, eye).expect("open");
        let low = |f: &Face| f.iter().any(|r| r & 0xfff << 8 != 0);
        // Face +x (a row per z, a bit per y): the foot's end, down and along.
        assert!(low(&all.faces[1]) && low(&out.faces[1]), "the tunnel ahead");
        // The U's far arm goes up again: joined, but on no line.
        let arm = |f: &Face| f.iter().enumerate().any(|(y, r)| (18..26).contains(&y) && *r != 0);
        assert!(arm(&all.faces[5]), "the arm is one space with the air");
        assert!(!arm(&out.faces[5]), "a line went down and up again");
        // From past the +z face any eye looks straight into it.
        let past = s.exits_from(eye.as_uvec3(), eye, eye.with_z(63)).expect("open");
        assert!(past.faces[4].iter().any(|&r| r != 0));
    }
}
