//! The rules that turn a column's shape into rock and air: rough cliffs, the start's tunnels,
//! ravines, caverns, tunnels and crawlways. (`cones.rs`: what stands in the caverns.)
//!
//! A rule goes over a whole column of samples ([`Rows`]), one column or eight ([`Lanes`]): a
//! cheap test of every sample, which lists the heights where the rule may matter, then its work
//! at those alone. It asks its noises by name ([`Field`]) of whoever fills the block
//! ([`Noise`]): worked out exactly, or read quickly with an error ([`Noise::SLACK`]).
//!
//! **To add a rule:** its fields in [`fields`] (those the test asks in [`OFTEN`]), a function
//! like [`caverns`] called by [`carve`], and [`Row::dig`] with its distance. Where a result
//! jumps rather than runs on, tell [`Row::unsure`] how near to the jump it is.

use super::{params, shape::step, *};
use crate::lanes::{Eight, Lanes};

/// A 3D noise of the world: at `v / over · times + plus` along each axis.
#[derive(Clone, Copy, Debug)]
pub(super) struct Field {
    pub over: [f32; 3],
    pub times: [f32; 3],
    pub plus: [f32; 3],
    pub salt: u32,
}

impl Field {
    fn new(over: [f32; 3], times: [f32; 3], plus: [f32; 3], salt: u32) -> Field {
        Field { over, times, plus, salt }
    }

    /// Where along `axis` the noise is asked for a sample at `v`: it depends on no other axis.
    #[inline(always)]
    pub fn along<V: Lanes>(&self, axis: usize, v: V) -> V {
        v / V::all(self.over[axis]) * V::all(self.times[axis]) + V::all(self.plus[axis])
    }
}

pub(super) const ROCK: usize = 0;
const SHALLOW: [usize; 2] = [1, 2];
pub(super) const CAVERN: usize = 3;
pub(super) const CAVERN_DETAIL: usize = 4;
pub(super) const PILLAR: usize = 5;
const TUNNEL: [usize; 2] = [6, 7];
const CRAWL: [usize; 2] = [8, 9];
const TUNNEL_WIDTH: usize = 10;
pub(super) const MOSS_FIELD: usize = 11;

const ONE: [f32; 3] = [1.0; 3];
const NIL: [f32; 3] = [0.0; 3];
const FLAT: [f32; 3] = [1.0, 1.4, 1.0];

pub(super) const COUNT: usize = 12;
pub(super) type Fields = [Field; COUNT];

/// Every noise the caves ask for, by the names above.
pub(super) fn fields(p: &Params) -> Fields {
    let k = &p.caves;
    let cavern = [k.cavern_size, k.cavern_height, k.cavern_size];
    [
        Field::new(ONE, [1.0 / p.ground.cliff_size; 3], NIL, 71),
        Field::new([k.shallow_size; 3], [1.0, 1.6, 1.0], NIL, 73),
        Field::new([k.shallow_size; 3], [1.0, 1.6, 1.0], [31.7, 0.0, -11.3], 79),
        Field::new(cavern, ONE, NIL, 101),
        Field::new(cavern, [2.3; 3], [7.1, 0.0, -3.7], 103),
        // Tall: a pillar goes from floor to ceiling.
        Field::new([k.pillar_size, 70.0, k.pillar_size], ONE, NIL, 107),
        Field::new([k.tunnel_size; 3], FLAT, NIL, 109),
        Field::new([k.tunnel_size; 3], FLAT, [17.3, 0.0, 29.1], 113),
        Field::new([k.crawl_size; 3], FLAT, NIL, 127),
        Field::new([k.crawl_size; 3], FLAT, [17.3, 0.0, 29.1], 131),
        Field::new([120.0; 3], ONE, NIL, 117),
        Field::new([k.moss_size; 3], [1.0, 1.5, 1.0], NIL, 141),
    ]
}

/// Who works out the noises.
pub(super) trait Noise<V: Lanes> {
    /// How far off a value may be.
    const SLACK: f32;
    /// Field `field` (of [`fields`]) at the rows of `at` that `list` names, one after another,
    /// a lane each, into `to`. `first`: the place of the first row in its column.
    fn read(&mut self, field: usize, at: (V, V), first: usize, rows: &[Row<V>], list: &[u32], to: &mut [Eight]);
}

/// Every noise worked out as it is.
pub(super) struct Exact<'a> {
    pub seed: u32,
    pub fields: &'a Fields,
}

impl<'a> Exact<'a> {
    pub fn of(gen: &'a WorldGen) -> Exact<'a> {
        Exact { seed: gen.seed, fields: &gen.rules.fields }
    }

    #[inline(always)]
    pub fn at<V: Lanes>(&self, field: usize, x: V, y: V, z: V) -> V {
        let f = &self.fields[field];
        f.along(0, x).perlin3(f.along(1, y), f.along(2, z), self.seed + f.salt)
    }
}

impl<V: Lanes> Noise<V> for Exact<'_> {
    const SLACK: f32 = 0.0;

    #[inline(always)]
    fn read(&mut self, field: usize, (x, z): (V, V), _first: usize, rows: &[Row<V>], list: &[u32], to: &mut [Eight]) {
        for (to, &j) in to.iter_mut().zip(list) {
            self.at(field, x, rows[j as usize].y, z).store(&mut to.0);
        }
    }
}

/// What `fill` reads of [`Lanes::N`] columns ([`Column`]).
#[derive(Clone, Copy)]
pub(super) struct Below<V> {
    pub height: V,
    pub rock: V,
    pub cave: V,
    pub deep: V,
    pub entrance: V,
    pub ravine: [V; 3],
    pub scale: V,
}

impl<V: Lanes> Below<V> {
    #[inline(always)]
    pub fn of(columns: &[Column]) -> Below<V> {
        let mut v = [[0.0f32; 8]; 9];
        for (i, c) in columns.iter().enumerate().take(V::N) {
            for (v, x) in v.iter_mut().zip([c.height, c.rock, c.cave, c.deep, c.entrance, c.ravine.x, c.ravine.y, c.ravine.z, c.scale]) {
                v[i] = x;
            }
        }
        let [height, rock, cave, deep, entrance, x, y, z, scale] = v;
        let ravine = [V::load(&x), V::load(&y), V::load(&z)];
        Below { height: V::load(&height), rock: V::load(&rock), cave: V::load(&cave), deep: V::load(&deep), entrance: V::load(&entrance), ravine, scale: V::load(&scale) }
    }
}

/// Samples of [`Lanes::N`] columns at one height, and their signed distances (positive in
/// rock) as the rules carve them.
#[derive(Clone, Copy)]
pub(super) struct Row<V: Lanes> {
    pub y: V,
    /// Under the column's surface.
    pub depth: V,
    pub distance: V,
    /// Before any cave.
    pub base: V,
    /// How far `distance` may be off: 0 where no quickly read noise went into it.
    pub error: V,
    /// Lanes that have to be worked out exactly.
    pub doubt: V::Mask,
    /// Where the deep caves may carve, and how much.
    deep: V::Mask,
    allow: V,
    /// What a rule's test leaves for its work.
    kept: V,
}

impl<V: Lanes> Row<V> {
    #[inline(always)]
    pub fn new(y: V, depth: V, distance: V) -> Self {
        let zero = V::all(0.0);
        let none = zero.lt(zero);
        Row { y, depth, distance, base: distance, error: zero, doubt: none, deep: none, allow: zero, kept: zero }
    }

    /// The lanes of `on` are no further than `distance`, which may be `error` off.
    #[inline(always)]
    fn dig(&mut self, on: V::Mask, distance: V, error: f32) {
        // (With exact noises both are 0 and nothing is in doubt.)
        let (zero, either) = (V::all(0.0), self.error + V::all(error));
        // Whether it was dug at all matters too (`base`, off by no more than `self.error`).
        self.doubt = V::or(self.doubt, V::and(V::and(on, zero.lt(either)), (distance - self.base).abs().le(either)));
        let counts = V::and(on, distance.lt(self.distance + either));
        self.error = V::pick(counts, self.error.max(V::all(error)), self.error);
        self.distance = V::pick(on, self.distance.min(distance), self.distance);
    }

    /// In the lanes of `on` something turns on whether `by` is over 0, and it may be `error`
    /// off.
    #[inline(always)]
    pub fn unsure(&mut self, on: V::Mask, by: V, error: f32) {
        if error > 0.0 {
            self.doubt = V::or(self.doubt, V::and(on, by.abs().le(V::all(error))));
        }
    }
}

/// Columns of samples going up.
pub(super) struct Rows<'a, V: Lanes> {
    pub x: V,
    pub z: V,
    /// Two steps: past it a density is full either way.
    pub margin: f32,
    /// The first one's place in the whole column.
    pub first: usize,
    pub rows: &'a mut [Row<V>],
    pub room: &'a mut Lists,
}

/// Room for lists of rows and for noises read there, kept from one column to the next.
pub(super) struct Lists {
    /// The rows with deep caves.
    deep: Vec<u32>,
    /// Those that pass a rule's test.
    list: Vec<u32>,
    a: [Eight; TOGETHER],
    b: [Eight; TOGETHER],
    c: [Eight; TOGETHER],
}

/// At most so many rows are carved at once: all that is worked on lies in the nearest cache.
pub(super) const TOGETHER: usize = 66;

impl Default for Lists {
    fn default() -> Self {
        let none = [Eight([0.0; 8]); TOGETHER];
        Lists { deep: Vec::with_capacity(TOGETHER), list: Vec::with_capacity(TOGETHER), a: none, b: none, c: none }
    }
}

/// Lists in `$list` the places in `$rows` where `$test`, which sees the row as `$row`, has a
/// lane. Without a branch a row.
macro_rules! listed {
    ($list:expr, $rows:expr, |$row:ident| $test:expr) => {{
        $list.resize($rows.len(), 0);
        let mut n = 0;
        for (j, $row) in $rows.iter_mut().enumerate() {
            let any = V::any($test);
            $list[n] = j as u32;
            n += any as usize;
        }
        $list.truncate(n);
    }};
}

/// How much deep caves and ravines may carve at height `y` of a column,
/// 0 to 1 (`docs/design/caves-and-mountains.md`).
#[inline(always)]
pub(super) fn deep_allowed<V: Lanes>(deep: V, y: V) -> V {
    deep * step(DEEP_FLOOR, DEEP_FLOOR + 10.0, y)
}

/// Carves the columns `c`: every rule in turn, by the world's values `p`.
#[inline(always)]
pub(super) fn carve<V: Lanes, N: Noise<V>>(p: &Params, c: &Below<V>, at: &mut Rows<V>, noise: &mut N) {
    let zero = V::all(0.0);
    if V::any(c.rock.gt(zero)) {
        rough(p.ground.cliff_roughness, c, at, noise);
    }
    if V::any(c.cave.gt(zero)) {
        shallow(&p.caves, c, at, noise);
    }
    if V::any(c.deep.gt(zero)) {
        let (has, margin) = (c.deep.gt(zero), V::all(at.margin));
        listed!(at.room.deep, at.rows, |row| {
            row.allow = deep_allowed(c.deep, row.y);
            let on = V::and(has, row.distance.gt(-margin));
            if N::SLACK > 0.0 {
                row.doubt = V::or(row.doubt, V::and(V::and(has, zero.lt(row.error)), (row.distance + margin).abs().le(row.error)));
            }
            row.deep = V::and(on, row.allow.gt(zero));
            row.deep
        });
        if at.room.deep.is_empty() {
            return;
        }
        if V::any(c.ravine[1].gt(zero)) {
            ravines(c, at);
        }
        caverns(&p.caves, at, noise);
        tunnels(&p.caves, c, at, noise);
    }
}

/// Cliffs are rough: 3D noise, too weak to lift anything off a slope.
#[inline(always)]
fn rough<V: Lanes, N: Noise<V>>(most: f32, c: &Below<V>, at: &mut Rows<V>, noise: &mut N) {
    let rough = V::all(most) * c.rock * V::all((4.0 / (at.margin * 0.5)).min(1.0));
    let near = rough + V::all(at.margin);
    let is_rough = rough.gt(V::all(0.0));
    let error = off::<V, N>(most);
    let Lists { list, a, .. } = &mut *at.room;
    listed!(list, at.rows, |row| V::and(is_rough, row.distance.abs().lt(near)));
    noise.read(ROCK, (at.x, at.z), at.first, at.rows, list, a);
    for (&j, n) in list.iter().zip(&*a) {
        let row = &mut at.rows[j as usize];
        let on = V::and(is_rough, row.distance.abs().lt(near));
        row.distance = V::pick(on, row.distance + rough * V::load(&n.0), row.distance);
        row.base = row.distance;
        row.error = V::pick(on, V::all(error), row.error);
    }
}

/// How far off a distance is that is `units` a noise unit, its noise being read by `N`; with
/// room for its sums' rounding.
#[inline(always)]
fn off<V: Lanes, N: Noise<V>>(units: f32) -> f32 {
    1.05 * units * N::SLACK
}

/// The start's tunnels, where two noises are both near zero.
#[inline(always)]
fn shallow<V: Lanes, N: Noise<V>>(k: &params::Caves, c: &Below<V>, at: &mut Rows<V>, noise: &mut N) {
    let (all, units) = (V::all, k.shallow_size / SLOPE);
    let error = off::<V, N>(units);
    let Lists { list, a, b, .. } = &mut *at.room;
    listed!(list, at.rows, |row| shallow_at(c, row, at.margin));
    noise.read(SHALLOW[0], (at.x, at.z), at.first, at.rows, list, a);
    noise.read(SHALLOW[1], (at.x, at.z), at.first, at.rows, list, b);
    for (&j, (a, b)) in list.iter().zip(a.iter().zip(&*b)) {
        let row = &mut at.rows[j as usize];
        // Narrowing to nothing at the band's ends and toward the floor.
        let band = step(CAVE_DEPTH.0, CAVE_DEPTH.0 + 5.0, row.depth) * step(CAVE_DEPTH.1, CAVE_DEPTH.1 - 8.0, row.depth) * step(CAVE_FLOOR, CAVE_FLOOR + 6.0, row.y);
        let radius = c.cave * band;
        let (a, b) = (V::load(&a.0).abs(), V::load(&b.0).abs());
        let on = V::and(shallow_at(c, row, at.margin), a.lt(radius + all(at.margin / units) + all(N::SLACK)));
        row.dig(on, (a.max(b) - radius) * all(units), error);
    }
}

#[inline(always)]
fn shallow_at<V: Lanes>(c: &Below<V>, row: &Row<V>, margin: f32) -> V::Mask {
    let all = V::all;
    let on = V::and(c.cave.gt(all(0.0)), row.distance.gt(all(-margin)));
    V::and(V::and(on, row.y.gt(all(CAVE_FLOOR))), V::and(row.depth.gt(all(CAVE_DEPTH.0)), row.depth.lt(all(CAVE_DEPTH.1))))
}

/// Ravines: a slot along a line, narrowing to a V at its depth.
#[inline(always)]
fn ravines<V: Lanes>(c: &Below<V>, at: &mut Rows<V>) {
    let [off, half, down] = c.ravine;
    let zero = V::all(0.0);
    let some = half.gt(zero);
    for &j in &at.room.deep {
        let row = &mut at.rows[j as usize];
        let on = V::and(row.deep, V::and(some, row.depth.lt(down)));
        if V::any(on) {
            let t = (row.depth / down).max(zero);
            row.dig(on, off - half * row.allow * (V::all(1.0) - t * t), 0.0);
        }
    }
}

/// Caverns: squashed blobs, more of them deeper, with pillars standing in them.
#[inline(always)]
fn caverns<V: Lanes, N: Noise<V>>(k: &params::Caves, at: &mut Rows<V>, noise: &mut N) {
    let (all, units, pillars) = (V::all, k.cavern_height / SLOPE, k.pillar_size / SLOPE);
    // The noise's first octave, and 0.35 of its second.
    let error = off::<V, N>(1.35 * units);
    let place = (at.x, at.z);
    let Lists { deep, list, a, b, c, .. } = &mut *at.room;
    noise.read(CAVERN, place, at.first, at.rows, deep, a);
    let mut n = 0;
    list.resize(deep.len(), 0);
    for (i, &j) in deep.iter().enumerate() {
        let row = &mut at.rows[j as usize];
        let on = V::and(row.deep, row.depth.gt(all(k.cavern_cover)));
        row.kept = cavern_threshold(k, row.depth, row.allow);
        // The second octave adds at most about 0.3.
        let over = V::load(&a[i].0) + all(0.3) - (row.kept - all(at.margin / units));
        row.unsure(on, over, 2.0 * N::SLACK);
        let any = V::any(V::and(on, over.gt(all(0.0))));
        // (Never ahead of what is still to be read.)
        (a[n], list[n]) = (a[i], j);
        n += any as usize;
    }
    list.truncate(n);
    noise.read(CAVERN_DETAIL, place, at.first, at.rows, list, b);
    noise.read(PILLAR, place, at.first, at.rows, list, c);
    for (i, &j) in list.iter().enumerate() {
        let row = &mut at.rows[j as usize];
        let n = V::load(&a[i].0);
        let on = V::and(V::and(row.deep, row.depth.gt(all(k.cavern_cover))), (row.kept - all(at.margin / units)).lt(n + all(0.3)));
        let cavern = (row.kept - (n + all(0.35) * V::load(&b[i].0))) * all(units);
        row.dig(on, cavern.max((V::load(&c[i].0) - all(k.pillar_rarity)) * all(pillars)), error);
    }
}

/// How far samples at heights `y` are out of the caverns alone, `depth` under the ground, with
/// nothing beside them to see to; infinitely far where there surely is none. `noise`: the
/// fields [`CAVERN`], [`CAVERN_DETAIL`] and [`PILLAR`] there, up to `slack` off. With the lanes where that may decide whether there is any.
#[inline(always)]
pub(super) fn cavern_alone<V: Lanes>(k: &params::Caves, y: V, depth: V, deep: V, slack: f32, [c, detail, pillar]: [V; 3]) -> (V, V::Mask) {
    let (all, units, pillars) = (V::all, k.cavern_height / SLOPE, k.pillar_size / SLOPE);
    let allow = deep_allowed(deep, y);
    let threshold = cavern_threshold(k, depth, allow);
    let on = V::and(allow.gt(all(0.0)), threshold.lt(c + all(0.3)));
    let cavern = (threshold - (c + all(0.35) * detail)) * all(units);
    let distance = V::pick(on, cavern.max((pillar - all(k.pillar_rarity)) * all(pillars)), all(f32::INFINITY));
    (distance, (c + all(0.3) - threshold).abs().lt(all(2.0 * slack)))
}

/// What the cavern noise has to be over: less deeper down.
#[inline(always)]
fn cavern_threshold<V: Lanes>(k: &params::Caves, depth: V, allow: V) -> V {
    let all = V::all;
    let fade = allow * step(k.cavern_cover, k.cavern_cover + 18.0, depth);
    all(k.cavern_rarity) - all(0.1) * step(30.0, 140.0, depth) + (all(1.0) - fade) * all(0.8)
}

/// Tunnels, long and wide, and crawlways, short and narrow: where two noises are both near
/// zero. Under the ground, but at entrances.
#[inline(always)]
fn tunnels<V: Lanes, N: Noise<V>>(k: &params::Caves, c: &Below<V>, at: &mut Rows<V>, noise: &mut N) {
    for &j in &at.room.deep {
        let row = &mut at.rows[j as usize];
        // Open by so much.
        row.kept = step(3.0, 8.0, row.depth).max(c.entrance) * row.allow;
        row.deep = V::and(row.deep, row.kept.gt(V::all(0.0)));
    }
    tunnel(k.tunnel_size, (k.tunnel_width, k.tunnel_widen), TUNNEL, at, noise);
    tunnel(k.crawl_size, (k.crawl_width, k.crawl_widen), CRAWL, at, noise);
}

/// One kind: how long, how narrow and by how much wider at the most.
#[inline(always)]
fn tunnel<V: Lanes, N: Noise<V>>(scale: f32, (narrow, widen): (f32, f32), fields: [usize; 2], at: &mut Rows<V>, noise: &mut N) {
    let all = V::all;
    let units = scale / SLOPE;
    // How wide the tunnels run here is asked only where a tunnel's cheap reject (at its widest)
    // passes. It is "about" 0..1: the bound leaves it room.
    let (widest, margin) = (all(narrow + 1.5 * widen), all(at.margin / units));
    let error = off::<V, N>(units * (1.0 + 0.5 * widen));
    let place = (at.x, at.z);
    let Lists { deep, list, a, b, c, .. } = &mut *at.room;
    noise.read(fields[0], place, at.first, at.rows, deep, a);
    let mut n = 0;
    list.resize(deep.len(), 0);
    for (i, &j) in deep.iter().enumerate() {
        let row = &at.rows[j as usize];
        let any = V::any(V::and(row.deep, V::load(&a[i].0).abs().lt(widest * row.kept + margin + all(N::SLACK))));
        (a[n], list[n]) = (a[i], j);
        n += any as usize;
    }
    list.truncate(n);
    noise.read(TUNNEL_WIDTH, place, at.first, at.rows, list, b);
    noise.read(fields[1], place, at.first, at.rows, list, c);
    for (i, &j) in list.iter().enumerate() {
        let row = &mut at.rows[j as usize];
        let n = V::load(&a[i].0).abs();
        let wide = all(0.5) + all(0.5) * V::load(&b[i].0);
        let radius = (all(narrow) + all(widen) * wide) * row.kept;
        let on = V::and(n.lt(widest * row.kept + margin + all(N::SLACK)), n.lt(radius + margin + all(2.0 * N::SLACK)));
        row.dig(V::and(row.deep, on), (n.max(V::load(&c[i].0).abs()) - radius) * all(units), error);
    }
}
