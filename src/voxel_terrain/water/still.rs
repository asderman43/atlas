//! Still water (`docs/volume-water.md`): finite, Terraria-style, 8 levels
//! per sample, in world coordinates.
//!
//! Each tick, active samples are visited bottom up. Water falls as far as
//! the sample below has room; water that can't fall spreads to its sides,
//! half of it toward a drop, else half the difference to a neighbour at
//! least 2 levels lower. Every [`BODY_EVERY`] ticks, each body (6-connected
//! water) touched since the last pass:
//! - **balances**: a level moves from its highest surface to the lowest
//!   place in it that takes water, Dwarf-Fortress pressure;
//! - **drops what can't settle**: surfaces 1 level over the rest in a
//!   quiet body lose it;
//! - is a **spring** when it holds [`SPRING_VOLUME`] or more and leaves by
//!   1 to [`SPRING_WIDTH`] outlets. Its outlets become river sources
//!   (`rivers.rs`), and still water no longer enters them.

use bevy::{
    math::IVec3,
    platform::collections::{HashMap, HashSet},
};

/// Levels in a full sample.
pub const FULL: u8 = 8;

/// A body holding at least this much (levels) that trickles out is a spring.
pub const SPRING_VOLUME: u32 = 32;

/// A trickle: this many outlets at most.
pub const SPRING_WIDTH: usize = 2;

/// Ticks between passes over the bodies.
pub const BODY_EVERY: u32 = 4;

/// The largest body a pass looks at whole (a bigger one is left as it is).
const BODY_MAX: usize = 200_000;

/// Levels moved per body per pass, at most, balancing.
const BALANCE_MOVES: usize = 512;

const BRICK: i32 = 16;
const SIDES: [IVec3; 4] = [IVec3::X, IVec3::Z, IVec3::NEG_X, IVec3::NEG_Z];
const NEIGHBOURS: [IVec3; 6] = [IVec3::X, IVec3::NEG_X, IVec3::Y, IVec3::NEG_Y, IVec3::Z, IVec3::NEG_Z];

/// Where water can be, in world samples.
pub trait Land {
    /// The sample is simulated (inside the window).
    fn inside(&self, c: IVec3) -> bool;
    /// The sample is ground (outside the window counts as ground).
    fn solid(&self, c: IVec3) -> bool;
    fn open(&self, c: IVec3) -> bool {
        self.inside(c) && !self.solid(c)
    }
}

/// A spring: still water leaving a body at `outlet` (an empty sample) from
/// the body's sample `from`; `strength` is the body's volume.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Spring {
    pub outlet: IVec3,
    pub from: IVec3,
    pub strength: u32,
}

/// What a tick changed.
#[derive(Default, Debug)]
pub struct Changes {
    /// Samples whose amount changed.
    pub cells: Vec<IVec3>,
    /// Of those, the ones that became wet or dry.
    pub wetness: Vec<IVec3>,
    /// The springs changed (rivers need their sources again).
    pub springs: bool,
}

#[derive(Clone, Debug, Default)]
pub struct StillWater {
    bricks: HashMap<IVec3, Box<[u8; (BRICK * BRICK * BRICK) as usize]>>,
    /// Samples to visit next tick.
    active: HashSet<IVec3>,
    /// Samples changed since the last body pass.
    touched: HashSet<IVec3>,
    /// Samples water moved out of or into by the tick rules since the last
    /// pass (a body without any is quiet).
    moved: HashSet<IVec3>,
    /// Springs by outlet.
    springs: HashMap<IVec3, Spring>,
    ticks: u32,
}

impl StillWater {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn get(&self, c: IVec3) -> u8 {
        let (b, i) = (c.div_euclid(IVec3::splat(BRICK)), c.rem_euclid(IVec3::splat(BRICK)));
        self.bricks.get(&b).map_or(0, |brick| brick[(i.x + BRICK * (i.y + BRICK * i.z)) as usize])
    }

    fn put(&mut self, c: IVec3, a: u8, changes: &mut Changes) {
        let was = self.get(c);
        if was == a {
            return;
        }
        let (b, i) = (c.div_euclid(IVec3::splat(BRICK)), c.rem_euclid(IVec3::splat(BRICK)));
        let i = (i.x + BRICK * (i.y + BRICK * i.z)) as usize;
        if a == 0 {
            if let Some(brick) = self.bricks.get_mut(&b) {
                brick[i] = 0;
                if brick.iter().all(|&v| v == 0) {
                    self.bricks.remove(&b);
                }
            }
        } else {
            self.bricks.entry(b).or_insert_with(|| Box::new([0; (BRICK * BRICK * BRICK) as usize]))[i] = a;
        }
        changes.cells.push(c);
        if (was == 0) != (a == 0) {
            changes.wetness.push(c);
        }
        self.touched.insert(c);
        self.wake(c);
    }

    fn wake(&mut self, c: IVec3) {
        self.active.insert(c);
        for d in NEIGHBOURS {
            self.active.insert(c + d);
        }
        // Water beside the sample over this one sees a drop through it.
        for d in SIDES {
            self.active.insert(c + IVec3::Y + d);
        }
    }

    /// Whether still water may go into `c`: open, and not a spring's outlet.
    fn takes(&self, land: &impl Land, c: IVec3) -> bool {
        land.open(c) && !self.springs.contains_key(&c)
    }

    /// Adds up to `amount` levels at `c`, or over it where it is full (up
    /// through full water: pouring into a pool raises it); how much went
    /// in. Poured water counts as moving (the body isn't quiet).
    pub fn pour(&mut self, land: &impl Land, c: IVec3, amount: u8, changes: &mut Changes) -> u8 {
        let mut c = c;
        while self.takes(land, c) && self.get(c) >= FULL {
            c += IVec3::Y;
        }
        if !self.takes(land, c) {
            return 0;
        }
        let a = self.get(c);
        let add = amount.min(FULL - a);
        self.put(c, a + add, changes);
        self.moved.insert(c);
        add
    }

    /// Takes the water out of every sample within `r` of `c`; how many
    /// levels went.
    pub fn drain(&mut self, c: IVec3, r: i32, changes: &mut Changes) -> u32 {
        let mut gone = 0;
        for z in -r..=r {
            for y in -r..=r {
                for x in -r..=r {
                    let p = c + IVec3::new(x, y, z);
                    if IVec3::new(x, y, z).length_squared() <= r * r {
                        gone += self.get(p) as u32;
                        self.put(p, 0, changes);
                    }
                }
            }
        }
        gone
    }

    /// A river reached still water at `c`: if its body is a puddle (less
    /// than [`SPRING_VOLUME`]), the river takes it in (it goes). Whether it
    /// went.
    pub fn absorb_puddle(&mut self, c: IVec3, changes: &mut Changes) -> bool {
        if self.get(c) == 0 {
            return false;
        }
        let mut body = vec![c];
        let mut seen: HashSet<IVec3> = HashSet::default();
        seen.insert(c);
        let mut volume = 0u32;
        let mut i = 0;
        while i < body.len() {
            let p = body[i];
            i += 1;
            volume += self.get(p) as u32;
            if volume >= SPRING_VOLUME {
                return false;
            }
            for d in NEIGHBOURS {
                let n = p + d;
                if self.get(n) > 0 && seen.insert(n) {
                    body.push(n);
                }
            }
        }
        for p in body {
            self.put(p, 0, changes);
        }
        true
    }

    /// The ground changed in samples `min..=max`: water in samples that
    /// closed goes, and the water round wakes.
    pub fn ground_changed(&mut self, land: &impl Land, min: IVec3, max: IVec3, changes: &mut Changes) {
        for z in min.z - 1..=max.z + 1 {
            for y in min.y - 1..=max.y + 1 {
                for x in min.x - 1..=max.x + 1 {
                    let c = IVec3::new(x, y, z);
                    if self.get(c) > 0 && land.inside(c) && land.solid(c) {
                        self.put(c, 0, changes);
                    }
                    self.active.insert(c);
                    self.touched.insert(c);
                }
            }
        }
        // Springs whose outlet closed go (their body is looked at again).
        let closed: Vec<IVec3> = self.springs.keys().copied().filter(|&o| !land.open(o)).collect();
        for o in closed {
            self.springs.remove(&o);
            changes.springs = true;
        }
    }

    /// Wakes every sample with water (after the window moved: what was its
    /// edge is open now).
    pub fn wake_all(&mut self) {
        let wet: Vec<IVec3> = self.wet().map(|(c, _)| c).collect();
        for c in wet {
            self.wake(c);
            self.touched.insert(c);
        }
    }

    pub fn active_count(&self) -> usize {
        self.active.len()
    }

    /// Whether anything may still move (a tick would do something).
    pub fn busy(&self) -> bool {
        !self.active.is_empty() || !self.touched.is_empty()
    }

    pub fn springs(&self) -> impl Iterator<Item = &Spring> {
        self.springs.values()
    }

    /// Every sample with water, and its amount.
    pub fn wet(&self) -> impl Iterator<Item = (IVec3, u8)> + '_ {
        self.bricks.iter().flat_map(|(b, brick)| {
            brick.iter().enumerate().filter(|(_, v)| **v != 0).map(move |(i, v)| {
                let i = i as i32;
                (*b * BRICK + IVec3::new(i % BRICK, i / BRICK % BRICK, i / (BRICK * BRICK)), *v)
            })
        })
    }

    /// The bricks (16³, world-aligned) holding water: for meshing a box.
    pub fn bricks_in(&self, min: IVec3, max: IVec3) -> impl Iterator<Item = (IVec3, &[u8; (BRICK * BRICK * BRICK) as usize])> + '_ {
        let (lo, hi) = (min.div_euclid(IVec3::splat(BRICK)), max.div_euclid(IVec3::splat(BRICK)));
        self.bricks.iter().filter(move |(b, _)| b.cmpge(lo).all() && b.cmple(hi).all()).map(|(b, brick)| (*b * BRICK, &**brick))
    }

    /// Levels of water in all.
    pub fn total(&self) -> u64 {
        self.wet().map(|(_, a)| a as u64).sum()
    }

    pub fn memory(&self) -> usize {
        self.bricks.len() * (BRICK * BRICK * BRICK) as usize + (self.active.len() + self.touched.len() + self.moved.len()) * 16
    }

    /// Whether water at `c` falls: the sample below takes water and has room.
    pub fn falls(&self, land: &impl Land, c: IVec3) -> bool {
        let below = c - IVec3::Y;
        self.takes(land, below) && self.get(below) < FULL
    }

    /// One tick of the rules, then (every [`BODY_EVERY`]) a pass over the
    /// bodies touched.
    pub fn tick(&mut self, land: &impl Land) -> Changes {
        let mut changes = Changes::default();
        self.ticks += 1;
        let mut todo: Vec<IVec3> = self.active.drain().filter(|&c| land.inside(c)).collect();
        // Bottom up: a fall lands where water has already moved this tick.
        todo.sort_unstable_by_key(|c| (c.y, c.z, c.x));
        let turn = self.ticks as usize;
        for c in todo {
            let mut a = self.get(c);
            if a == 0 {
                continue;
            }
            if land.solid(c) {
                self.put(c, 0, &mut changes);
                continue;
            }
            let below = c - IVec3::Y;
            if self.takes(land, below) {
                let room = FULL - self.get(below);
                let m = a.min(room);
                if m > 0 {
                    self.shift(c, below, m, &mut changes);
                    a -= m;
                }
            }
            if a == 0 || self.falls(land, c) {
                continue;
            }
            for k in 0..4 {
                let n = c + SIDES[(k + turn) % 4];
                if a == 0 || !self.takes(land, n) {
                    continue;
                }
                let an = self.get(n);
                let drop = an == 0 && self.falls(land, n) && self.get(n - IVec3::Y) == 0;
                let m = if drop { a.div_ceil(2) } else if an + 2 <= a { (a - an) / 2 } else { 0 };
                if m > 0 {
                    self.shift(c, n, m, &mut changes);
                    a -= m;
                }
            }
        }
        if self.ticks.is_multiple_of(BODY_EVERY) {
            self.bodies(land, &mut changes);
        }
        changes
    }

    fn shift(&mut self, from: IVec3, to: IVec3, m: u8, changes: &mut Changes) {
        let (a, b) = (self.get(from), self.get(to));
        self.put(from, a - m, changes);
        self.put(to, b + m, changes);
        self.moved.insert(from);
        self.moved.insert(to);
    }

    /// The pass over the bodies touched since the last one.
    fn bodies(&mut self, land: &impl Land, changes: &mut Changes) {
        let touched: Vec<IVec3> = self.touched.drain().collect();
        let moved = std::mem::take(&mut self.moved);
        let mut seen: HashSet<IVec3> = HashSet::default();
        // Springs whose body is looked at are worked out again.
        let mut examined_from: HashSet<IVec3> = HashSet::default();
        let mut new_springs: Vec<Spring> = Vec::new();
        for start in touched {
            if seen.contains(&start) || self.get(start) == 0 || !land.inside(start) {
                continue;
            }
            // The body: 6-connected water.
            let mut body = vec![start];
            seen.insert(start);
            let mut i = 0;
            while i < body.len() && body.len() < BODY_MAX {
                let c = body[i];
                i += 1;
                for d in NEIGHBOURS {
                    let n = c + d;
                    if !seen.contains(&n) && self.get(n) > 0 && land.inside(n) {
                        seen.insert(n);
                        body.push(n);
                    }
                }
            }
            if body.len() >= BODY_MAX {
                continue;
            }
            examined_from.extend(body.iter().copied());
            let quiet = !body.iter().any(|c| moved.contains(c));
            self.balance(land, &body, quiet, changes);
            // Spring or not.
            let volume: u32 = body.iter().map(|&c| self.get(c) as u32).sum();
            // Outlets at the body's surface: where it spills over its lip
            // (the trickle running away below, still water itself, goes
            // down all along it, and a breach under the surface drains the
            // body). An outlet takes water and has room under it: water
            // there goes down, whether the trickle is in it yet or not.
            let top = body.iter().map(|&c| c.y * FULL as i32 + self.get(c) as i32).max().unwrap_or(0);
            let mut outlets: Vec<(IVec3, IVec3)> = Vec::new();
            for &c in &body {
                let a = self.get(c);
                if a == 0 || c.y * FULL as i32 + (a as i32) < top - FULL as i32 {
                    continue;
                }
                // On the ground: water spilling over a rim crosses it there
                // (water over water beside a gap is the body's own column).
                if !land.solid(c - IVec3::Y) {
                    continue;
                }
                let room = |s: &Self, p: IVec3| s.takes(land, p) && s.get(p) < FULL;
                for d in SIDES {
                    let n = c + d;
                    // A spring's own outlet still is one (still water no
                    // longer goes in).
                    let spring = self.springs.get(&n).is_some_and(|s| s.from == c);
                    // Water goes there and on down: over a drop, or to a
                    // lower sample with a drop beside it.
                    let drop = room(self, n - IVec3::Y);
                    let on = || SIDES.iter().any(|&e| n + e != c && room(self, n + e) && self.get(n + e) == 0 && room(self, n + e - IVec3::Y));
                    if spring || room(self, n) && (drop || self.get(n) + 2 <= a && on()) {
                        outlets.push((n, c));
                    }
                }
            }
            outlets.sort_unstable_by_key(|(o, _)| (o.x, o.y, o.z));
            outlets.dedup_by_key(|(o, _)| *o);
            if volume >= SPRING_VOLUME && (1..=SPRING_WIDTH).contains(&outlets.len()) {
                for (outlet, from) in outlets {
                    new_springs.push(Spring { outlet, from, strength: volume });
                }
            }
        }
        // Springs fed from the bodies just looked at are replaced; so are
        // ones whose feeding sample dried up.
        let key = |m: &HashMap<IVec3, Spring>| {
            let mut k: Vec<(IVec3, IVec3)> = m.values().map(|s| (s.outlet, s.from)).collect();
            k.sort_unstable_by_key(|(o, f)| (o.x, o.y, o.z, f.x, f.y, f.z));
            k
        };
        let before = key(&self.springs);
        let water = &self.bricks;
        let wet = |c: IVec3| {
            let (b, i) = (c.div_euclid(IVec3::splat(BRICK)), c.rem_euclid(IVec3::splat(BRICK)));
            water.get(&b).is_some_and(|brick| brick[(i.x + BRICK * (i.y + BRICK * i.z)) as usize] > 0)
        };
        let mut gone = Vec::new();
        self.springs.retain(|_, s| {
            let keep = !examined_from.contains(&s.from) && wet(s.from);
            if !keep {
                gone.push(s.outlet);
            }
            keep
        });
        // Water held back by an outlet that went moves again.
        for o in gone {
            self.wake(o);
        }
        for s in new_springs {
            // The trickle in the outlet becomes the river's source.
            if self.get(s.outlet) > 0 {
                self.put(s.outlet, 0, changes);
            }
            self.springs.insert(s.outlet, s);
        }
        // A strength changing alone (the volume) isn't a change of springs.
        if key(&self.springs) != before {
            changes.springs = true;
        }
    }

    /// Balances one body: levels from its highest surfaces to its lowest
    /// places that take water; a quiet body's 1-level remainder goes.
    fn balance(&mut self, land: &impl Land, body: &[IVec3], quiet: bool, changes: &mut Changes) {
        // Surfaces (water with none above) by height, and the places that
        // take water by height.
        let mut tops: Vec<(i32, IVec3)> = Vec::new();
        let mut sinks: Vec<(i32, IVec3)> = Vec::new();
        for &c in body {
            let a = self.get(c);
            if a == 0 || self.get(c + IVec3::Y) > 0 {
                continue;
            }
            let h = c.y * FULL as i32 + a as i32;
            tops.push((h, c));
            if a < FULL {
                if !self.falls(land, c) {
                    sinks.push((h, c));
                }
            } else if self.takes(land, c + IVec3::Y) {
                sinks.push((h, c + IVec3::Y));
            }
        }
        if tops.is_empty() {
            return;
        }
        tops.sort_unstable_by_key(|t| std::cmp::Reverse(t.0));
        sinks.sort_unstable_by_key(|s| s.0);
        let (mut ti, mut si, mut moves) = (0, 0, 0);
        while ti < tops.len() && si < sinks.len() && moves < BALANCE_MOVES {
            let (from, to) = (tops[ti].1, sinks[si].1);
            let (hf, ht) = (from.y * FULL as i32 + self.get(from) as i32, to.y * FULL as i32 + self.get(to) as i32);
            if self.get(from) == 0 || self.get(from + IVec3::Y) > 0 {
                ti += 1;
                continue;
            }
            if self.get(to) >= FULL || !self.takes(land, to) {
                si += 1;
                continue;
            }
            if hf - ht < 2 || from == to {
                break;
            }
            let (a, b) = (self.get(from), self.get(to));
            self.put(from, a - 1, changes);
            self.put(to, b + 1, changes);
            moves += 1;
            // Keep the two lists' heads honest: the source moved down, the
            // sink up; the next pair is found again from the heights.
            if hf - 1 < tops.get(ti + 1).map_or(i32::MIN, |t| t.0) {
                ti += 1;
            }
            if ht + 1 > sinks.get(si + 1).map_or(i32::MAX, |s| s.0) {
                si += 1;
            }
        }
        if moves > 0 || !quiet {
            return;
        }
        // Quiet and balanced. A film (no sample over 1 level) on a ledge, a
        // drop beside it, can't settle into anything: it goes (drawn, it
        // would bulge out over the drop).
        let ledge = |s: &Self, c: IVec3| SIDES.iter().any(|&d| s.takes(land, c + d) && s.get(c + d) == 0 && s.takes(land, c + d - IVec3::Y));
        if body.iter().all(|&c| self.get(c) <= 1) && body.iter().any(|&c| ledge(self, c)) {
            for &c in body {
                self.put(c, 0, changes);
            }
            return;
        }
        // Surfaces 1 over the lowest lose that level.
        let low = tops.iter().map(|t| t.0).min().unwrap();
        let high = tops[0].0;
        if high - low == 1 {
            for &(h, c) in &tops {
                if h == high {
                    let a = self.get(c);
                    self.put(c, a - 1, changes);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ground below `floor(x, z)` (exclusive) in a box of `n`.
    struct Heights<F: Fn(i32, i32) -> i32> {
        n: i32,
        floor: F,
    }

    impl<F: Fn(i32, i32) -> i32> Land for Heights<F> {
        fn inside(&self, c: IVec3) -> bool {
            c.cmpge(IVec3::ZERO).all() && c.cmplt(IVec3::splat(self.n)).all()
        }
        fn solid(&self, c: IVec3) -> bool {
            !self.inside(c) || c.y < (self.floor)(c.x, c.z)
        }
    }

    fn run(water: &mut StillWater, land: &impl Land, ticks: usize) {
        for _ in 0..ticks {
            water.tick(land);
        }
    }

    #[test]
    fn water_is_kept_while_it_settles() {
        // A basin 4 deep, 9 wide.
        let land = Heights { n: 24, floor: |x, z| if (8..17).contains(&x) && (8..17).contains(&z) { 4 } else { 8 } };
        let mut w = StillWater::new();
        let mut ch = Changes::default();
        for _ in 0..20 {
            w.pour(&land, IVec3::new(12, 12, 12), FULL, &mut ch);
            run(&mut w, &land, 3);
        }
        let total = w.total();
        assert_eq!(total, 20 * 8);
        run(&mut w, &land, 400);
        // At most the remainder of an uneven share was taken.
        let after = w.total();
        assert!(after <= total && total - after < 81, "{total} -> {after}");
        // Flat: every surface at one height.
        let tops: HashSet<i32> = w.wet().filter(|(c, _)| w.get(*c + IVec3::Y) == 0).map(|(c, a)| c.y * 8 + a as i32).collect();
        assert_eq!(tops.len(), 1, "{tops:?}");
    }

    #[test]
    fn a_u_tube_levels_out() {
        // Two wells joined at the bottom: x 4..6 and x 14..16, a channel at
        // y 2 between them; ground up to y 12 elsewhere.
        let land = Heights { n: 20, floor: |x, z| if z != 5 { 12 } else if (4..6).contains(&x) || (14..16).contains(&x) { 2 } else { 12 } };
        // The channel: carve y 2 along z = 5 between the wells.
        struct Tube<L: Land>(L);
        impl<L: Land> Land for Tube<L> {
            fn inside(&self, c: IVec3) -> bool {
                self.0.inside(c)
            }
            fn solid(&self, c: IVec3) -> bool {
                if c.z == 5 && c.y == 2 && (4..16).contains(&c.x) {
                    return false;
                }
                self.0.solid(c)
            }
        }
        let land = Tube(land);
        let mut w = StillWater::new();
        let mut ch = Changes::default();
        // Fill the left well only.
        for y in 2..11 {
            for x in 4..6 {
                w.pour(&land, IVec3::new(x, y, 5), FULL, &mut ch);
            }
        }
        run(&mut w, &land, 2000);
        let top = |x0: i32| (2..12).rev().find_map(|y| (w.get(IVec3::new(x0, y, 5)) > 0).then(|| y * 8 + w.get(IVec3::new(x0, y, 5)) as i32));
        let (l, r) = (top(4).unwrap(), top(14).unwrap());
        assert!((l - r).abs() <= 1, "left {l}, right {r}");
    }

    #[test]
    fn a_trickle_from_a_pool_is_a_spring_and_a_breach_drains() {
        // A pool in a crater on a plateau: floor 10 in x,z 5..11, rim at 14
        // round it, the plateau falling away to 2 past x 14.
        let notch = std::cell::Cell::new(false);
        struct Crater<'a>(&'a std::cell::Cell<bool>);
        impl Land for Crater<'_> {
            fn inside(&self, c: IVec3) -> bool {
                c.cmpge(IVec3::ZERO).all() && c.cmplt(IVec3::splat(24)).all()
            }
            fn solid(&self, c: IVec3) -> bool {
                if !self.inside(c) {
                    return true;
                }
                let pool = (5..11).contains(&c.x) && (5..11).contains(&c.z);
                let floor = if pool {
                    10
                } else if c.x >= 14 {
                    2
                } else if self.0.get() && c.z == 7 && c.x >= 11 {
                    // The notch: a channel at the pool's level out to the drop.
                    12
                } else {
                    14
                };
                c.y < floor
            }
        }
        let land = Crater(&notch);
        let mut w = StillWater::new();
        let mut ch = Changes::default();
        for y in 10..13 {
            for z in 5..11 {
                for x in 5..11 {
                    w.pour(&land, IVec3::new(x, y, z), FULL, &mut ch);
                }
            }
        }
        run(&mut w, &land, 50);
        assert_eq!(w.springs().count(), 0, "closed crater");
        // Cut the notch: the pool trickles out of it.
        notch.set(true);
        w.ground_changed(&land, IVec3::new(11, 12, 7), IVec3::new(13, 13, 7), &mut ch);
        run(&mut w, &land, 400);
        assert!(w.springs().count() >= 1, "a notch makes a spring");
        let kept = w.total();
        run(&mut w, &land, 200);
        assert_eq!(w.total(), kept, "a spring's pool doesn't drain");
    }
}
