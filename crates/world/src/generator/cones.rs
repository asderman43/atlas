//! The stalactites and stalagmites standing in caverns.
//!
//! At most one per cavern the centre column of a [`FORM_CELL`] cell passes through (found by
//! scanning the cavern field up it), hanging from its ceiling, rising from its floor, or both
//! meeting as a column. A function of the cell alone. They only ever add rock, so where the scan
//! differs from the full carve (tunnels) one is at worst buried.
//!
//! Most cells have none, so eight at a time are asked for a cavern first, quickly; only where
//! there may be one is the land's shape worked out, and the field exactly.

use super::{
    caves::{cavern_alone, Exact, CAVERN, CAVERN_DETAIL, Field, PILLAR},
    rows::NEAR,
    *,
};
use crate::{lanes::{on_lanes, Lanes, Whole}, noise::{fade_of, gradients_of, hash, lattice_seed, LATTICE}};

/// A stalactite or stalagmite: an upright cone from `base` (in the rock)
/// to `tip`, `radius` wide at the base, round `centre` (world xz).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Formation {
    pub centre: Vec2,
    pub base: f32,
    pub tip: f32,
    pub radius: f32,
}

/// A formation is asked for no further than this from a height its cavern is open at: it
/// reaches 1.5 into the rock, and [`Formation::inside`] is asked 1 past that.
const BESIDE: f32 = 4.0;

impl Formation {
    /// Signed distance-ish to the cone at `p`: positive inside.
    pub(super) fn inside(&self, p: Vec3) -> f32 {
        let (lo, hi) = (self.base.min(self.tip), self.base.max(self.tip));
        if p.y < lo - 1.0 || p.y > hi + 1.0 {
            return f32::MIN;
        }
        let along = ((p.y - self.tip) / (self.base - self.tip)).clamp(0.0, 1.0);
        let r = self.radius * along;
        let side = r - p.xz().distance(self.centre);
        // Past the tip, outside; the base runs on into the rock.
        let end = (self.base - self.tip).signum() * (p.y - self.tip);
        side.min(end) * 0.85
    }
}

/// A cell's formations.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Formations {
    /// Two caverns' at the most: one, and a pair.
    all: [Option<Formation>; 3],
    len: usize,
}

impl Formations {
    fn push(&mut self, f: Formation) {
        self.all[self.len] = Some(f);
        self.len += 1;
    }

    pub fn iter(&self) -> impl Iterator<Item = &Formation> {
        self.all.iter().take(self.len).flatten()
    }
}

/// The formations eight columns may meet, a lane each.
pub(super) struct Cones<V> {
    /// By their place in [`Formations`]: centre x and z, base, tip, radius, the way it points,
    /// and the heights it is at.
    all: [[V; 8]; 3],
    /// Heights any of them is at.
    pub from: f32,
    pub to: f32,
}

impl<V: Lanes> Cones<V> {
    #[inline(always)]
    pub fn of(all: &[Formations; 8]) -> Cones<V> {
        // None: at no height.
        let mut v = [[[0.0f32; 8]; 8]; 3];
        let (mut from, mut to) = (f32::MAX, f32::MIN);
        for (k, v) in v.iter_mut().enumerate() {
            (v[6], v[7]) = ([f32::MAX; 8], [f32::MIN; 8]);
            for (i, f) in all.iter().enumerate() {
                let Some(f) = f.all[k] else { continue };
                let (lo, hi) = (f.base.min(f.tip) - 1.0, f.base.max(f.tip) + 1.0);
                (from, to) = (from.min(lo), to.max(hi));
                for (v, x) in v.iter_mut().zip([f.centre.x, f.centre.y, f.base, f.tip, f.radius, (f.base - f.tip).signum(), lo, hi]) {
                    v[i] = x;
                }
            }
        }
        Cones { all: [load(v[0]), load(v[1]), load(v[2])], from, to }
    }

    /// [`Formation::inside`] of the `k`th of each column, at height `y`, and where it is any.
    #[inline(always)]
    pub fn inside(&self, k: usize, x: V, y: f32, z: V) -> (V::Mask, V) {
        let [cx, cz, base, tip, radius, way, lo, hi] = self.all[k];
        let y = V::all(y);
        let on = V::and(lo.le(y), y.le(hi));
        let along = ((y - tip) / (base - tip)).max(V::all(0.0)).min(V::all(1.0));
        let (dx, dz) = (x - cx, z - cz);
        let side = radius * along - (dx * dx + dz * dz).sqrt();
        (on, side.min(way * (y - tip)) * V::all(0.85))
    }
}

#[inline(always)]
fn load<V: Lanes>(v: [[f32; 8]; 8]) -> [V; 8] {
    [V::load(&v[0]), V::load(&v[1]), V::load(&v[2]), V::load(&v[3]), V::load(&v[4]), V::load(&v[5]), V::load(&v[6]), V::load(&v[7])]
}

/// The cell a column at world `xz` is in.
#[inline(always)]
pub(super) fn cell_of(xz: Vec2) -> IVec2 {
    (xz / FORM_CELL).floor().as_ivec2()
}

fn roll(seed: u32, cell: IVec2, k: u32) -> u32 {
    hash((cell.x as u32).wrapping_mul(0x8da6_b343) ^ (cell.y as u32).wrapping_mul(0xd816_3841) ^ seed.wrapping_mul(0xcb1a_b31f) ^ k.wrapping_mul(0x1656_67b1))
}

fn unit(roll: u32) -> f32 {
    (roll >> 8) as f32 / (1u32 << 24) as f32
}

/// A sample at world `xz` is no further inside a formation of its cell than this.
#[inline(always)]
pub(super) fn most_inside(gen: &WorldGen, xz: Vec2) -> f32 {
    // The widest one's radius less the way to its middle, with room for rounding.
    centre(gen, cell_of(xz)).map_or(f32::MIN, |c| (2.4 - xz.distance(c)) * 0.85 + 1e-3)
}

/// Where a cell's formations stand, if it may have any: well inside it, so a cone never reaches
/// the next one.
fn centre(gen: &WorldGen, cell: IVec2) -> Option<Vec2> {
    let seed = gen.seed;
    (roll(seed, cell, 0) % 100 < gen.params().caves.stalactites).then(|| (cell.as_vec2() + Vec2::new(0.3 + 0.4 * unit(roll(seed, cell, 1)), 0.3 + 0.4 * unit(roll(seed, cell, 2)))) * FORM_CELL)
}

impl WorldGen {
    /// The formations of a cell.
    pub fn formations(&self, cell: IVec2) -> Formations {
        formations(self, &[cell; 8], 1, &Wanted::up_to(f32::INFINITY))[0]
    }

    /// The same, height by height and with every noise as it is: what the quick way must give.
    #[cfg(test)]
    pub(super) fn place_formations(&self, cell: IVec2) -> Formations {
        let mut out = Formations::default();
        let Some(centre) = centre(self, cell) else { return out };
        let shape = self.shape(centre.x, centre.y);
        if shape.deep <= 0.0 {
            return out;
        }
        let top = (shape.height - self.params().caves.cavern_cover).floor() as i32;
        let mut run = None;
        for y in DEEP_FLOOR.ceil() as i32..=top + 1 {
            let open = y <= top && open(self, centre, &shape, y);
            if step(self.seed, cell, centre, y, open, &mut run, &mut out) {
                break;
            }
        }
        out
    }
}

/// Whether the column at `centre` is open cavern at height `y`, exactly.
fn open(gen: &WorldGen, centre: Vec2, shape: &Shape, y: i32) -> bool {
    let y = y as f32;
    let noise = [CAVERN, CAVERN_DETAIL, PILLAR].map(|field| Exact::of(gen).at(field, centre.x, y, centre.y));
    cavern_alone(&gen.params().caves, y, shape.height - y, shape.deep, 0.0, noise).0 < OPEN
}

/// A height counts as open this far out of the rock.
const OPEN: f32 = -0.5;

/// A height further up the scan: `run` is where the cavern it is in began. A cavern that ends
/// gets its formations. Whether the cell has all it may have.
fn step(seed: u32, cell: IVec2, centre: Vec2, y: i32, open: bool, run: &mut Option<i32>, out: &mut Formations) -> bool {
    match (open, *run) {
        (true, None) => *run = Some(y),
        (false, Some(lo)) => {
            *run = None;
            let (lo, hi) = (lo as f32, y as f32);
            let height = hi - lo;
            if height < 6.0 {
                return false;
            }
            let k = 10 * out.len as u32;
            let kind = roll(seed, cell, 3 + k) % 10;
            let len = height * (0.2 + 0.25 * unit(roll(seed, cell, 4 + k)));
            let radius = (0.7 + 0.14 * len).min(2.4);
            if kind < 4 || kind == 9 && height < 16.0 {
                out.push(Formation { centre, base: lo - 1.5, tip: lo + if kind == 9 { height * 0.6 } else { len }, radius });
            }
            if (4..8).contains(&kind) || kind == 9 && height < 16.0 {
                out.push(Formation { centre, base: hi + 1.5, tip: hi - if kind == 9 { height * 0.6 } else { len }, radius: radius * 0.85 });
            }
        }
        _ => {}
    }
    out.len >= 2
}

on_lanes! {
    /// The formations of the first `n` of `cells`: all that reach where they are `wanted`, at
    /// least.
    #[inline(never)]
    pub(super) fn formations(gen: &WorldGen, cells: &[IVec2; 8], n: usize, wanted: &Wanted) -> [Formations; 8] = formations_on
}

/// Eights of heights there are, up to the world's top.
const BLOCKS: usize = 128;

/// The heights at which eight cells are asked for their formations.
pub(super) struct Wanted {
    /// How many eights of heights from [`DEEP_FLOOR`] up there are to look at.
    blocks: usize,
    /// Per eight, the cells (a bit each) that are asked near there.
    near: [u8; BLOCKS],
}

impl Wanted {
    fn block(y: f32) -> usize {
        ((y.min(crate::lod::WORLD_TOP as f32) - DEEP_FLOOR.ceil()) / 8.0).max(0.0) as usize
    }

    /// Anywhere under `limit`.
    pub fn up_to(limit: f32) -> Wanted {
        Wanted { blocks: Self::block(limit + BESIDE) + 1, near: [u8::MAX; BLOCKS] }
    }

    /// Nowhere yet.
    pub fn nowhere() -> Wanted {
        Wanted { blocks: 0, near: [0; BLOCKS] }
    }

    /// At height `y` too, by the `cells`.
    #[inline(always)]
    pub fn at(&mut self, y: f32, cells: u32) {
        let (from, to) = (Self::block(y - BESIDE), Self::block(y + BESIDE));
        self.blocks = self.blocks.max(to + 1);
        for near in &mut self.near[from..=to] {
            *near |= cells as u8;
        }
    }
}

#[inline(always)]
fn formations_on<V: Lanes>(gen: &WorldGen, cells: &[IVec2; 8], n: usize, wanted: &Wanted) -> [Formations; 8] {
    let mut out = [Formations::default(); 8];
    let mut centres = [Vec2::ZERO; 8];
    let mut some = 0u32;
    for i in 0..n {
        if let Some(c) = centre(gen, cells[i]) {
            centres[i] = c;
            some |= 1 << i;
        }
    }
    if some == 0 {
        return out;
    }
    let caves = &gen.params().caves;
    let floor = DEEP_FLOOR.ceil() as i32;
    let blocks = wanted.blocks;
    let (x, z) = (V::from_fn(|i| centres[i].x), V::from_fn(|i| centres[i].y));
    let mut may = [0u8; BLOCKS];
    may_be_open(caves.cavern_rarity, Up::new(gen, CAVERN, x, z), floor, &mut may[..blocks]);
    // One that is met has its cavern open right there.
    some &= may.iter().zip(&wanted.near).fold(0, |s, (may, near)| s | (may & near) as u32);
    if some == 0 {
        return out;
    }
    let mut shapes = [Shape::default(); 8];
    gen.shapes(x, z).store(&mut shapes);
    let (height, deep) = (V::from_fn(|i| shapes[i].height), V::from_fn(|i| shapes[i].deep));
    let top = (height - V::all(caves.cavern_cover)).floor();
    let mut fields = [Up::new(gen, CAVERN, x, z), Up::new(gen, CAVERN_DETAIL, x, z), Up::new(gen, PILLAR, x, z)];
    let error = 1.05 * 1.35 * (caves.cavern_height / SLOPE) * NEAR;
    // Which columns are open at the height before, and where the cavern each is in began.
    let mut were = 0u32;
    let mut runs = [None; 8];
    // On past the limit while a cavern goes on; it ends one past its column's top.
    for block in 0.. {
        let ask = may.get(block).filter(|_| block < blocks).map_or(u32::MAX, |m| *m as u32) & some;
        if ask == 0 && were == 0 {
            if block >= blocks {
                break;
            }
            continue;
        }
        if block >= blocks && were == 0 {
            break;
        }
        for y in (0..8).map(|k| floor + 8 * block as i32 + k) {
            let v = V::all(y as f32);
            let mut open_now = 0;
            if ask != 0 {
                let noise = [fields[0].at(y), fields[1].at(y), fields[2].at(y)];
                let (distance, edge) = cavern_alone(caves, v, height - v, deep, NEAR, noise);
                let under_top = V::bits(v.le(top)) & ask;
                open_now = V::bits(distance.lt(V::all(OPEN))) & under_top;
                let unsure = V::bits(V::or(edge, (distance - V::all(OPEN)).abs().le(V::all(error)))) & under_top;
                for i in (0..n).filter(|i| unsure >> i & 1 != 0) {
                    open_now = open_now & !(1 << i) | (open(gen, centres[i], &shapes[i], y) as u32) << i;
                }
            }
            let changed = open_now ^ were;
            were = open_now;
            for i in (0..n).filter(|i| changed >> i & 1 != 0) {
                if step(gen.seed, cells[i], centres[i], y, open_now >> i & 1 != 0, &mut runs[i], &mut out[i]) {
                    some &= !(1 << i);
                    were &= !(1 << i);
                }
            }
        }
    }
    out
}

/// Sets, for each eight heights from `floor`, the columns (a bit each) where any may be open:
/// the cavern noise's first octave has to be over the caverns' rarity less 0.4 for it (`cavern_alone`'s cheap reject,
/// where a cavern is likeliest).
///
/// It isn't asked at every height: between two of them less than a lattice plane apart, the
/// noise is a blend of two straight lines, by a part that only grows. So it is under the blend
/// of the lines' higher ends, by the one part or by the other.
#[inline(always)]
fn may_be_open<V: Lanes>(rarity: f32, mut noise: Up<V>, floor: i32, may: &mut [u8]) {
    // (With room for the rounding of these sums.)
    let over = V::all(rarity - 0.4 - 1e-4 - 2.0 * NEAR);
    for (block, may) in may.iter_mut().enumerate() {
        let mut most = V::all(f32::MIN);
        let (from, end) = (floor + 8 * block as i32, floor + 8 * block as i32 + 7);
        for (lo, hi) in [(from, from + 3), (from + 4, end)] {
            let (a, b) = (noise.place(lo), noise.place(hi));
            most = most.max(if a.0 == b.0 { noise.most(a.0, a.1, b.1) } else { noise.most(a.0, a.1, 1.0).max(noise.most(b.0, 0.0, b.1)) });
        }
        *may = V::bits(over.lt(most)) as u8;
    }
}

/// A field read quickly going up eight columns ([`NEAR`] off, as `rows.rs` along x): between
/// two lattice planes it is two straight lines blended.
struct Up<V: Lanes> {
    field: Field,
    xs: [V::Whole; 2],
    zs: [V::Whole; 2],
    dx: [V; 2],
    dz: [V; 2],
    u: V,
    w: V,
    seed: u32,
    /// The lattice plane under the last height, and the lines from it and the one over it.
    cell: i32,
    lines: [[V; 2]; 2],
}

impl<V: Lanes> Up<V> {
    #[inline(always)]
    fn new(gen: &WorldGen, field: usize, x: V, z: V) -> Self {
        let f = gen.rules.fields[field];
        let all = V::Whole::all;
        let (x, z) = (f.along(0, x), f.along(2, z));
        let (x0, z0) = (x.floor(), z.floor());
        let (dx, dz) = ([x - x0, x - x0 - V::all(1.0)], [z - z0, z - z0 - V::all(1.0)]);
        let (hx, hz) = (x0.whole().times(all(LATTICE[0])), z0.whole().times(all(LATTICE[2])));
        let (xs, zs) = ([hx, hx.plus(all(LATTICE[0]))], [hz, hz.plus(all(LATTICE[2]))]);
        Up { field: f, xs, zs, dx, dz, u: fade_of(dx[0]), w: fade_of(dz[0]), seed: lattice_seed(gen.seed + f.salt), cell: i32::MIN, lines: [[V::all(0.0); 2]; 2] }
    }

    /// The lattice plane under height `y`, and how far over it that is.
    #[inline(always)]
    fn place(&self, y: i32) -> (i32, f32) {
        let y = self.field.along(1, y as f32);
        (y.floor() as i32, y - y.floor())
    }

    /// The lines from lattice plane `cell` and the one over it.
    #[inline(always)]
    fn go(&mut self, cell: i32) -> [[V; 2]; 2] {
        if cell != self.cell {
            self.lines = [if cell == self.cell.wrapping_add(1) { self.lines[1] } else { self.line(cell) }, self.line(cell + 1)];
            self.cell = cell;
        }
        self.lines
    }

    #[inline(always)]
    fn at(&mut self, y: i32) -> V {
        let (cell, past) = self.place(y);
        let [under, over] = self.go(cell);
        let a = under[0].near_mul_add(V::all(past), under[1]);
        let b = over[0].near_mul_add(V::all(past - 1.0), over[1]);
        mix(a, b, V::all(fade_of(past)))
    }

    /// No less than the noise from `from` to `to` over lattice plane `cell`.
    #[inline(always)]
    fn most(&mut self, cell: i32, from: f32, to: f32) -> V {
        let [under, over] = self.go(cell);
        let a = under[0].near_mul_add(V::all(from), under[1]).max(under[0].near_mul_add(V::all(to), under[1]));
        let b = over[0].near_mul_add(V::all(from - 1.0), over[1]).max(over[0].near_mul_add(V::all(to - 1.0), over[1]));
        mix(a, b, V::all(fade_of(from))).max(mix(a, b, V::all(fade_of(to))))
    }

    /// The noise near lattice plane `y`: its slope up from there, and its value there.
    #[inline(always)]
    fn line(&self, y: i32) -> [V; 2] {
        let row = V::Whole::all((y as u32).wrapping_mul(LATTICE[1]) ^ self.seed);
        let (a, b) = (self.corner(0, 0, row), self.corner(1, 0, row));
        let (c, d) = (self.corner(0, 1, row), self.corner(1, 1, row));
        let (low, high) = ([mix(a[0], b[0], self.u), mix(a[1], b[1], self.u)], [mix(c[0], d[0], self.u), mix(c[1], d[1], self.u)]);
        [mix(low[0], high[0], self.w), mix(low[1], high[1], self.w)]
    }

    #[inline(always)]
    fn corner(&self, i: usize, k: usize, row: V::Whole) -> [V; 2] {
        let [gx, gy, gz] = gradients_of::<V>(self.xs[i].xor(self.zs[k]).xor(row));
        [gy, gx.near_mul_add(self.dx[i], gz * self.dz[k])]
    }
}

#[inline(always)]
fn mix<V: Lanes>(a: V, b: V, t: V) -> V {
    (b - a).near_mul_add(t, a)
}
