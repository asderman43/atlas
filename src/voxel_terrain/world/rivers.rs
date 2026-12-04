//! Rivers: channels from highland lakes and springs down to the sea, as a
//! pure function of world position (`docs/world-and-lod.md`, "Rivers").
//!
//! A river starts at a lake (its outlet) or at a spring on high ground, both
//! from the lake grid's cells (`WorldGen::lake_at`, `river_head`), and is
//! traced by steepest descent (filling and spilling out of hollows) down a
//! potential: the ground before any lake or river is cut in (`raw_shape`)
//! plus a pull down the continent towards the coast: so a river is a function of its cell alone, like a
//! lake. It ends where it reaches the sea or another lake; one that ends in
//! a hollow (or in a lake whose own river doesn't get to the sea) isn't a
//! river at all, as it would be fed forever into a dead end.
//! Its water level falls along it, never rises: it follows the ground a
//! little below it, falls at most [`MAX_FALL`] per step while the ground
//! drops faster (the banks rise round it), and drops straight down where
//! that would leave it more than [`MAX_BANK`] over the ground: a waterfall.
//!
//! `WorldGen::shape` cuts every river near a point into the ground with
//! the lakes' two continuous rules (a dam raising banks, a cap lowering the
//! channel), so the result is continuous and the mesher sees no step. The
//! rivers near a point come from a global index of their segments, built
//! lazily per region of lake cells: whatever asks first, the same rivers
//! come out.

use std::sync::{Arc, OnceLock, RwLock};

use bevy::{
    platform::collections::{HashMap, HashSet},
    prelude::*,
};

use super::generator::{WorldGen, LAKE_CELL, LAKE_RIM, LAKE_SHORE, SEA_LEVEL};

/// Samples between a river's points.
pub const RIVER_STEP: f32 = 4.0;
/// Most points a river has: it is at most this many steps long.
const MAX_POINTS: usize = 700;
/// Most a river's level falls per step while the ground falls faster.
pub const MAX_FALL: f32 = 1.2;
/// Most a river runs over the ground on its banks before it falls as a
/// waterfall to follow it down.
const MAX_BANK: f32 = 8.0;
/// How much a river's routing potential rises per unit of the continent
/// noise (`Shape::continent`, about -1 at sea to 1 deep inland).
const COAST_PULL: f32 = 120.0;
/// Points over which a lake's outlet settles from the lake's level
/// (shallow, barely falling) into a river.
const HEAD_POINTS: f32 = 10.0;
/// The highest sill a river climbs out of a hollow.
const SPILL: f32 = 8.0;
/// The water surface sits this far below the ground it follows.
const BELOW_GROUND: f32 = 1.0;
/// How far a river changes the ground beyond its half-width: its cut opens
/// out until it clears any hill within this.
const REACH: f32 = 80.0;
/// Index buckets, in samples.
const BUCKET: f32 = 64.0;

/// One point of a river: where, its water level, and the channel's
/// half-width and depth.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RiverPoint {
    pub p: Vec2,
    pub level: f32,
    pub width: f32,
    pub depth: f32,
}

/// A river, from its head down.
#[derive(Clone, Debug, PartialEq)]
pub struct River {
    pub points: Vec<RiverPoint>,
    /// Where water enters it: a lake's centre (level the lake's), or the
    /// spring at its head.
    pub head: Vec2,
    pub head_level: f32,
}

/// Where a river is nearest a point: its distance from the river's line,
/// and the level, half-width and depth there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RiverHit {
    pub distance: f32,
    pub level: f32,
    pub width: f32,
    pub depth: f32,
    /// The river's head and its last point: which river this is, for the
    /// lake it leaves or ends in.
    pub head: Vec2,
    pub mouth: Vec2,
}

impl RiverHit {
    /// The dam: banks a sample over the water out to 1.5 half-widths,
    /// falling away beyond, steeply after a few samples.
    pub fn dam(&self) -> f32 {
        let s = self.distance - self.width * 1.5;
        self.level + 1.0 - s.max(0.0) * 0.6 - (s - 6.0).max(0.0) * 4.0
    }

    /// The cap: the channel (`depth` under the level in the middle, the
    /// level at the half-width), then a cut opening out, steepening until
    /// it clears any hill within [`REACH`].
    pub fn cap(&self) -> f32 {
        let s = self.distance;
        if s < self.width {
            let u = s / self.width;
            self.level - self.depth * (1.0 - u * u)
        } else {
            let out = s - self.width;
            self.level + out * 0.8 + (out - 4.0).max(0.0).powi(2) * 0.08
        }
    }
}

/// The rivers of one world (seed and window), indexed by bucket.
#[derive(Default)]
struct Index {
    rivers: Vec<Arc<River>>,
    /// Per bucket, (river, segment) pairs whose reach touches it.
    buckets: HashMap<IVec2, Vec<(u32, u32)>>,
    /// Lake cells whose river has been traced.
    traced: HashSet<IVec2>,
    /// Regions (lake cells) every river reaching which has been traced.
    regions: HashSet<IVec2>,
}

type Indexes = RwLock<HashMap<(u32, u32, u32), Index>>;

fn indexes() -> &'static Indexes {
    static INDEXES: OnceLock<Indexes> = OnceLock::new();
    INDEXES.get_or_init(Default::default)
}

/// Lake cells round a region whose rivers can reach it: a river is at
/// most [`MAX_POINTS`] steps long, plus its reach.
fn cells_reaching() -> i32 {
    ((MAX_POINTS as f32 * RIVER_STEP + REACH + 10.0) / LAKE_CELL).ceil() as i32 + 1
}

impl WorldGen {
    fn index_key(&self) -> (u32, u32, u32) {
        (self.seed, self.window.x.to_bits(), self.window.y.to_bits())
    }

    /// Calls `f` with the index, once every river that can reach region
    /// `region` is in it.
    fn with_index<T>(&self, region: IVec2, f: impl FnOnce(&Index) -> T) -> T {
        let key = self.index_key();
        {
            let all = indexes().read().unwrap();
            if let Some(index) = all.get(&key).filter(|i| i.regions.contains(&region)) {
                return f(index);
            }
        }
        // Trace what is missing outside the lock (rivers only read the
        // raw ground and lakes), then add it.
        let n = cells_reaching();
        let traced: HashSet<IVec2> = indexes().read().unwrap().get(&key).map(|i| i.traced.clone()).unwrap_or_default();
        let mut new = Vec::new();
        for dz in -n..=n {
            for dx in -n..=n {
                let c = region + IVec2::new(dx, dz);
                if !traced.contains(&c) {
                    new.push((c, self.trace_river(c)));
                }
            }
        }
        let mut all = indexes().write().unwrap();
        let index = all.entry(key).or_default();
        for (c, river) in new {
            if !index.traced.insert(c) {
                continue;
            }
            if let Some(river) = river {
                index.add(river);
            }
        }
        index.regions.insert(region);
        f(index)
    }

    /// The river from lake cell `c`, if it has one: its lake's outlet, or
    /// a spring on high ground where the cell has no lake.
    pub fn river_from(&self, c: IVec2) -> Option<Arc<River>> {
        self.with_index(c, |index| index.rivers.iter().find(|r| (r.head / LAKE_CELL).floor().as_ivec2() == c).cloned())
    }

    /// Every river with a point within `margin` of the box `min..max`.
    pub fn rivers_over(&self, min: Vec2, max: Vec2, margin: f32) -> Vec<Arc<River>> {
        let (lo, hi) = ((min - margin) / LAKE_CELL, (max + margin) / LAKE_CELL);
        let (lo, hi) = (lo.floor().as_ivec2(), hi.floor().as_ivec2());
        let mut out: Vec<Arc<River>> = Vec::new();
        for z in lo.y..=hi.y {
            for x in lo.x..=hi.x {
                self.with_index(IVec2::new(x, z), |index| {
                    for r in &index.rivers {
                        let near = r.points.iter().any(|q| q.p.cmpge(min - margin).all() && q.p.cmple(max + margin).all());
                        if near && !out.iter().any(|o| Arc::ptr_eq(o, r)) {
                            out.push(r.clone());
                        }
                    }
                });
            }
        }
        out.sort_by(|a, b| a.head.x.total_cmp(&b.head.x).then(a.head.y.total_cmp(&b.head.y)));
        out
    }

    /// The world cells where rivers feed the box of world samples
    /// `min..max`: each river's head inside it (a lake's centre, at its
    /// level, or a spring), and where each river enters it from outside.
    /// The window's sim tops these up (`WaterSim::inflows`), so its rivers
    /// flow; their water leaves over the window's side downstream.
    pub fn river_inflows(&self, min: IVec3, max: IVec3) -> Vec<IVec3> {
        let inside = |p: Vec2| p.cmpge(min.xz().as_vec2()).all() && p.cmplt(max.xz().as_vec2()).all();
        let mut out = Vec::new();
        for river in self.rivers_over(min.xz().as_vec2(), max.xz().as_vec2(), 0.0) {
            let mut cells = Vec::new();
            if inside(river.head) {
                cells.push((river.head, river.head_level));
            }
            let mut was_in = inside(river.head);
            for q in &river.points {
                let now = inside(q.p);
                if now && !was_in {
                    cells.push((q.p, q.level));
                }
                was_in = now;
            }
            for (p, level) in cells {
                let c = IVec3::new(p.x.floor() as i32, level.floor() as i32, p.y.floor() as i32);
                if c.y >= min.y && c.y < max.y {
                    out.push(c);
                }
            }
        }
        out
    }

    /// What the rivers near `p` do to the ground there: every segment
    /// within reach, not just each river's nearest, so where a river bends
    /// back near itself the result stays continuous (a max of dams and a
    /// min of caps, each continuous). `lake`: the lake whose rim this is
    /// near, for [`RiverCarve::through`].
    pub fn river_carve(&self, p: Vec2, lake: Option<&super::generator::Lake>) -> Option<RiverCarve> {
        let region = (p / LAKE_CELL).floor().as_ivec2();
        self.with_index(region, |index| {
            let list = index.buckets.get(&(p / BUCKET).floor().as_ivec2())?;
            let mut out: Option<RiverCarve> = None;
            // Each stretch's (level, cap) here.
            let mut caps: Vec<(f32, f32)> = Vec::new();
            for &(r, s) in list {
                let river = &index.rivers[r as usize];
                let hit = segment_hit(river, s as usize, p);
                if hit.distance > hit.width + REACH {
                    continue;
                }
                let own = lake.is_some_and(|l| hit.head == l.centre || l.distance(hit.mouth, self.seed) < LAKE_RIM);
                caps.push((hit.level, hit.cap()));
                let c = out.get_or_insert(RiverCarve { dam: f32::MIN, cap: f32::MAX, through: f32::MAX, water: None, edge: f32::MAX });
                c.dam = c.dam.max(hit.dam());
                c.cap = c.cap.min(hit.cap());
                if own {
                    c.through = c.through.min(hit.cap());
                }
                c.edge = c.edge.min(hit.distance - hit.width);
                // The lowest channel's: the caps take the lowest floor where
                // channels overlap (a river passing near itself on its way
                // into a pond), and the water stands on it.
                if hit.distance < hit.width && c.water.is_none_or(|(_, level)| hit.level < level) {
                    c.water = Some((hit.distance, hit.level));
                }
            }
            // Where a lower stretch's cut takes the ground under this
            // channel's level (a river passing near itself into a pond),
            // the bank is gone: the water stands at the lower level.
            if let Some(RiverCarve { water: Some((_, level)), .. }) = &mut out {
                for &(l, cap) in &caps {
                    if cap < *level - 0.25 {
                        *level = level.min(l);
                    }
                }
            }
            out
        })
    }

    /// Up to four rivers near `p` (within their reach), each at its
    /// nearest segment, nearest first.
    pub fn river_hits(&self, p: Vec2) -> [Option<RiverHit>; 4] {
        let region = (p / LAKE_CELL).floor().as_ivec2();
        self.with_index(region, |index| {
            let mut best: [Option<(u32, RiverHit)>; 4] = [None; 4];
            let Some(list) = index.buckets.get(&(p / BUCKET).floor().as_ivec2()) else {
                return [None; 4];
            };
            for &(r, s) in list {
                let hit = segment_hit(&index.rivers[r as usize], s as usize, p);
                if hit.distance > hit.width + REACH {
                    continue;
                }
                // The nearest segment per river; past four rivers, the
                // nearest four (max and min are commutative, so the order
                // the index holds them in doesn't matter).
                if let Some(k) = best.iter().position(|e| e.is_some_and(|(o, _)| o == r)) {
                    if best[k].is_some_and(|(_, h)| hit.distance < h.distance) {
                        best[k] = Some((r, hit));
                    }
                } else if let Some(k) = best.iter().position(|e| e.is_none()) {
                    best[k] = Some((r, hit));
                } else {
                    let far = (0..4).max_by(|&i, &j| best[i].unwrap().1.distance.total_cmp(&best[j].unwrap().1.distance)).unwrap();
                    if hit.distance < best[far].unwrap().1.distance {
                        best[far] = Some((r, hit));
                    }
                }
            }
            let mut out = best.map(|e| e.map(|(_, h)| h));
            out.sort_by(|a, b| match (a, b) {
                (Some(a), Some(b)) => a.distance.total_cmp(&b.distance).then(a.level.total_cmp(&b.level)),
                (Some(_), None) => std::cmp::Ordering::Less,
                (None, Some(_)) => std::cmp::Ordering::Greater,
                (None, None) => std::cmp::Ordering::Equal,
            });
            out
        })
    }

    /// Where lake cell `c`'s river starts: its lake (centre, level), or a
    /// spring on high ground where the cell has no lake (at the cell's
    /// candidate point, on soil well above the sea).
    fn river_head(&self, c: IVec2) -> Option<(Vec2, f32, bool)> {
        if let Some(lake) = self.lake_at(c) {
            return Some((lake.centre, lake.level, true));
        }
        let (centre, _) = self.lake_candidate(c);
        if (centre - self.window_centre()).length() < 400.0 {
            return None;
        }
        let ground = self.raw_shape(centre.x, centre.y);
        (ground.height > SEA_LEVEL + 14.0).then_some((centre, ground.height - BELOW_GROUND, false))
    }

    /// Traces lake cell `c`'s river: steepest descent over the raw ground
    /// from its head, 16 directions a [`RIVER_STEP`] out, never turning
    /// back; across flats it looks further, and out of a hollow it climbs
    /// the lowest sill up to [`SPILL`] high (as water fills and spills). A
    /// lake's river starts where the ground beyond its rim is lowest.
    fn trace_river(&self, c: IVec2) -> Option<River> {
        let (head, head_level, from_lake) = self.river_head(c)?;
        let own = if from_lake { self.lake_at(c) } else { None };
        let ground = |p: Vec2| self.raw_shape(p.x, p.y).height;
        // Rivers descend a potential, not the ground: the ground plus a
        // slope down the continent noise towards the coast, so across bumpy lowland
        // they keep going seaward (cutting through a rise in a gorge)
        // instead of ending in the first hollow.
        let potential = |p: Vec2| {
            let s = self.raw_shape(p.x, p.y);
            (s.height + COAST_PULL * s.continent, s.height)
        };
        let (mut p, mut dir) = (head, Vec2::ZERO);
        if let Some(lake) = own {
            // The lowest ground just past the rim, all round.
            let mut best = (f32::MAX, head, Vec2::ZERO);
            for k in 0..48 {
                let d = Vec2::from_angle(k as f32 / 48.0 * std::f32::consts::TAU);
                let mut q = head;
                while lake.distance(q, self.seed) < LAKE_RIM + 0.1 && (q - head).length() < lake.reach() {
                    q += d * 2.0;
                }
                let hq = ground(q);
                if hq < best.0 {
                    best = (hq, q, d);
                }
            }
            (p, dir) = (best.1, best.2);
        }
        let mut h = potential(p).0;
        let mut into_lake: Option<IVec2> = None;
        let mut to_sea = false;
        // Ground already crossed (6-sample cells): never again, or a river
        // in a basin of hollows walks in circles.
        let cell = |q: Vec2| (q / 6.0).round().as_ivec2();
        let mut visited: HashSet<IVec2> = HashSet::default();
        visited.insert(cell(p));
        let mut level = head_level;
        let mut points: Vec<RiverPoint> = Vec::new();
        let mut steps = 0;
        while points.len() < MAX_POINTS && steps < MAX_POINTS * 2 {
            steps += 1;
            let mut next: Option<(Vec2, f32, f32, Vec2)> = None;
            for reach in [1.0, 2.5, 6.0] {
                for k in 0..16 {
                    let d = Vec2::from_angle(k as f32 / 16.0 * std::f32::consts::TAU);
                    if d.dot(dir) < -0.2 {
                        continue;
                    }
                    let q = p + d * RIVER_STEP * reach;
                    if visited.contains(&cell(q)) {
                        continue;
                    }
                    let (hq, gq) = potential(q);
                    if hq < next.map_or(h, |(_, best, _, _)| best) {
                        next = Some((q, hq, gq, d));
                    }
                }
                if next.is_some() {
                    break;
                }
            }
            if next.is_none() {
                // A hollow: over its lowest sill ahead, if low enough.
                for k in 0..32 {
                    let d = Vec2::from_angle(k as f32 / 16.0 * std::f32::consts::TAU);
                    if d.dot(dir) < -0.2 && dir != Vec2::ZERO {
                        continue;
                    }
                    let q = p + d * RIVER_STEP * if k < 16 { 2.5 } else { 5.0 };
                    if visited.contains(&cell(q)) {
                        continue;
                    }
                    let (hq, gq) = potential(q);
                    if hq < h + SPILL && next.is_none_or(|(_, best, _, _)| hq < best) {
                        next = Some((q, hq, gq, d));
                    }
                }
            }
            let Some((q, hq, gq, d)) = next else { break };
            // Mark the way there, so nothing crosses back over it.
            for k in 1..=4 {
                visited.insert(cell(p + (q - p) * k as f32 / 4.0));
            }
            let g;
            (p, h, g, dir) = (q, hq, gq, d);
            let inside_own = own.is_some_and(|lake| lake.distance(p, self.seed) < LAKE_SHORE);
            if inside_own {
                continue;
            }
            // The level: follow the ground down, slower than it falls, and
            // fall straight down where the banks would stand too high.
            // Leaving a lake it holds the lake's level, shallow, for a few
            // points (else its sill would drain the lake), then settles in.
            let along = points.len() as f32;
            let settle = (along / HEAD_POINTS).min(1.0);
            let target = g - BELOW_GROUND;
            let fall = MAX_FALL * if from_lake { settle * settle } else { 1.0 };
            level = if target < level - MAX_BANK && settle >= 1.0 { target } else { level.min(target.max(level - fall)) };
            level = level.max(SEA_LEVEL);
            let width = if from_lake { 3.0 } else { 1.8 } + 2.5 * (along / 120.0).min(1.0);
            let depth = (1.0 + 0.25 * width) * if from_lake { 0.3 + 0.7 * settle } else { 1.0 };
            points.push(RiverPoint { p, level, width, depth });
            // The sea or another lake takes it.
            if g < SEA_LEVEL - 0.5 {
                to_sea = true;
                break;
            }
            if let Some((lake, d)) = self.lake_near(p) {
                if d < LAKE_RIM && Some(lake) != own {
                    into_lake = Some((lake.centre / LAKE_CELL).floor().as_ivec2());
                    break;
                }
            }
        }
        // Only a river that gets to the sea, itself or through the lakes
        // it runs into (lower ones, so this ends): one ending in a hollow
        // would be fed forever into a dead end.
        let through_lake = into_lake.is_some_and(|c| self.lake_at(c).is_some_and(|l| l.level < head_level + 0.01) && self.trace_river(c).is_some());
        (points.len() >= 12 && (to_sea || through_lake)).then_some(River { points, head, head_level })
    }
}

/// What the rivers near a point do to the ground ([`WorldGen::river_carve`]).
#[derive(Clone, Copy, Debug)]
pub struct RiverCarve {
    /// The highest dam, and the lowest cap.
    pub dam: f32,
    pub cap: f32,
    /// The lowest cap of the rivers that leave or end in the lake asked
    /// about: they go through its rim, others don't.
    pub through: f32,
    /// The lowest channel's (distance, level), of those `p` is in; lower
    /// where another stretch's cut takes the ground below it (no bank
    /// holds it there).
    pub water: Option<(f32, f32)>,
    /// How far `p` is outside the nearest channel (negative inside).
    pub edge: f32,
}

/// River `river`'s segment `s` (points `s` and `s + 1`) as seen from `p`.
fn segment_hit(river: &River, s: usize, p: Vec2) -> RiverHit {
    let (a, b) = (river.points[s], river.points[s + 1]);
    let ab = b.p - a.p;
    let t = ((p - a.p).dot(ab) / ab.length_squared().max(1e-6)).clamp(0.0, 1.0);
    let mix = |u: f32, v: f32| u + (v - u) * t;
    RiverHit {
        distance: (a.p + ab * t - p).length(),
        level: mix(a.level, b.level),
        width: mix(a.width, b.width),
        depth: mix(a.depth, b.depth),
        head: river.head,
        mouth: river.points.last().unwrap().p,
    }
}

impl Index {
    fn add(&mut self, river: River) {
        let r = self.rivers.len() as u32;
        for s in 0..river.points.len() - 1 {
            let (a, b) = (river.points[s], river.points[s + 1]);
            let reach = a.width.max(b.width) + REACH;
            let lo = (a.p.min(b.p) - reach) / BUCKET;
            let hi = (a.p.max(b.p) + reach) / BUCKET;
            for z in lo.y.floor() as i32..=hi.y.floor() as i32 {
                for x in lo.x.floor() as i32..=hi.x.floor() as i32 {
                    self.buckets.entry(IVec2::new(x, z)).or_default().push((r, s as u32));
                }
            }
        }
        self.rivers.push(Arc::new(river));
    }
}
