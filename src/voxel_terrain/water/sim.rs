//! Water by Minecraft's rules, on the terrain's samples.
//!
//! Water lives at **empty** samples (density ≤ ISO) of the terrain lattice
//! and moves only between face neighbours (6-connected): exactly how the
//! marching-cubes mesh joins empty space (its table keeps empty corners
//! apart), so water never crosses a seal the terrain draws closed
//! (`docs/moving-water.md` R1, R2). A wet sample is one of:
//!
//! - **source**: placed (pouring, a spring). It never moves and never runs
//!   out. Two sources never make a third (no infinite water).
//! - **falling**: under any water, at an empty sample. Full.
//! - **flowing**: beside water that can't fall (the sample below it is
//!   solid, or a source), one level lower than it. A source, a landing
//!   fall, is [`WaterSim::full`]; the level drops by one per sample, so
//!   water runs [`WaterSim::spread`] samples over flat ground.
//!
//! Like Minecraft, water spreads only toward the nearest drop within
//! [`SEEK`] cells where there is one, so a spill runs off as a stream
//! instead of spreading out evenly. Water is not conserved: flowing and
//! falling water is a function of the sources and the ground, and it
//! recedes when its source goes.
//!
//! Each [`tick`](WaterSim::tick) recomputes the samples near the last
//! changes from the state before it (Jacobi), so water advances one sample a
//! tick and the result doesn't depend on the order cells are visited.

use bevy::{
    math::{IVec3, UVec3, Vec3},
    platform::collections::{HashMap, HashSet},
};

use crate::voxel_terrain::{
    isosurface::{VoxelBuffer, ISO},
    world::terrain::Terrain,
};

/// How far (in cells) flowing water looks for a drop to run toward.
pub const SEEK: u32 = 4;

/// What water a cell holds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Water {
    #[default]
    None,
    /// Placed: settled, full.
    Source,
    /// Under water above: full.
    Falling,
    /// Spread sideways, at a level `1..full`.
    Flowing(u8),
}

impl Water {
    /// Its level: 0 for none, `full` for a source or a fall.
    pub fn level(self, full: u8) -> u8 {
        match self {
            Water::None => 0,
            Water::Source | Water::Falling => full,
            Water::Flowing(l) => l,
        }
    }

    pub fn is_wet(self) -> bool {
        self != Water::None
    }

    fn pack(self) -> u8 {
        match self {
            Water::None => 0,
            Water::Source => 0xF0,
            Water::Falling => 0xE0,
            Water::Flowing(l) => l,
        }
    }

    fn unpack(b: u8) -> Water {
        match b {
            0 => Water::None,
            0xF0 => Water::Source,
            0xE0 => Water::Falling,
            l => Water::Flowing(l),
        }
    }
}

/// The ground water lies on: solid samples, in the sim's coordinates
/// (sample `x` is cell `x`'s low corner).
pub trait Ground {
    /// Samples per axis.
    fn extent(&self) -> UVec3;
    fn density(&self, x: u32, y: u32, z: u32) -> u8;
    fn solid(&self, x: u32, y: u32, z: u32) -> bool {
        self.density(x, y, z) > ISO
    }
    /// Water over this sample neither falls nor spreads: it ends there (a
    /// river reaching still water, `docs/volume-water.md`).
    fn absorbs(&self, _x: u32, _y: u32, _z: u32) -> bool {
        false
    }
}

impl Ground for VoxelBuffer {
    fn extent(&self) -> UVec3 {
        UVec3::splat(self.size() as u32)
    }
    fn density(&self, x: u32, y: u32, z: u32) -> u8 {
        self.get(x as usize, y as usize, z as usize).density()
    }
}

impl Ground for Terrain {
    fn extent(&self) -> UVec3 {
        let [x, y, z] = self.dims();
        UVec3::new(x as u32, y as u32, z as u32)
    }
    fn density(&self, x: u32, y: u32, z: u32) -> u8 {
        self.get(x as usize, y as usize, z as usize).density()
    }
}

/// Bricks of 16³ cells, one byte each, allocated where water is.
const BRICK: i32 = 16;

const SIDES: [IVec3; 4] = [IVec3::X, IVec3::NEG_X, IVec3::Z, IVec3::NEG_Z];

/// The water of a box of cells.
#[derive(Clone, Debug)]
pub struct WaterSim {
    cells: UVec3,
    /// The level of a source or fall; flowing water is `1..full`.
    full: u8,
    bricks: HashMap<IVec3, Box<[u8; (BRICK * BRICK * BRICK) as usize]>>,
    /// Cells to recompute next tick.
    active: HashSet<IVec3>,
    /// Per cell that spreads: the sides it spreads to (bits by [`SIDES`]),
    /// from the ground alone.
    dirs: HashMap<IVec3, u8>,
}

impl WaterSim {
    /// No water, over ground of `samples` samples per axis; water runs
    /// `spread` samples from its source.
    pub fn new(samples: UVec3, spread: u8) -> Self {
        assert!((1..=15).contains(&spread));
        WaterSim {
            cells: samples,
            full: spread + 1,
            bricks: HashMap::default(),
            active: HashSet::default(),
            dirs: HashMap::default(),
        }
    }

    /// Samples per axis (water lives on samples).
    pub fn cells(&self) -> UVec3 {
        self.cells
    }

    /// The level of sources and falls.
    pub fn full(&self) -> u8 {
        self.full
    }

    /// How many cells flowing water runs from a source.
    pub fn spread(&self) -> u8 {
        self.full - 1
    }

    fn inside(&self, c: IVec3) -> bool {
        c.cmpge(IVec3::ZERO).all() && c.cmplt(self.cells.as_ivec3()).all()
    }

    pub fn get(&self, c: IVec3) -> Water {
        if !self.inside(c) {
            return Water::None;
        }
        let (b, i) = (c.div_euclid(IVec3::splat(BRICK)), c.rem_euclid(IVec3::splat(BRICK)));
        self.bricks.get(&b).map_or(Water::None, |brick| Water::unpack(brick[(i.x + BRICK * (i.y + BRICK * i.z)) as usize]))
    }

    fn set(&mut self, c: IVec3, w: Water) {
        let (b, i) = (c.div_euclid(IVec3::splat(BRICK)), c.rem_euclid(IVec3::splat(BRICK)));
        let i = (i.x + BRICK * (i.y + BRICK * i.z)) as usize;
        if w == Water::None {
            if let Some(brick) = self.bricks.get_mut(&b) {
                brick[i] = 0;
                if brick.iter().all(|&v| v == 0) {
                    self.bricks.remove(&b);
                }
            }
        } else {
            self.bricks.entry(b).or_insert_with(|| Box::new([0; (BRICK * BRICK * BRICK) as usize]))[i] = w.pack();
        }
    }

    /// Whether sample `c` can hold water: inside, and empty.
    pub fn open(&self, ground: &impl Ground, c: IVec3) -> bool {
        self.inside(c) && !ground.solid(c.x as u32, c.y as u32, c.z as u32)
    }

    /// Places a source in cell `c` (if it can hold water).
    pub fn add_source(&mut self, ground: &impl Ground, c: IVec3) -> bool {
        if !self.open(ground, c) || self.get(c) == Water::Source {
            return false;
        }
        self.set(c, Water::Source);
        self.wake(c);
        true
    }

    /// Puts water state `w` at sample `c` as it is, without ticking (for
    /// previews and tests: a picture of water mid-flow).
    pub fn place(&mut self, c: IVec3, w: Water) {
        if self.inside(c) {
            self.set(c, w);
        }
    }

    /// Takes the source out of cell `c`: its water recedes.
    pub fn remove_source(&mut self, c: IVec3) -> bool {
        if self.get(c) != Water::Source {
            return false;
        }
        self.set(c, Water::None);
        self.wake(c);
        true
    }

    /// The ground changed in cells `min..=max`: water in cells that closed
    /// goes (sources too), and the water around recomputes.
    pub fn ground_changed(&mut self, ground: &impl Ground, min: IVec3, max: IVec3) {
        let reach = IVec3::new(SEEK as i32 + 1, 1, SEEK as i32 + 1);
        let (lo, hi) = (min - reach, max + reach);
        if ((hi - lo + 1).element_product() as usize) < self.dirs.len() {
            for z in lo.z..=hi.z {
                for y in lo.y..=hi.y {
                    for x in lo.x..=hi.x {
                        self.dirs.remove(&IVec3::new(x, y, z));
                    }
                }
            }
        } else {
            self.dirs.retain(|c, _| c.cmplt(lo).any() || c.cmpgt(hi).any());
        }
        for z in min.z - 1..=max.z + 1 {
            for y in min.y - 1..=max.y + 1 {
                for x in min.x - 1..=max.x + 1 {
                    let c = IVec3::new(x, y, z);
                    if self.get(c).is_wet() && !self.open(ground, c) {
                        self.set(c, Water::None);
                    }
                    if self.inside(c) {
                        self.active.insert(c);
                    }
                }
            }
        }
        // Spread directions changed within SEEK: so may the levels there.
        for z in min.z - reach.z..=max.z + reach.z {
            for y in min.y - 1..=max.y + 1 {
                for x in min.x - reach.x..=max.x + reach.x {
                    let c = IVec3::new(x, y, z);
                    if self.get(c).is_wet() {
                        self.wake(c);
                    }
                }
            }
        }
    }

    fn wake(&mut self, c: IVec3) {
        for d in [IVec3::ZERO, IVec3::X, IVec3::NEG_X, IVec3::Y, IVec3::NEG_Y, IVec3::Z, IVec3::NEG_Z] {
            if self.inside(c + d) {
                self.active.insert(c + d);
            }
        }
    }

    /// Cells waiting to be recomputed.
    pub fn active_count(&self) -> usize {
        self.active.len()
    }

    /// Whether water in `c` spreads sideways: it can't fall (the cell below
    /// is closed, or holds a source).
    fn spreads(&self, ground: &impl Ground, c: IVec3) -> bool {
        let below = c - IVec3::Y;
        if self.inside(below) && ground.absorbs(below.x as u32, below.y as u32, below.z as u32) {
            return false;
        }
        !self.open(ground, below) || self.get(below) == Water::Source
    }

    /// Whether water at `p` feeds water at its neighbour `c`: falls into it
    /// (`c` below), or spreads to it one level down.
    pub fn feeds(&mut self, ground: &impl Ground, p: IVec3, c: IVec3) -> bool {
        let (wp, wc) = (self.get(p), self.get(c));
        if !wp.is_wet() || !wc.is_wet() || wc == Water::Source {
            return false;
        }
        if c == p - IVec3::Y {
            return true;
        }
        let Some(k) = SIDES.iter().position(|&d| p + d == c) else { return false };
        self.spreads(ground, p) && self.spread_dirs(ground, p) & (1 << k) != 0 && wc.level(self.full) + 1 == wp.level(self.full)
    }

    /// The sides water in `c` spreads to: open neighbours, only those
    /// nearest a drop if one is within [`SEEK`].
    fn spread_dirs(&mut self, ground: &impl Ground, c: IVec3) -> u8 {
        if let Some(&d) = self.dirs.get(&c) {
            return d;
        }
        let mut best = u32::MAX;
        let mut mask = 0u8;
        let mut open_mask = 0u8;
        for (k, &d) in SIDES.iter().enumerate() {
            let n = c + d;
            if !self.open(ground, n) {
                continue;
            }
            open_mask |= 1 << k;
            let dist = self.drop_distance(ground, n, c);
            if dist < best {
                (best, mask) = (dist, 1 << k);
            } else if dist == best && dist != u32::MAX {
                mask |= 1 << k;
            }
        }
        let dirs = if best == u32::MAX { open_mask } else { mask };
        self.dirs.insert(c, dirs);
        dirs
    }

    /// Steps from `start` (beside `from`) to the nearest cell water would
    /// fall from, over open cells at this height, up to [`SEEK`];
    /// `u32::MAX` if none.
    fn drop_distance(&self, ground: &impl Ground, start: IVec3, from: IVec3) -> u32 {
        let mut frontier = vec![start];
        let mut seen: HashSet<IVec3> = HashSet::from_iter([from, start]);
        for depth in 0..SEEK {
            let mut next = Vec::new();
            for &m in &frontier {
                if self.open(ground, m - IVec3::Y) {
                    return depth;
                }
                for d in SIDES {
                    let n = m + d;
                    if seen.insert(n) && self.open(ground, n) {
                        next.push(n);
                    }
                }
            }
            frontier = next;
        }
        u32::MAX
    }

    /// What cell `c` should hold, from its neighbours now.
    fn rule(&mut self, ground: &impl Ground, c: IVec3) -> Water {
        if !self.open(ground, c) {
            return Water::None;
        }
        let here = self.get(c);
        if here == Water::Source {
            return here;
        }
        if self.get(c + IVec3::Y).is_wet() {
            return Water::Falling;
        }
        let mut best = 0u8;
        for (k, &d) in SIDES.iter().enumerate() {
            let n = c - d;
            let w = self.get(n);
            if !w.is_wet() || !self.spreads(ground, n) {
                continue;
            }
            // Side k of n leads here.
            if self.spread_dirs(ground, n) & (1 << k) != 0 {
                best = best.max(w.level(self.full).saturating_sub(1));
            }
        }
        if best == 0 { Water::None } else { Water::Flowing(best) }
    }

    /// One step: every cell near the last changes recomputed from the
    /// state before. Returns the cells that changed.
    pub fn tick(&mut self, ground: &impl Ground) -> Vec<IVec3> {
        let mut todo: Vec<IVec3> = self.active.drain().collect();
        todo.sort_unstable_by_key(|c| (c.y, c.z, c.x));
        let mut changes = Vec::new();
        for c in todo {
            let w = self.rule(ground, c);
            if w != self.get(c) {
                changes.push((c, w));
            }
        }
        for &(c, w) in &changes {
            self.set(c, w);
        }
        for &(c, _) in &changes {
            self.wake(c);
            // A cell's spreading depends on the cell below it (a source
            // there): the cells beside the one above may change.
            self.wake(c + IVec3::Y);
        }
        changes.into_iter().map(|(c, _)| c).collect()
    }

    /// Ticks until nothing changes, at most `max` times; how many it took.
    pub fn settle(&mut self, ground: &impl Ground, max: usize) -> usize {
        for n in 0..max {
            if self.active.is_empty() {
                return n;
            }
            self.tick(ground);
        }
        max
    }

    /// Every wet cell.
    pub fn wet(&self) -> impl Iterator<Item = (IVec3, Water)> + '_ {
        self.bricks.iter().flat_map(|(b, brick)| {
            brick.iter().enumerate().filter(|(_, v)| **v != 0).map(move |(i, v)| {
                let i = i as i32;
                (*b * BRICK + IVec3::new(i % BRICK, i / BRICK % BRICK, i / (BRICK * BRICK)), Water::unpack(*v))
            })
        })
    }

    /// Whether any water may be within `SEEK + 2` cells of `c` (sideways;
    /// 2 up and down): its bricks there hold some.
    pub fn near_water(&self, c: IVec3) -> bool {
        let r = IVec3::new(SEEK as i32 + 2, 2, SEEK as i32 + 2);
        let (lo, hi) = ((c - r).div_euclid(IVec3::splat(BRICK)), (c + r).div_euclid(IVec3::splat(BRICK)));
        for z in lo.z..=hi.z {
            for y in lo.y..=hi.y {
                for x in lo.x..=hi.x {
                    if self.bricks.contains_key(&IVec3::new(x, y, z)) {
                        return true;
                    }
                }
            }
        }
        false
    }

    /// Bytes the water takes (bricks and caches).
    pub fn memory(&self) -> usize {
        self.bricks.len() * (BRICK * BRICK * BRICK) as usize + self.dirs.len() * 16 + self.active.len() * 12
    }

    /// The height of cell `c`'s water surface (cell-local y in `0..1`):
    /// sources and falls `FILL`, flowing water lower by level.
    pub fn fill(&self, w: Water) -> f32 {
        FILL * w.level(self.full) as f32 / self.full as f32
    }

    /// Where water in side neighbours would push water in `c` (for the
    /// texture's flow): toward lower levels and drops.
    pub fn flow(&self, ground: &impl Ground, c: IVec3) -> Vec3 {
        let w = self.get(c);
        if !w.is_wet() || w == Water::Source && self.spreads(ground, c) && SIDES.iter().all(|&d| self.get(c + d).level(self.full) >= self.full) {
            return Vec3::ZERO;
        }
        if w == Water::Falling {
            return Vec3::NEG_Y;
        }
        let level = w.level(self.full) as f32;
        let mut f = Vec3::ZERO;
        for d in SIDES {
            let n = c + d;
            if !self.open(ground, n) {
                continue;
            }
            let other = self.get(n);
            let l = if other.is_wet() { other.level(self.full) as f32 } else if self.open(ground, n - IVec3::Y) { -1.0 } else { continue };
            f += d.as_vec3() * (level - l);
        }
        f.normalize_or_zero()
    }
}

/// The surface of full water (a source, a fall), as a share of the cell:
/// below the top, as Minecraft's 8/9, so water over water steps.
pub const FILL: f32 = 0.9;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::voxel_terrain::isosurface::{density_from_distance, Material, Sample};

    /// A buffer of `n` samples with ground up to height `h(x, z)`.
    fn ground(n: usize, h: impl Fn(usize, usize) -> f32) -> VoxelBuffer {
        VoxelBuffer::from_fn(n, |x, y, z| Sample::new(density_from_distance(h(x, z) - y as f32), Material::Stone))
    }

    fn levels_at_y(sim: &WaterSim, y: i32) -> HashMap<(i32, i32), Water> {
        sim.wet().filter(|(c, _)| c.y == y).map(|(c, w)| ((c.x, c.z), w)).collect()
    }

    /// On flat ground a source spreads `spread` cells, a level less per
    /// cell, in a diamond (no drop anywhere near, so every way).
    #[test]
    fn a_source_spreads_its_reach_on_flat_ground() {
        let g = ground(32, |_, _| 3.5);
        let mut sim = WaterSim::new(g.extent(), 7);
        let s = IVec3::new(15, 4, 15);
        assert!(sim.add_source(&g, s));
        let ticks = sim.settle(&g, 100);
        assert!(ticks < 20, "{ticks} ticks");
        let at = levels_at_y(&sim, 4);
        for ((x, z), w) in &at {
            let d = (x - 15).abs() + (z - 15).abs();
            let want = if d == 0 { Water::Source } else { Water::Flowing(8 - d as u8) };
            assert_eq!(*w, want, "at {x},{z}");
        }
        // 1 + 4·(1+…+7) samples.
        assert_eq!(at.len(), 1 + 4 * 28);
        assert_eq!(sim.wet().count(), at.len(), "water off the floor");
    }

    /// Beside a pit, the water runs only toward it, then falls in, lands
    /// full and spreads on the pit's floor.
    #[test]
    fn water_runs_to_the_nearest_drop_and_falls() {
        // Floor at 6.5 (empty from y 7), a pit from x 14 down to 1.5.
        let g = ground(24, |x, _| if (14..18).contains(&x) { 1.5 } else { 6.5 });
        let mut sim = WaterSim::new(g.extent(), 7);
        let s = IVec3::new(11, 7, 11);
        sim.add_source(&g, s);
        sim.settle(&g, 200);
        let top = levels_at_y(&sim, 7);
        // Toward the pit only: nothing west of the source.
        assert!(top.keys().all(|&(x, _)| x >= 11), "{:?}", top.keys().filter(|k| k.0 < 11).collect::<Vec<_>>());
        assert_eq!(top.get(&(12, 11)), Some(&Water::Flowing(7)));
        assert_eq!(top.get(&(13, 11)), Some(&Water::Flowing(6)));
        // Over the pit's edge it falls, full, down to the pit floor's
        // first empty sample.
        assert_eq!(top.get(&(14, 11)), Some(&Water::Flowing(5)));
        for y in 2..7 {
            assert_eq!(sim.get(IVec3::new(14, y, 11)), Water::Falling, "y {y}");
        }
        assert_eq!(sim.get(IVec3::new(14, 1, 11)), Water::None);
        // And spreads on the pit floor.
        assert_eq!(sim.get(IVec3::new(15, 2, 11)), Water::Flowing(7));
        assert_eq!(sim.get(IVec3::new(16, 2, 11)), Water::Flowing(6));
    }

    #[test]
    fn taking_the_source_away_dries_everything() {
        let g = ground(24, |x, _| if x > 14 { 1.5 } else { 6.5 });
        let mut sim = WaterSim::new(g.extent(), 7);
        let s = IVec3::new(10, 7, 10);
        sim.add_source(&g, s);
        sim.settle(&g, 200);
        assert!(sim.wet().count() > 10);
        sim.remove_source(s);
        let ticks = sim.settle(&g, 200);
        assert!(ticks < 200);
        assert_eq!(sim.wet().count(), 0);
        assert!(sim.bricks.is_empty(), "empty bricks kept");
    }

    /// Two sources two cells apart: the cell between is flowing water, not
    /// a new source, and goes when they do.
    #[test]
    fn two_sources_never_make_a_third() {
        let g = ground(24, |_, _| 3.5);
        let mut sim = WaterSim::new(g.extent(), 7);
        let (a, b) = (IVec3::new(10, 4, 10), IVec3::new(12, 4, 10));
        sim.add_source(&g, a);
        sim.add_source(&g, b);
        sim.settle(&g, 100);
        assert_eq!(sim.get(IVec3::new(11, 4, 10)), Water::Flowing(7));
        assert_eq!(sim.wet().filter(|(_, w)| *w == Water::Source).count(), 2);
        sim.remove_source(a);
        sim.remove_source(b);
        sim.settle(&g, 100);
        assert_eq!(sim.wet().count(), 0);
    }

    /// Water never enters solid samples, under a cave roof or anywhere.
    #[test]
    fn water_stays_out_of_solid_samples() {
        // A cave: floor at 3.5, roof from 6.5 up, open only for z < 12.
        let g = VoxelBuffer::from_fn(24, |_, y, z| {
            let solid = (y as f32) < 3.5 || (y as f32) > 6.5 && z < 12 || z >= 12 && (y as f32) > 3.5 - 10.0;
            Sample::new(if solid { 255 } else { 0 }, Material::Stone)
        });
        let mut sim = WaterSim::new(g.extent(), 7);
        sim.add_source(&g, IVec3::new(10, 4, 6));
        sim.settle(&g, 200);
        assert!(sim.wet().count() > 5);
        for (c, _) in sim.wet() {
            assert!(sim.open(&g, c), "water in solid {c}");
        }
        assert!(!sim.add_source(&g, IVec3::new(10, 10, 18)), "a source in rock");
    }

    /// A wall built across a stream stops it; dug out, it flows on.
    #[test]
    fn edits_reroute_the_water() {
        let mut g = ground(24, |_, _| 3.5);
        let mut sim = WaterSim::new(g.extent(), 7);
        sim.add_source(&g, IVec3::new(5, 4, 10));
        sim.settle(&g, 100);
        assert!(sim.get(IVec3::new(9, 4, 10)).is_wet());
        // A wall at x = 7..8, the floor's whole width and up.
        for z in 0..24 {
            for y in 0..10 {
                for x in 7..9 {
                    g.set(x, y, z, Sample::new(255, Material::Stone));
                }
            }
        }
        sim.ground_changed(&g, IVec3::new(6, 0, 0), IVec3::new(8, 9, 23));
        sim.settle(&g, 100);
        assert!(!sim.get(IVec3::new(9, 4, 10)).is_wet(), "water got past the wall");
        assert!(sim.get(IVec3::new(5, 4, 10)) == Water::Source);
        // Dug out again.
        for z in 0..24 {
            for y in 4..10 {
                for x in 7..9 {
                    g.set(x, y, z, Sample::new(density_from_distance(3.5 - y as f32), Material::Stone));
                }
            }
        }
        sim.ground_changed(&g, IVec3::new(6, 0, 0), IVec3::new(8, 9, 23));
        sim.settle(&g, 100);
        assert!(sim.get(IVec3::new(9, 4, 10)).is_wet());
    }

    /// The result doesn't depend on when sources come: all at once or one
    /// at a time, settled, the water is the same.
    #[test]
    fn the_settled_water_depends_only_on_the_sources() {
        let g = ground(32, |x, z| 4.5 + ((x as f32 * 0.7).sin() + (z as f32 * 0.5).cos()) * 1.5);
        let sources = [IVec3::new(8, 7, 8), IVec3::new(20, 7, 12), IVec3::new(14, 7, 22)];
        let mut a = WaterSim::new(g.extent(), 7);
        for s in sources {
            let s = (0..20).map(|y| IVec3::new(s.x, y, s.z)).find(|&c| a.open(&g, c)).unwrap();
            a.add_source(&g, s);
        }
        a.settle(&g, 500);
        let mut b = WaterSim::new(g.extent(), 7);
        for s in sources.iter().rev() {
            let s = (0..20).map(|y| IVec3::new(s.x, y, s.z)).find(|&c| b.open(&g, c)).unwrap();
            b.add_source(&g, s);
            b.settle(&g, 500);
        }
        let set = |s: &WaterSim| -> Vec<(IVec3, Water)> {
            let mut v: Vec<_> = s.wet().collect();
            v.sort_by_key(|(c, _)| (c.x, c.y, c.z));
            v
        };
        assert!(a.wet().count() > 0);
        assert_eq!(set(&a), set(&b));
    }

    /// `spread` from the config sets the reach.
    #[test]
    fn the_spread_sets_the_reach() {
        let g = ground(24, |_, _| 3.5);
        for spread in [1u8, 3, 7] {
            let mut sim = WaterSim::new(g.extent(), spread);
            sim.add_source(&g, IVec3::new(11, 4, 11));
            sim.settle(&g, 100);
            let far = sim.wet().map(|(c, _)| (c.x - 11).abs() + (c.z - 11).abs()).max().unwrap();
            assert_eq!(far, spread as i32);
        }
    }

    /// Down a staircase (one cell down every three) a stream keeps
    /// running: each fall lands full again, and it never stops short.
    #[test]
    fn a_stream_runs_down_a_staircase() {
        let g = ground(40, |x, z| if (9..12).contains(&z) { 20.5 - (x / 3) as f32 } else { 30.0 });
        let mut sim = WaterSim::new(g.extent(), 7);
        sim.add_source(&g, IVec3::new(1, 21, 10));
        sim.settle(&g, 400);
        // Water reaches the bottom end of the channel.
        let lowest = sim.wet().filter(|(c, _)| c.x >= 36).count();
        assert!(lowest > 0, "the stream stopped short");
        // In the channel, along its middle, every column is wet.
        for x in 1..38 {
            assert!((0..30).any(|y| sim.get(IVec3::new(x, y, 10)).is_wet()), "dry at x {x}");
        }
    }

    /// Case g of `docs/moving-water.md` (E1): two empty samples diagonal
    /// across a cell, rock everywhere else. Water at one never reaches the
    /// other through the rock; with a real path of empty samples it does.
    #[test]
    fn water_never_crosses_a_diagonal_seal() {
        let (a, b) = (IVec3::new(5, 6, 5), IVec3::new(4, 5, 4));
        let build = |open: &[IVec3]| {
            VoxelBuffer::from_fn(12, |x, y, z| {
                let p = IVec3::new(x as i32, y as i32, z as i32);
                Sample::new(if open.contains(&p) { 0 } else { 255 }, Material::Stone)
            })
        };
        let sealed = build(&[a, b]);
        let mut sim = WaterSim::new(sealed.extent(), 7);
        assert!(sim.add_source(&sealed, a));
        sim.settle(&sealed, 50);
        assert_eq!(sim.get(b), Water::None, "water passed through rock");
        // A path round: a → (4,6,5) → (4,6,4) → down into b.
        let path = build(&[a, b, IVec3::new(4, 6, 5), IVec3::new(4, 6, 4)]);
        let mut sim = WaterSim::new(path.extent(), 7);
        sim.add_source(&path, a);
        sim.settle(&path, 50);
        assert_eq!(sim.get(b), Water::Falling);
    }
}
