//! Water outside the window, simulated coarsely ([`FarWater`]).
//!
//! The window simulates its water finely. Outside it, water that moves (it
//! left the window over an edge, was poured out there, or was parked still
//! flowing) runs on here, in columns of [`STEP`] × [`STEP`] samples with one
//! open room each, the surface's: caves outside the window stay as the
//! window left them.
//!
//! - **Sparse.** Only columns that differ from the flood rule are stored. A
//!   column not stored holds what flooding it to the generator's water level
//!   gives, as parked columns do: a lake's water inside its rim, nothing on
//!   dry ground. Only *awake* columns step (those that moved or whose
//!   neighbours did), so the cost follows the water that moves.
//! - **Lakes are simulated.** A lake's columns are stored as soon as water
//!   reaches them: the lake rises, spreads and drains back out through its
//!   outlet.
//! - **The sea and the rivers are held at their level** ([`Ground::Sink`]).
//!   Water reaching them is taken and counted in [`FarWater::absorbed`],
//!   so totals still add up. A river is the generator's: with nothing
//!   feeding its head, a coarse river would just drain away.
//! - **Columns** carry momentum per side (pipe flow) and head equal to their
//!   surface. Films thinner than [`FILM`] on dry ground evaporate (counted
//!   too), or a slope would trickle forever.
//!
//! The window is a wall here except along its border, whose heads the caller
//! passes in: water flowing into it is handed over ([`Tick::to_window`]).

use bevy::{
    platform::collections::{HashMap, HashSet},
    prelude::*,
};

use super::sim::{FULL, SIDES};

/// Coarse column width, in samples: LOD level 2's step, so the ground is
/// the one the far terrain shows.
pub const STEP: i32 = 4;
/// Units of water for one sample of depth over a coarse column.
pub const CELL: u64 = (STEP * STEP) as u64 * FULL as u64;
/// Flux per side per tick for one sample of head difference, in units.
const GAIN: f32 = 0.1 * CELL as f32;
/// How much of last tick's flux a side keeps (momentum).
const CARRY: f32 = 0.3;
/// Water on dry ground below this evaporates.
pub const FILM: u64 = CELL / 64;
/// Columns are drawn only from this deep ([`SHEET_MIN`](super::sim::SHEET_MIN)
/// of a sample over the column).
const SHEET: u64 = (STEP * STEP) as u64 * super::sim::SHEET_MIN as u64;
/// A column this close to its flood water, and still, is put back to the
/// flood rule.
const TOLERANCE: u64 = CELL / 32;
/// A lake column this far below its flood counts as drained: its lake's
/// sheet leaves it out, and it is drawn on its own (half a sample: the
/// step between the two stays small).
pub const DRAWN_DOWN: u64 = CELL / 2;
/// Flux below this counts as still.
const STILL: f32 = (CELL / 256) as f32;
/// Most columns stepped in a tick (about 1 ms, ground lookups included).
/// More awake than this, and a tick steps the next `BUDGET` of them in
/// turn: the water slows, nothing is lost, and the frame keeps its time.
pub const BUDGET: usize = 5000;

/// What the ground of a coarse column is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ground {
    /// Ground at `floor` (world height), flooded up to `level` where that
    /// is above it (a lake), else dry.
    Open { floor: f32, level: f32 },
    /// The sea or a river: held at `level`, taking what flows in.
    Sink { level: f32 },
}

impl Ground {
    /// The water the flood rule gives a column on this ground.
    pub fn flood(self) -> u64 {
        match self {
            Ground::Open { floor, level } => {
                let depth = level - floor;
                if depth * FULL as f32 >= super::sim::MIN_HEAD as f32 { (depth * CELL as f32) as u64 } else { 0 }
            }
            Ground::Sink { .. } => 0,
        }
    }
}

/// One stored coarse column.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FarColumn {
    pub floor: f32,
    /// Units over the floor.
    pub water: u64,
    /// What the flood rule would give it: water above this is what moved
    /// here.
    pub flood: u64,
    /// Outflow per side ([`SIDES`]), units per tick.
    pub flux: [f32; 4],
}

impl FarColumn {
    pub fn head(&self) -> f32 {
        self.floor + self.water as f32 / CELL as f32
    }
}

/// What a tick did beyond the store: water handed to the window, per
/// coarse column of its border.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tick {
    pub to_window: Vec<(IVec2, u64)>,
    /// Columns stepped.
    pub stepped: usize,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct FarWater {
    columns: HashMap<IVec2, FarColumn>,
    awake: HashSet<IVec2>,
    /// Units taken by the sea, rivers and evaporation, less what the flood
    /// rule gave back: with the stored water's excess over flood, what the
    /// far water holds in all.
    pub absorbed: i64,
    /// Where the next over-budget tick starts in the awake columns.
    cursor: usize,
}

/// The coarse column holding world column `c`.
pub fn coarse(c: IVec2) -> IVec2 {
    c.div_euclid(IVec2::splat(STEP))
}

/// The world column at the middle of coarse column `k`.
pub fn centre(k: IVec2) -> IVec2 {
    k * STEP + STEP / 2
}

/// The coarse column over world column `w`, stepped along `side` until its
/// centre is off the window's columns (`lo..hi`). A window isn't a whole
/// number of coarse columns wide (243), so the column just past its +x or
/// +z edge has its centre inside and counts as the window's
/// ([`super::parked::window_covers`]): water put there never steps.
pub fn outside(w: IVec2, side: IVec2, lo: IVec2, hi: IVec2) -> IVec2 {
    let mut k = coarse(w);
    while { let c = centre(k); c.cmpge(lo).all() && c.cmplt(hi).all() } {
        k += side;
    }
    k
}

impl FarWater {
    pub fn is_empty(&self) -> bool {
        self.columns.is_empty()
    }

    pub fn len(&self) -> usize {
        self.columns.len()
    }

    pub fn awake(&self) -> usize {
        self.awake.len()
    }

    pub fn get(&self, k: IVec2) -> Option<&FarColumn> {
        self.columns.get(&k)
    }

    pub fn columns(&self) -> impl Iterator<Item = (IVec2, &FarColumn)> {
        self.columns.iter().map(|(k, c)| (*k, c))
    }

    /// The water that moved here: stored water over its flood, plus what
    /// the sinks took. Conserved by [`tick`](Self::tick) (less what it
    /// hands to the window).
    pub fn excess(&self) -> i64 {
        self.columns.values().map(|c| c.water as i64 - c.flood as i64).sum::<i64>() + self.absorbed
    }

    /// The stored water's excess over flood, without what the sinks took.
    pub fn held(&self) -> i64 {
        self.columns.values().map(|c| c.water as i64 - c.flood as i64).sum()
    }

    /// Adds `units` at coarse column `k` (a sink takes them).
    pub fn add(&mut self, k: IVec2, units: u64, ground: &impl Fn(IVec2) -> Ground) {
        match self.column(k, ground) {
            Some(c) => c.water += units,
            None => self.absorbed += units as i64,
        }
        self.wake(k);
    }

    /// Puts a column back from a save.
    pub fn insert(&mut self, k: IVec2, water: u64, flux: [f32; 4], ground: &impl Fn(IVec2) -> Ground) {
        match self.column(k, ground) {
            Some(c) => {
                c.water = water;
                c.flux = flux;
            }
            // Its ground is a sink now (the generator changed, or saw a
            // river there it didn't): the water joins it, counted.
            None => self.absorbed += water as i64 - ground(k).flood() as i64,
        }
        self.wake(k);
    }

    /// Wakes `k` and its neighbours (the ground there changed, or water
    /// arrived).
    pub fn wake(&mut self, k: IVec2) {
        self.awake.insert(k);
        for s in SIDES {
            self.awake.insert(k + s);
        }
    }

    /// The ground under coarse columns `min..=max` changed: stored columns
    /// there take the new floor (their water kept), and they and their
    /// neighbours wake.
    pub fn ground_changed(&mut self, min: IVec2, max: IVec2, ground: &impl Fn(IVec2) -> Ground) {
        for z in min.y..=max.y {
            for x in min.x..=max.x {
                let k = IVec2::new(x, z);
                if let Some(c) = self.columns.get_mut(&k) {
                    match ground(k) {
                        Ground::Open { floor, level } => {
                            let flood = Ground::Open { floor, level }.flood();
                            c.floor = floor;
                            c.flood = flood;
                        }
                        Ground::Sink { .. } => {
                            let c = self.columns.remove(&k).unwrap();
                            self.absorbed += c.water as i64 - c.flood as i64;
                        }
                    }
                }
                self.wake(k);
            }
        }
    }

    /// Takes every stored column for which `inside` holds (a window now
    /// covers it): their excess over flood, per column (negative where the
    /// flood rule will give the window more than was here: the sinks'
    /// count pays for it).
    pub fn take(&mut self, inside: impl Fn(IVec2) -> bool) -> Vec<(IVec2, u64)> {
        let mut out = Vec::new();
        let keys: Vec<IVec2> = self.columns.keys().copied().filter(|k| inside(*k)).collect();
        for k in keys {
            let c = self.columns.remove(&k).unwrap();
            self.awake.remove(&k);
            let excess = c.water as i64 - c.flood as i64;
            if excess > 0 {
                out.push((k, excess as u64));
            } else {
                self.absorbed += excess;
            }
        }
        out.sort_unstable_by_key(|(k, _)| (k.y, k.x));
        out
    }

    /// Takes in `inbox`: what was added to a stand-in while this ran a
    /// tick elsewhere (on the async pool). Its columns' water over their
    /// flood is added here, its absorbed count joins this one, and what it
    /// woke wakes here.
    pub fn merge(&mut self, inbox: FarWater, ground: &impl Fn(IVec2) -> Ground) {
        self.absorbed += inbox.absorbed;
        for (k, c) in inbox.columns {
            let excess = c.water as i64 - c.flood as i64;
            if excess > 0 {
                self.add(k, excess as u64, ground);
            } else {
                self.absorbed += excess;
                self.wake(k);
            }
        }
        self.awake.extend(inbox.awake);
    }

    /// Column `k`, stored (with its flood water) if it wasn't; `None` for a
    /// sink.
    fn column(&mut self, k: IVec2, ground: &impl Fn(IVec2) -> Ground) -> Option<&mut FarColumn> {
        if let (Some(c), Ground::Sink { .. }) = (self.columns.get(&k), ground(k)) {
            self.absorbed += c.water as i64 - c.flood as i64;
            self.columns.remove(&k);
            return None;
        }
        if !self.columns.contains_key(&k) {
            match ground(k) {
                Ground::Sink { .. } => return None,
                g @ Ground::Open { floor, .. } => {
                    let flood = g.flood();
                    self.columns.insert(k, FarColumn { floor, water: flood, flood, flux: [0.0; 4] });
                }
            }
        }
        self.columns.get_mut(&k)
    }

    /// One tick over the awake columns. `window(k)`: whether coarse column
    /// `k` is the window's; `border`: the window's water head in those of
    /// its columns next to the outside (others are walls).
    pub fn tick(&mut self, ground: &impl Fn(IVec2) -> Ground, window: &impl Fn(IVec2) -> bool, border: &HashMap<IVec2, f32>) -> Tick {
        let mut keys: Vec<IVec2> = self.awake.drain().filter(|k| !window(*k)).collect();
        keys.sort_unstable_by_key(|k| (k.y, k.x));
        if keys.len() > BUDGET {
            let start = self.cursor % keys.len();
            keys.rotate_left(start);
            self.awake.extend(keys.drain(BUDGET..));
            self.cursor = start + BUDGET;
        }
        // Awake but not stored: a flooded column whose neighbour changed.
        // Stored now, so it can flow; put back below if nothing moves.
        keys.retain(|&k| self.column(k, ground).is_some());
        let mut tick = Tick { stepped: keys.len(), ..default() };
        // Heads at the start of the tick, then all moves at once.
        let mut moves: Vec<(IVec2, IVec2, u64)> = Vec::new();
        for &k in &keys {
            let a = self.columns[&k];
            let ha = a.head();
            let mut flux = [0.0f32; 4];
            for (s, side) in SIDES.iter().enumerate() {
                let n = k + *side;
                let target = if window(n) {
                    border.get(&n).copied()
                } else if let Some(b) = self.columns.get(&n) {
                    Some(b.head().max(b.floor))
                } else {
                    Some(match ground(n) {
                        Ground::Sink { level } => level,
                        g @ Ground::Open { floor, .. } => floor + g.flood() as f32 / CELL as f32,
                    })
                };
                let Some(hb) = target else { continue };
                let drop = ha - hb;
                if drop > 0.0 {
                    flux[s] = (CARRY * a.flux[s] + GAIN * drop).max(0.0);
                }
            }
            let total: f32 = flux.iter().sum();
            if total > a.water as f32 {
                let scale = a.water as f32 / total;
                for f in &mut flux {
                    *f *= scale;
                }
            }
            let mut sent = 0;
            for (s, f) in flux.iter_mut().enumerate() {
                let units = (*f as u64).min(a.water - sent);
                *f = units as f32;
                if units > 0 {
                    moves.push((k, k + SIDES[s], units));
                    sent += units;
                }
            }
            self.columns.get_mut(&k).unwrap().flux = flux;
        }
        let mut changed: HashSet<IVec2> = HashSet::new();
        for (from, to, units) in moves {
            self.columns.get_mut(&from).unwrap().water -= units;
            changed.insert(from);
            if window(to) {
                tick.to_window.push((to, units));
                continue;
            }
            match self.column(to, ground) {
                Some(c) => {
                    c.water += units;
                    changed.insert(to);
                }
                None => self.absorbed += units as i64,
            }
        }
        // Settle: films on dry ground evaporate; still columns at their
        // flood go back to the flood rule; anything that moved stays awake
        // with its neighbours.
        for &k in &keys {
            let c = self.columns[&k];
            let still = c.flux.iter().all(|f| *f < STILL);
            if c.flood == 0 && c.water < FILM && still {
                self.absorbed += c.water as i64;
                self.columns.remove(&k);
            } else if still && c.water.abs_diff(c.flood) <= TOLERANCE && !changed.contains(&k) {
                self.absorbed += c.water as i64 - c.flood as i64;
                self.columns.remove(&k);
            }
        }
        for k in changed {
            if self.columns.contains_key(&k) {
                self.wake(k);
            }
        }
        tick.to_window.sort_unstable_by_key(|(k, _)| (k.y, k.x));
        tick
    }

    /// Lake columns holding less than their flood (their lake drained
    /// through a dug rim): the lake's sheet leaves them out.
    pub fn drained(&self) -> impl Iterator<Item = IVec2> + '_ {
        self.columns.iter().filter(|(_, c)| c.water + DRAWN_DOWN < c.flood).map(|(k, _)| *k)
    }

    /// The surface of every column holding water that moved here (over its
    /// flood: a lake's own water is drawn by its sheet), or holding less
    /// than its flood (a drained lake's, whose sheet leaves it out), with its flow:
    /// (coarse column, world surface height, flow in world units a
    /// second at `rate` ticks a second). Sorted.
    pub fn surfaces(&self, rate: f32) -> Vec<(IVec2, f32, Vec2)> {
        let mut out: Vec<_> = self
            .columns
            .iter()
            .filter(|(_, c)| c.water >= SHEET && (c.water > c.flood + TOLERANCE || c.water + DRAWN_DOWN < c.flood))
            .map(|(k, c)| {
                let net = Vec2::new(c.flux[0] - c.flux[1], c.flux[2] - c.flux[3]);
                // Units a tick over a side → speed: volume over the side's
                // cross-section (depth × STEP).
                let depth = (c.water as f32 / CELL as f32).max(0.05);
                let flow = net / (FULL as f32 * depth * STEP as f32) * rate;
                (*k, c.head(), flow.clamp_length_max(6.0))
            })
            .collect();
        out.sort_unstable_by_key(|(k, _, _)| (k.y, k.x));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A slope down +x to the sea at x 40, a lake bowl at x -40..-20 (floor
    /// 10, level 14) with a rim at 16, dry elsewhere.
    fn ground(k: IVec2) -> Ground {
        let x = k.x;
        if x >= 40 {
            Ground::Sink { level: 0.0 }
        } else if (-40..-20).contains(&x) {
            Ground::Open { floor: 10.0, level: 14.0 }
        } else if (-20..-18).contains(&x) {
            Ground::Open { floor: 16.0, level: 0.0 }
        } else {
            Ground::Open { floor: 40.0 - x as f32, level: 0.0 }
        }
    }

    fn no_window(_: IVec2) -> bool {
        false
    }

    fn run(far: &mut FarWater, ticks: usize) {
        let border = HashMap::new();
        for _ in 0..ticks {
            far.tick(&ground, &no_window, &border);
        }
    }

    #[test]
    fn water_on_a_slope_runs_into_the_sea_and_is_counted() {
        let mut far = FarWater::default();
        far.add(IVec2::new(0, 0), 20 * CELL, &ground);
        assert_eq!(far.excess(), (20 * CELL) as i64);
        run(&mut far, 2000);
        assert_eq!(far.excess(), (20 * CELL) as i64, "conserved");
        assert!(far.held() < CELL as i64, "most of it reached the sea: {}", far.held() as f64 / CELL as f64);
        assert!(far.absorbed > 19 * CELL as i64);
    }

    /// More awake columns than [`BUDGET`]: a tick steps that many, the rest
    /// wait their turn, and in the end all of it still reaches the sea.
    #[test]
    fn a_tick_over_budget_steps_in_turn_and_loses_nothing() {
        let mut far = FarWater::default();
        // A strip of ponds on the slope, far more columns than the budget
        // once they spread.
        for z in 0..BUDGET as i32 / 4 {
            far.add(IVec2::new(0, z), CELL, &ground);
        }
        let border = HashMap::new();
        let mut over = 0;
        for _ in 0..4000 {
            let awake = far.awake();
            let tick = far.tick(&ground, &no_window, &border);
            assert!(tick.stepped <= BUDGET);
            if awake > BUDGET {
                over += 1;
            }
        }
        assert!(over > 0, "never over budget");
        assert_eq!(far.excess(), (BUDGET as i64 / 4) * CELL as i64, "conserved");
        assert!(far.held() < CELL as i64 * 4, "it still ran down: {}", far.held() as f64 / CELL as f64);
    }

    /// Water added to a stand-in while a tick ran elsewhere joins the
    /// result: none is lost, it flows on.
    #[test]
    fn an_inbox_merges_into_the_ticked_water() {
        let border = HashMap::new();
        let mut far = FarWater::default();
        far.add(IVec2::new(0, 0), 4 * CELL, &ground);
        // The tick runs on a taken copy; meanwhile water arrives in an inbox,
        // some on the slope, some into the sea, some onto the lake.
        let mut ticked = std::mem::take(&mut far);
        ticked.tick(&ground, &no_window, &border);
        far.add(IVec2::new(0, 0), 2 * CELL, &ground);
        far.add(IVec2::new(50, 0), CELL, &ground);
        far.add(IVec2::new(-30, 0), CELL, &ground);
        let inbox = std::mem::replace(&mut far, ticked);
        far.merge(inbox, &ground);
        assert_eq!(far.excess(), (8 * CELL) as i64, "conserved");
        assert!(far.awake() > 0);
        run(&mut far, 2000);
        assert_eq!(far.excess(), (8 * CELL) as i64);
        assert!(far.held() < 2 * CELL as i64, "it ran on: {}", far.held() as f64 / CELL as f64);
    }

    #[test]
    fn a_lake_rises_spreads_and_keeps_what_its_rim_holds() {
        let mut far = FarWater::default();
        // Into the lake's middle: 1 sample over 20 x 3 columns' worth.
        for z in -1..=1 {
            far.add(IVec2::new(-30, z), 20 * CELL, &ground);
        }
        run(&mut far, 3000);
        assert_eq!(far.excess(), (60 * CELL) as i64);
        // Spread over the lake: the middle isn't a mound any more.
        let mid = far.get(IVec2::new(-30, 0)).map(|c| c.head()).unwrap();
        assert!(mid < 14.0 + 6.0, "spread: {mid}");
        // Nothing got over the rim (floor 16) while the lake stayed below it.
        assert!(far.columns().all(|(k, c)| k.x < -20 || c.water <= c.flood + FILM || k.x >= -20 && k.x < -18));
    }

    #[test]
    fn a_still_lake_is_never_stored_and_a_disturbed_one_goes_back() {
        let mut far = FarWater::default();
        far.wake(IVec2::new(-30, 0));
        run(&mut far, 10);
        assert!(far.is_empty(), "a flooded column at rest isn't kept");
        far.add(IVec2::new(-30, 0), CELL / 8, &ground);
        run(&mut far, 4000);
        assert_eq!(far.excess(), (CELL / 8) as i64);
        assert!(far.len() < 40, "settled back to the flood rule: {} stored", far.len());
    }

    /// A lake with its rim dug through to the sea drains, conserved: its
    /// columns report drained (its sheet leaves them out) and what is left
    /// in them is drawn as far water.
    #[test]
    fn a_lake_drained_through_a_dug_rim_reports_its_columns() {
        // A lake in x -40..-20, |z| < 10 (floor 10, level 14) inside high
        // ground; once dug, a channel at |z| <= 1 through x -45..-41 (floor
        // 8) to the sea beyond.
        fn pit(k: IVec2, dug: bool) -> Ground {
            let (x, z) = (k.x, k.y);
            if (-40..-20).contains(&x) && z.abs() < 10 {
                Ground::Open { floor: 10.0, level: 14.0 }
            } else if dug && z.abs() <= 1 && x <= -46 {
                Ground::Sink { level: 0.0 }
            } else if dug && z.abs() <= 1 && (-45..-40).contains(&x) {
                Ground::Open { floor: 8.0, level: 0.0 }
            } else {
                Ground::Open { floor: 30.0, level: 0.0 }
            }
        }
        let (before, after) = (|k| pit(k, false), |k| pit(k, true));
        let mut far = FarWater::default();
        far.wake(IVec2::new(-30, 0));
        let border = HashMap::new();
        for _ in 0..20 {
            far.tick(&before, &no_window, &border);
        }
        assert!(far.is_empty() && far.drained().next().is_none(), "a still lake isn't stored");
        far.ground_changed(IVec2::new(-45, -1), IVec2::new(-41, 1), &after);
        for _ in 0..6000 {
            far.tick(&after, &no_window, &border);
        }
        assert_eq!(far.excess(), 0, "what left the lake reached the sea");
        let lake = 20 * 19;
        let drained: Vec<IVec2> = far.drained().collect();
        assert!(drained.len() > lake * 9 / 10, "{} of {lake} lake columns drained", drained.len());
        assert!(drained.iter().all(|k| matches!(after(*k), Ground::Open { level: 14.0, .. })));
        assert!(far.absorbed > (lake as i64 * 3 * CELL as i64), "most of it went to the sea: {}", far.absorbed as f64 / CELL as f64);
        // Whatever is left in a drained column is drawn, below the level.
        assert!(far.surfaces(5.0).iter().all(|(k, h, _)| drained.contains(k) && *h < 14.0 || !drained.contains(k)));
    }

    #[test]
    fn water_reaching_the_window_is_handed_over() {
        let mut far = FarWater::default();
        // The window is x >= 10; its border at x 10 is low (head 5).
        let window = |k: IVec2| k.x >= 10;
        let border: HashMap<IVec2, f32> = (-2..=2).map(|z| (IVec2::new(10, z), 5.0)).collect();
        far.add(IVec2::new(5, 0), 10 * CELL, &ground);
        let mut given = 0u64;
        for _ in 0..2000 {
            given += far.tick(&ground, &window, &border).to_window.iter().map(|(_, u)| u).sum::<u64>();
        }
        assert_eq!(far.excess() + given as i64, (10 * CELL) as i64, "conserved with what the window got");
        assert!(given > 9 * CELL, "most of it went downhill into the window: {}", given as f64 / CELL as f64);
    }

    #[test]
    fn taking_columns_for_a_window_returns_their_excess() {
        let mut far = FarWater::default();
        far.add(IVec2::new(-30, 0), 3 * CELL, &ground);
        far.add(IVec2::new(0, 0), 2 * CELL, &ground);
        let taken = far.take(|k| k.x < -20);
        assert_eq!(taken, vec![(IVec2::new(-30, 0), 3 * CELL)]);
        assert_eq!(far.excess(), (2 * CELL) as i64);
    }
}
