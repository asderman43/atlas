//! Whether sky light comes into a chunk from outside and makes it lighter than its build did.
//! Asked on the frame's thread for each new chunk, so that those that have all their light
//! already cost the graphics card nothing.
//!
//! Buffers overlap: the outermost samples of one are its neighbour's too, 3 in from its end. Where
//! two builds gave these the same light, neither has any for the other. If that is so on all
//! borders near a chunk, its own light is what the joined world would give it; if it isn't
//! somewhere (a [`Leaks`]), the card is to spread it. Mostly it is: caves under the ground go on
//! over borders everywhere, but dark on both sides.

use bevy_math::prelude::*;

use super::{as_built, Ground, Heights, Known, Shape, What, FIRST, HALF, HALVES};
use crate::{light::FULL, lod::NodeKey, terrain::{CHUNK, STRIDE}};
use atlas_mesh::{sky::Sky, Masks};

/// Samples along a side of the squares the border's planes are compared in.
const SQUARE: usize = 4;
const LAST: usize = CHUNK - 1;
/// The outermost samples of a buffer, and those they are in the next chunk's.
const PLANES: [usize; 4] = [0, CHUNK - 1 - STRIDE, STRIDE, LAST];

/// A square of a plane with dim open samples in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Square {
    /// Its axis, plane (of [`PLANES`]) and place on it: [`Square::number`].
    number: u16,
    /// The least and the most light of a dim sample in it.
    least: u8,
    most: u8,
    /// Of all of these, and where in it they are.
    hash: u32,
}

/// The light that passes at a square, as a number for what it comes from; none if none does.
type Passes<'a> = Box<dyn FnMut(&Square) -> Option<u64> + 'a>;

impl Square {
    fn number(axis: usize, plane: usize, a: usize, b: usize) -> u16 {
        (((axis * 4 + plane) << 8) | ((b / SQUARE) << 4) | (a / SQUARE)) as u16
    }

    /// The axis across it, whether its plane is the buffer's first or last (or in between), and
    /// its first sample.
    fn place(self) -> (usize, usize, IVec3) {
        let (axis, plane) = ((self.number >> 10) as usize, (self.number >> 8 & 3) as usize);
        let mut p = IVec3::splat(PLANES[plane] as i32);
        (p[(axis + 1) % 3], p[(axis + 2) % 3]) = ((self.number & 15) as i32 * SQUARE as i32, (self.number >> 4 & 15) as i32 * SQUARE as i32);
        (axis, plane, p)
    }

    /// The world sample in its middle.
    fn beside(self, key: NodeKey) -> IVec3 {
        let (axis, _, mut p) = self.place();
        p[(axis + 1) % 3] += 1;
        p[(axis + 2) % 3] += 1;
        key.sample_origin() + p * key.step()
    }

    fn is_outermost(self) -> bool {
        matches!(self.number >> 8 & 3, 0 | 3)
    }
}

/// Where the border of a chunk, and what its neighbours have of it, is dim: by number.
#[derive(Clone, Debug)]
pub(super) struct Dim {
    squares: Box<[Square]>,
    /// The squares with full light in them, or next to full, a bit each.
    bright: Box<[u64; 12 * 256 / 64]>,
    loss: u8,
}

/// The farthest a sample of a square is from its first.
const ACROSS: i32 = 2 * (SQUARE as i32 - 1);

impl Dim {
    pub(super) fn of(masks: &Masks, sky: &Sky, loss: u8) -> Dim {
        let mut all: Vec<Option<Square>> = vec![None; 12 << 8];
        for (i, level) in sky.dim_on(masks, &PLANES) {
            let p = [i % CHUNK, i / CHUNK % CHUNK, i / CHUNK / CHUNK];
            for axis in 0..3 {
                let Some(plane) = PLANES.iter().position(|v| *v == p[axis]) else { continue };
                let (a, b) = (p[(axis + 1) % 3], p[(axis + 2) % 3]);
                let number = Square::number(axis, plane, a, b);
                // Sums, so that the order doesn't matter.
                let hash = ((a % SQUARE + SQUARE * (b % SQUARE) + 16 * level as usize + 1) as u32).wrapping_mul(0x9e37_79b1);
                let square = all[number as usize].get_or_insert(Square { number, least: FULL, most: 0, hash: 0 });
                *square = Square { number, least: square.least.min(level), most: square.most.max(level), hash: square.hash.wrapping_add((hash ^ hash >> 15).wrapping_mul(0x85eb_ca77)) };
            }
        }
        let mut bright = Box::new([0; 12 * 256 / 64]);
        let mut set = |number: u16| bright[number as usize / 64] |= 1 << (number % 64);
        for (y, z) in (0..CHUNK).flat_map(|z| (0..CHUNK).map(move |y| (y, z))) {
            let row = sky.bright(masks, y + CHUNK * z);
            if row == 0 {
                continue;
            }
            (0..4).filter(|p| row >> PLANES[*p] & 1 == 1).for_each(|p| set(Square::number(0, p, y, z)));
            let on = |v: usize| PLANES.iter().position(|p| *p == v);
            for (axis, plane) in [(1, on(y)), (2, on(z))] {
                let Some(plane) = plane else { continue };
                for x in (0..CHUNK).step_by(SQUARE).filter(|x| row >> x & 15 != 0) {
                    set(if axis == 1 { Square::number(1, plane, z, x) } else { Square::number(2, plane, x, y) });
                }
            }
        }
        Dim { squares: all.into_iter().flatten().collect(), bright, loss }
    }

    /// The dim squares of a plane, by number.
    fn on(&self, axis: usize, plane: usize) -> &[Square] {
        let first = Square::number(axis, plane, 0, 0);
        let at = |n: u16| self.squares.partition_point(|s| s.number < n);
        &self.squares[at(first)..at(first + 256)]
    }

    /// The most light in a square; none in rock.
    fn most(&self, number: u16) -> u8 {
        if self.bright[number as usize / 64] >> (number % 64) & 1 == 1 {
            return FULL;
        }
        self.squares.binary_search_by_key(&number, |s| s.number).map_or(0, |i| self.squares[i].most)
    }

    /// Its outermost squares: the first sample of each, and how far full light may be from that to
    /// make one in it lighter.
    fn gaps(&self) -> impl Iterator<Item = (IVec3, i32)> + '_ {
        self.squares.iter().filter(|s| s.is_outermost()).map(|s| (s.place().2, ((FULL - 1 - s.least) / self.loss) as i32 + ACROSS))
    }

    /// The halves full light could come from through one of these.
    pub(super) fn halves(&self) -> u64 {
        let mut out = 0;
        for (p, reach) in self.gaps() {
            let away = p.to_array().map(|v| -> [i32; HALVES] { std::array::from_fn(|h| (h as i32 * HALF + FIRST - v).max(v - (h as i32 * HALF + FIRST + HALF - 1)).max(0)) });
            for i in 0..HALVES * HALVES * HALVES {
                if away[0][i % HALVES] + away[1][i / HALVES % HALVES] + away[2][i / HALVES / HALVES] <= reach {
                    out |= 1 << i;
                }
            }
        }
        out
    }
}

/// Where light gets past the borders of a chunk, into it.
pub(super) enum Leaks {
    /// The world samples at the squares it does, each with what the chunk it comes from is
    /// ([`What::hash`]).
    At(Vec<(IVec3, u64)>),
    /// It was built dark, and has open sky over it.
    All,
}

impl Leaks {
    pub(super) fn of(key: NodeKey, known: &Known, ground: &Ground) -> Leaks {
        let Some(What::Shape(shape)) = known.get(key) else { return Leaks::At(Vec::new()) };
        if shape.dark && !as_built(key, shape, known, ground) {
            return Leaks::All;
        }
        let (origin, step) = (key.sample_origin(), key.step());
        let mut out = Vec::new();
        let heights = std::cell::OnceCell::new();
        for axis in 0..3 {
            for plane in [0, 3] {
                let squares = shape.dim.on(axis, plane);
                if squares.is_empty() {
                    continue;
                }
                let mut next = key;
                next.index[axis] += if plane == 0 { -1 } else { 1 };
                // The plane 3 in from the other end of that.
                let inner = if plane == 0 { 2 } else { 1 };
                let mut into: Passes = match known.get(next) {
                    Some(all @ What::All(solid)) => Box::new(move |_| (!solid).then_some(all.hash())),
                    Some(What::Shape(shape)) => {
                        let mut there = shape.dim.on(axis, inner).iter().peekable();
                        Box::new(move |s| {
                            while there.next_if(|o| o.number & 255 < s.number & 255).is_some() {}
                            there.peek().is_none_or(|o| (o.number & 255, o.hash) != (s.number & 255, s.hash)).then_some(shape.hash)
                        })
                    }
                    None => {
                        let heights = heights.get_or_init(|| ground.heights(key));
                        // Squares of a half come after one another, and have one chunk beside them.
                        let mut last = None;
                        Box::new(move |s| {
                            let half = (s.number & 15 > 7, s.number >> 4 & 15 > 7);
                            // (Those at the edges may have another.)
                            let edge = [0, 15].contains(&(s.number & 15)) || [0, 15].contains(&(s.number >> 4 & 15));
                            let there = match last {
                                Some((of, there)) if of == half && !edge => there,
                                _ => known.find(s.beside(key), key.level),
                            };
                            if !edge {
                                last = Some((half, there));
                            }
                            from_another_level(key, s, there, heights, inner).then_some(there.map_or(2, |t| t.1.hash()))
                        })
                    }
                };
                out.extend(squares.iter().filter_map(|s| Some((origin + s.place().2 * step, into(s)?))));
            }
        }
        Leaks::At(out)
    }
}

/// Whether light comes in at a square of a chunk's border with no chunk of its level beside it, but
/// `there`.
fn from_another_level(key: NodeKey, s: &Square, there: Option<(NodeKey, &What)>, heights: &Heights, inner: usize) -> bool {
    let (axis, _, first) = s.place();
    let at = |a: i32, b: i32| {
        let mut p = first;
        (p[(axis + 1) % 3], p[(axis + 2) % 3]) = (first[(axis + 1) % 3] + a, first[(axis + 2) % 3] + b);
        key.sample_origin() + p * key.step()
    };
    let last = SQUARE as i32 - 1;
    let mut corners = [(0, 0), (last, 0), (0, last), (last, last)].into_iter();
    match there {
        Some((_, What::All(solid))) => !solid,
        Some((next, What::Shape(there))) => corners.any(|(a, b)| {
            let q = (at(a, b) - next.sample_origin()).div_euclid(IVec3::splat(next.step())).clamp(IVec3::ZERO, IVec3::splat(LAST as i32));
            let number = Square::number(axis, inner, q[(axis + 1) % 3] as usize, q[(axis + 2) % 3] as usize);
            if next.level == key.level {
                // On an edge of the buffer: of one beside the one that isn't there, the same samples.
                return there.dim.squares.iter().all(|o| (o.number, o.hash) != (number, s.hash));
            }
            // Its samples are others: whether it is lighter near there.
            there.dim.most(number) > s.least + 1
        }),
        None => corners.any(|(a, b)| !heights.solid(at(a, b))),
    }
}

/// What sky light that comes into a chunk from outside and makes it lighter than its build did
/// comes through and from, as one number: while that is the same, so is the light. `None`: none
/// does. Also the chunks that were asked, and what each was.
pub fn comes_in(key: NodeKey, shape: &Shape, known: &mut Known, ground: &Ground) -> (Option<u64>, Vec<(NodeKey, u64)>) {
    let (origin, step) = (key.sample_origin(), key.step());
    let mut near = Vec::new();
    for i in (0..HALVES * HALVES * HALVES).filter(|i| shape.takes >> i & 1 == 1) {
        let half = IVec3::new((i % HALVES) as i32, (i / HALVES % HALVES) as i32, (i / HALVES / HALVES) as i32);
        known.at(origin + (half * HALF + FIRST) * step, key.level, &mut near);
    }
    let gaps: Vec<(IVec3, i32)> = shape.dim.gaps().map(|(p, reach)| (origin + p * step, reach * step)).collect();
    let mut through: Option<u64> = None;
    // Sums, as the order says nothing.
    let mut add = |hash: u64| through = Some(through.unwrap_or(0).wrapping_add(mixed(hash)));
    for &(k, hash) in &near {
        let leaks = known.leaks(k, ground);
        match &*leaks {
            Leaks::All => add(hash),
            Leaks::At(leaks) => {
                // (So many that it takes long: all of them, near or not.)
                let many = leaks.len() * gaps.len() > 10_000;
                // A leak may be anywhere in its square.
                let is_near = |leak: IVec3| gaps.iter().any(|(p, reach)| (p - leak).abs().element_sum() <= reach + ACROSS * k.step());
                for (leak, from) in leaks.iter().filter(|(leak, _)| many || is_near(*leak)) {
                    let at = leak.to_array().iter().fold(hash, |h, v| mixed(h ^ *v as u32 as u64));
                    add(at ^ from.rotate_left(17));
                }
            }
        }
    }
    (through, near)
}

/// Some number that says as much as `v`.
pub(super) fn mixed(v: u64) -> u64 {
    let v = (v ^ v >> 31).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    v ^ v >> 29
}
