//! Rivers (`docs/volume-water.md`): infinite water from springs, by
//! Minecraft's rules ([`WaterSim`], window-local), on the ground with still
//! water counted as ground. A river reaching still water ends there.
//!
//! Each river sample keeps its **parent**, the sample feeding it, so
//! rivers are trees rooted at springs: a fall's parent is above it,
//! flowing water's a side neighbour a level higher that spreads to it, a
//! source's the pool sample it trickles from. Trees are grown from the
//! springs biggest first, so where two rivers meet the bigger spring's
//! takes the joined part. A sample's flow points away from its parent.

use bevy::{
    math::{IVec3, UVec3, Vec3},
    platform::collections::{HashMap, HashSet},
};

use super::{
    sim::{Ground, Water, WaterSim},
    still::{Changes, Land, Spring, StillWater, FULL},
};

/// One tick of all the water: still water (with `changes` already made to
/// it this tick, pouring and draining), then the springs, then the rivers;
/// a river reaching a puddle takes it in. `placed`: springs besides the
/// still water's own (examples). The samples whose drawing may have
/// changed, and whether the rivers changed.
pub fn step<L: Land>(still: &mut StillWater, rivers: &mut Rivers, land: &L, placed: &[Spring], mut changes: Changes) -> (Vec<IVec3>, bool) {
    let t = still.tick(land);
    changes.cells.extend(t.cells);
    changes.wetness.extend(t.wetness);
    changes.springs |= t.springs;
    let mut redraw = std::mem::take(&mut changes.cells);
    rivers.still_changed(&changes.wetness);
    let mut rivers_changed = !changes.wetness.is_empty();
    if changes.springs {
        let outlets = rivers.set_springs(land, still, placed.iter().chain(still.springs()));
        rivers_changed |= !outlets.is_empty();
        redraw.extend(outlets);
    }
    let moved = rivers.tick(land, still);
    rivers_changed |= !moved.is_empty();
    let mut absorbed = Changes::default();
    for &m in &moved {
        if !rivers.get(m).is_wet() {
            continue;
        }
        for d in [IVec3::NEG_Y, IVec3::X, IVec3::NEG_X, IVec3::Z, IVec3::NEG_Z] {
            still.absorb_puddle(m + d, &mut absorbed);
        }
    }
    redraw.extend(moved);
    if !absorbed.cells.is_empty() {
        rivers.still_changed(&absorbed.wetness);
        redraw.extend(absorbed.cells);
    }
    (redraw, rivers_changed)
}

/// The ground rivers run on: the land, with still water as ground.
pub struct RiverGround<'a, L: Land> {
    pub land: &'a L,
    pub still: &'a StillWater,
    pub origin: IVec3,
    pub extent: UVec3,
}

impl<L: Land> RiverGround<'_, L> {
    fn world(&self, x: u32, y: u32, z: u32) -> IVec3 {
        self.origin + IVec3::new(x as i32, y as i32, z as i32)
    }
}

impl<L: Land> Ground for RiverGround<'_, L> {
    fn extent(&self) -> UVec3 {
        self.extent
    }
    fn density(&self, x: u32, y: u32, z: u32) -> u8 {
        let c = self.world(x, y, z);
        if self.land.solid(c) || self.still.get(c) > 0 { 255 } else { 0 }
    }
    fn absorbs(&self, x: u32, y: u32, z: u32) -> bool {
        self.still.get(self.world(x, y, z)) > 0
    }
}

pub struct Rivers {
    sim: WaterSim,
    /// World sample of the sim's sample 0.
    origin: IVec3,
    /// The springs feeding it, by outlet (world).
    springs: HashMap<IVec3, Spring>,
    /// Per river sample (world): its parent, and the strength of the
    /// spring whose tree it is in.
    parent: HashMap<IVec3, (IVec3, u32)>,
    /// Still water came or went here (world) since the last flush.
    pending: HashSet<IVec3>,
    ticks: u32,
}

/// Ticks between taking still water's comings and goings in: a film
/// sample flickering wet and dry is looked at once.
const FLUSH_EVERY: u32 = 4;

impl Rivers {
    /// No rivers over `extent` samples from world sample `origin`; rivers
    /// run `spread` samples over flat ground (7: levels 8 down to 1).
    pub fn new(extent: UVec3, origin: IVec3, spread: u8) -> Self {
        Rivers { sim: WaterSim::new(extent, spread), origin, springs: HashMap::default(), parent: HashMap::default(), pending: HashSet::default(), ticks: 0 }
    }

    pub fn origin(&self) -> IVec3 {
        self.origin
    }

    fn ground<'a, L: Land>(&self, land: &'a L, still: &'a StillWater) -> RiverGround<'a, L> {
        RiverGround { land, still, origin: self.origin, extent: self.sim.cells() }
    }

    /// The river's level at world sample `c`, in still water's levels
    /// (falls and sources full).
    pub fn level(&self, c: IVec3) -> u8 {
        let w = self.sim.get(c - self.origin);
        let full = self.sim.full() as u32;
        (w.level(self.sim.full()) as u32 * FULL as u32).div_ceil(full) as u8
    }

    pub fn get(&self, c: IVec3) -> Water {
        self.sim.get(c - self.origin)
    }

    /// Every river sample (world) and its state.
    pub fn wet(&self) -> impl Iterator<Item = (IVec3, Water)> + '_ {
        self.sim.wet().map(|(c, w)| (c + self.origin, w))
    }

    pub fn memory(&self) -> usize {
        self.sim.memory() + self.parent.len() * 32
    }

    /// Takes the springs as they are now; the outlets that came or went.
    pub fn set_springs<'a, L: Land>(&mut self, land: &L, still: &StillWater, springs: impl Iterator<Item = &'a Spring>) -> Vec<IVec3> {
        let new: HashMap<IVec3, Spring> = springs.map(|s| (s.outlet, *s)).collect();
        let mut changed = Vec::new();
        let gone: Vec<IVec3> = self.springs.keys().filter(|o| !new.contains_key(*o)).copied().collect();
        for o in gone {
            self.springs.remove(&o);
            self.sim.remove_source(o - self.origin);
            changed.push(o);
        }
        let ground = RiverGround { land, still, origin: self.origin, extent: self.sim.cells() };
        for (o, s) in new {
            if self.springs.insert(o, s).is_none() {
                self.sim.add_source(&ground, o - self.origin);
                changed.push(o);
            }
        }
        changed
    }

    /// The ground (or still water) changed in world samples `min..=max`.
    pub fn ground_changed<L: Land>(&mut self, land: &L, still: &StillWater, min: IVec3, max: IVec3) {
        let ground = RiverGround { land, still, origin: self.origin, extent: self.sim.cells() };
        self.sim.ground_changed(&ground, min - self.origin, max - self.origin);
    }

    /// Still water came or went at world samples `cells`: it is ground to
    /// rivers, taken in every few ticks (only near river water: elsewhere
    /// it is read when a river gets there).
    pub fn still_changed(&mut self, cells: &[IVec3]) {
        self.pending.extend(cells.iter().copied());
    }

    fn flush<L: Land>(&mut self, land: &L, still: &StillWater) {
        let o = self.origin;
        let cells: Vec<IVec3> = self.pending.drain().filter(|&c| self.sim.near_water(c - o)).collect();
        if cells.is_empty() {
            return;
        }
        let (mut lo, mut hi) = (IVec3::MAX, IVec3::MIN);
        for &c in &cells {
            lo = lo.min(c);
            hi = hi.max(c);
        }
        if (hi - lo + 1).element_product() as usize <= 64 * cells.len() {
            self.ground_changed(land, still, lo - 1, hi + 1);
        } else {
            for &c in &cells {
                self.ground_changed(land, still, c - 1, c + 1);
            }
        }
    }

    pub fn busy(&self) -> bool {
        self.sim.active_count() > 0 || !self.pending.is_empty()
    }

    /// Ticks until nothing moves, at most `max` ticks; how many it took.
    pub fn settle<L: Land>(&mut self, land: &L, still: &StillWater, max: usize) -> usize {
        let ground = RiverGround { land, still, origin: self.origin, extent: self.sim.cells() };
        self.sim.settle(&ground, max)
    }

    /// One step; the world samples that changed.
    pub fn tick<L: Land>(&mut self, land: &L, still: &StillWater) -> Vec<IVec3> {
        self.ticks += 1;
        if self.ticks % FLUSH_EVERY == 0 || self.sim.active_count() == 0 {
            self.flush(land, still);
        }
        let ground = RiverGround { land, still, origin: self.origin, extent: self.sim.cells() };
        let o = self.origin;
        self.sim.tick(&ground).into_iter().map(|c| c + o).collect()
    }

    /// Grows the trees again from the springs, biggest first.
    pub fn grow_trees<L: Land>(&mut self, land: &L, still: &StillWater) {
        self.parent.clear();
        let mut order: Vec<Spring> = self.springs.values().copied().collect();
        order.sort_unstable_by_key(|s| (std::cmp::Reverse(s.strength), s.outlet.x, s.outlet.y, s.outlet.z));
        let ground = RiverGround { land, still, origin: self.origin, extent: self.sim.cells() };
        let o = self.origin;
        const STEPS: [IVec3; 5] = [IVec3::NEG_Y, IVec3::X, IVec3::NEG_X, IVec3::Z, IVec3::NEG_Z];
        for s in order {
            if self.parent.contains_key(&s.outlet) || self.sim.get(s.outlet - o) != Water::Source {
                continue;
            }
            self.parent.insert(s.outlet, (s.from, s.strength));
            let mut queue = vec![s.outlet];
            while let Some(p) = queue.pop() {
                for d in STEPS {
                    let c = p + d;
                    if !self.parent.contains_key(&c) && self.sim.feeds(&ground, p - o, c - o) {
                        self.parent.insert(c, (p, s.strength));
                        queue.push(c);
                    }
                }
            }
        }
    }

    /// The sample feeding river sample `c`, and its spring's strength.
    pub fn parent(&self, c: IVec3) -> Option<(IVec3, u32)> {
        self.parent.get(&c).copied()
    }

    /// Which way the river at `c` runs: away from its parent (unit, or
    /// zero where there is no river).
    pub fn flow<L: Land>(&self, land: &L, still: &StillWater, c: IVec3) -> Vec3 {
        match self.parent.get(&c) {
            Some(&(p, _)) => (c - p).as_vec3().normalize_or_zero(),
            None => self.sim.flow(&self.ground(land, still), c - self.origin),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::voxel_terrain::water::still::Changes;

    struct Steps;
    impl Land for Steps {
        fn inside(&self, c: IVec3) -> bool {
            c.cmpge(IVec3::ZERO).all() && c.cmplt(IVec3::splat(32)).all()
        }
        // A shelf at 20 for x < 10, then ground at 4; a basin at x 20..26
        // down to 1.
        fn solid(&self, c: IVec3) -> bool {
            if !self.inside(c) {
                return true;
            }
            let floor = if c.x < 10 { 20 } else if (20..26).contains(&c.x) && (12..20).contains(&c.z) { 1 } else { 4 };
            c.y < floor
        }
    }

    #[test]
    fn a_river_runs_down_ends_at_still_water_and_keeps_its_parents() {
        let land = Steps;
        let mut still = StillWater::new();
        let mut ch = Changes::default();
        // A pool in the basin, up to y 3.
        for y in 1..4 {
            for z in 12..20 {
                for x in 20..26 {
                    still.pour(&land, IVec3::new(x, y, z), FULL, &mut ch);
                }
            }
        }
        let mut rivers = Rivers::new(UVec3::splat(32), IVec3::ZERO, 7);
        // A spring at the shelf's lip.
        let spring = Spring { outlet: IVec3::new(10, 20, 16), from: IVec3::new(9, 20, 16), strength: 100 };
        rivers.set_springs(&land, &still, [spring].iter());
        for _ in 0..200 {
            rivers.tick(&land, &still);
        }
        rivers.grow_trees(&land, &still);
        // It fell from the lip: the samples under it are a fall, each fed
        // from above.
        assert_eq!(rivers.get(IVec3::new(10, 10, 16)), Water::Falling);
        assert_eq!(rivers.parent(IVec3::new(10, 10, 16)).map(|p| p.0), Some(IVec3::new(10, 11, 16)));
        // Never inside the pool, and it doesn't spread over its surface.
        for (c, _) in rivers.wet() {
            assert_eq!(still.get(c), 0, "{c}");
            if still.get(c - IVec3::Y) > 0 {
                assert!(rivers.get(c) != Water::None);
                for d in [IVec3::X, IVec3::NEG_X, IVec3::Z, IVec3::NEG_Z] {
                    assert!(!rivers.get(c + d).is_wet() || still.get(c + d - IVec3::Y) == 0, "spread over the pool at {c}");
                }
            }
        }
        // Every river sample has a parent: one tree from the spring.
        let orphans = rivers.wet().filter(|(c, _)| rivers.parent(*c).is_none()).count();
        assert_eq!(orphans, 0);
        // Its flow runs away from its parent: down at the fall.
        assert_eq!(rivers.flow(&land, &still, IVec3::new(10, 10, 16)), Vec3::NEG_Y);
    }
}
