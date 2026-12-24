//! The horizon walk: which far nodes are there at all (`docs/culling.md`, "Far
//! terrain").
//!
//! Chunks built are hidden by lines of sight ([`crate::seen`]). From
//! [`FAR_LEVEL`] on they aren't even built unless they may be in sight:
//! [`RAYS`] lines go out from the eye over the ground, each keeping the steepest slope met so far, and touch the nodes of
//! the 3D grid the ground above that slope lies in. A far node no line touches
//! isn't built, nor kept.
//!
//! This one cheats: it reads the generator's height field on a coarse grid, not
//! what is built, since what isn't in sight isn't to be. Caves, overhangs and
//! edits aren't in it.

use std::sync::{Arc, Mutex};

use bevy_math::prelude::*;
use bevy_platform::collections::HashMap;

use atlas_world::{
    generator::WorldGen,
    lod::{NodeKey, LEVELS, VIEW},
};

/// Nodes of this level and coarser are far: 480 units a side and up, and, but
/// round the window, that far away.
pub const FAR_LEVEL: u8 = 3;

/// Lines round the eye: 83 units apart at the edge of the view, where nodes are
/// 960 and more. (Four times as many miss half as many slivers, at 7 times the
/// time.)
const RAYS: usize = 256;

/// How far a line goes at once, at least and per unit of distance.
const STEP: (f32, f32) = (32.0, 0.03);

/// Units between the grid's heights.
const GRID: f32 = 32.0;

/// Heights a tile side.
const TILE: i32 = 16;

/// Tiles kept before starting over: a view needs about 220, at 1 KB.
const TILES: usize = 2000;

/// How far the lines go: the view, and a little for the eye moving on.
const REACH: f32 = VIEW + 4.0 * GRID;

/// Ground this near hides nothing: a grid says little about what is beside the
/// eye (a gully, a cave mouth).
const FROM: f32 = 120.0;

/// How far over its heights the ground counts as showing: trees (about 8), and
/// as much again, so a node is there a little before it shows.
pub const OVER: f32 = 16.0;

/// An eye lower than this over the ground counts as this high: from a cave, the
/// land outside is kept as from over it, to be there on coming out.
const EYE_OVER: f32 = 4.0;

type Tile = Arc<[f32]>;

/// Ground known by its height (the generator's, or a test's).
pub trait Ground {
    fn height(&self, x: f32, z: f32) -> f32;
}

impl Ground for WorldGen {
    fn height(&self, x: f32, z: f32) -> f32 {
        self.shape(x, z).height
    }
}

/// The generator's ground heights on the grid, by tile, worked out when first
/// asked for (about 60 ms for a whole view, then a few tiles as the eye moves).
#[derive(Clone, Default)]
pub struct Heights(Arc<Mutex<HashMap<IVec2, Tile>>>);

impl Heights {
    /// The grid's heights over the box `lo..hi` of tiles, a row per z.
    fn grid(&self, gen: &impl Ground, lo: IVec2, hi: IVec2) -> Grid {
        let mut tiles = self.0.lock().unwrap();
        if tiles.len() >= TILES {
            tiles.clear();
        }
        let size = (hi - lo) * TILE;
        let mut out = vec![0.0; (size.x * size.y) as usize];
        for z in lo.y..hi.y {
            for x in lo.x..hi.x {
                let t = IVec2::new(x, z);
                let tile = tiles.entry(t).or_insert_with(|| {
                    (0..TILE * TILE)
                        .map(|i| {
                            let p = (t * TILE + IVec2::new(i % TILE, i / TILE)).as_vec2() * GRID;
                            gen.height(p.x, p.y)
                        })
                        .collect()
                });
                for (row, heights) in tile.chunks_exact(TILE as usize).enumerate() {
                    let at = ((x - lo.x) * TILE + size.x * ((z - lo.y) * TILE + row as i32)) as usize;
                    out[at..at + TILE as usize].copy_from_slice(heights);
                }
            }
        }
        Grid { origin: (lo * TILE).as_vec2() * GRID, width: size.x as usize, heights: out }
    }
}

struct Grid {
    origin: Vec2,
    width: usize,
    heights: Vec<f32>,
}

impl Grid {
    /// The height nearest `p` (inside it).
    fn at(&self, p: Vec2) -> f32 {
        let c = (p - self.origin) / GRID + 0.5;
        self.heights[c.x as usize + self.width * c.y as usize]
    }
}

/// Size of a far node of the finest level.
const NODE: f32 = (atlas_world::terrain::STRIDE << FAR_LEVEL) as f32;

/// The far nodes touched, as those of [`FAR_LEVEL`]: per column of them round
/// the eye, a bit per row up from the one under y = 2 (row −1). A coarser node
/// is touched if one in it is.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FarSight {
    /// The first column, and columns a side.
    first: IVec2,
    side: i32,
    rows: Vec<u8>,
}

impl FarSight {
    /// The nodes touched from any of `eyes`, the ground `over` higher than it
    /// is where it is looked for ([`OVER`]).
    pub fn new(gen: &impl Ground, heights: &Heights, eyes: &[Vec3], over: f32) -> FarSight {
        let (lo, hi) = eyes.iter().fold((Vec2::INFINITY, Vec2::NEG_INFINITY), |(lo, hi), e| (lo.min(e.xz()), hi.max(e.xz())));
        let (lo, hi) = (lo - REACH - 2.0 * GRID, hi + REACH + 2.0 * GRID);
        let tile = TILE as f32 * GRID;
        let grid = heights.grid(gen, (lo / tile).floor().as_ivec2(), (hi / tile).floor().as_ivec2() + 1);
        let first = Self::column(lo);
        let side = (Self::column(hi) - first).max_element() + 1;
        let mut out = FarSight { first, side, rows: vec![0; (side * side) as usize] };
        for &eye in eyes {
            out.look(&grid, eye, over);
        }
        out
    }

    /// The column of finest far nodes over `p`.
    fn column(p: Vec2) -> IVec2 {
        ((p - atlas_voxel::APRON as f32) / NODE).floor().as_ivec2()
    }

    /// The bits of the rows from height `lo` to `hi`.
    fn bits(lo: f32, hi: f32) -> u8 {
        let row = |y: f32| (((y - atlas_voxel::APRON as f32) / NODE + 1.0) as i32).clamp(0, 7);
        (0xff << row(lo)) & (0xff >> (7 - row(hi)))
    }

    /// Whether a line touches node `key`; one nearer than far always counts.
    pub fn touches(&self, key: NodeKey) -> bool {
        if key.level < FAR_LEVEL {
            return true;
        }
        debug_assert!(key.level < LEVELS);
        let up = (key.level - FAR_LEVEL) as i32;
        let (c, n) = (key.index.xz() << up, 1 << up);
        // Its rows, of the eight kept.
        let (r0, r1) = (((key.index.y << up) + 1).max(0), ((key.index.y << up) + n).min(7));
        if r0 > r1 {
            return false;
        }
        let rows = (0xffu8 << r0) & (0xff >> (7 - r1));
        let (lo, hi) = ((c - self.first).max(IVec2::ZERO), (c - self.first + n).min(IVec2::splat(self.side)));
        (lo.y..hi.y).any(|z| (lo.x..hi.x).any(|x| self.rows[(x + self.side * z) as usize] & rows != 0))
    }

    fn look(&mut self, grid: &Grid, eye: Vec3, over: f32) {
        let from = eye.xz();
        let y = eye.y.max(grid.at(from) + EYE_OVER);
        let corner = self.first.as_vec2() * NODE + atlas_voxel::APRON as f32;
        for ray in 0..RAYS {
            let dir = Vec2::from_angle(ray as f32 * std::f32::consts::TAU / RAYS as f32);
            let mut slope = f32::NEG_INFINITY;
            let mut before = grid.at(from);
            let mut d = 0.0f32;
            while d < REACH - GRID {
                d += (d * STEP.1).max(STEP.0);
                let p = from + dir * d;
                let h = grid.at(p);
                let top = h + over;
                let line = y + slope * d;
                if top >= line {
                    // What shows here: down to the ground before it, or to the
                    // line over what stands before.
                    let low = h.min(before).max(line).min(top) - over;
                    let c = (p - corner) / NODE;
                    self.rows[c.x as usize + self.side as usize * c.y as usize] |= Self::bits(low, top);
                }
                before = h;
                if d >= FROM {
                    slope = slope.max((h - y) / d);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_platform::collections::HashSet;

    const EYES: [(f32, f32, f32); 5] = [(-629.0, 544.0, 3.0), (-400.0, 500.0, 2.0), (150.0, 120.0, 60.0), (1500.0, 1200.0, 2.0), (-795.0, -194.0, 40.0)];

    fn holding(gen: &WorldGen, p: Vec2, level: u8) -> NodeKey {
        NodeKey::holding(Vec3::new(p.x, gen.shape(p.x, p.y).height, p.y).floor().as_ivec3(), level)
    }

    /// Against lines traced finely over the generator's own heights: the far
    /// ground a line reaches is in a node touched, but for a rare sliver; and
    /// a good part of the far ground isn't.
    #[test]
    fn far_ground_in_sight_is_touched() {
        let gen = WorldGen::default();
        let heights = Heights::default();
        let (mut in_sight, mut missed, mut nodes, mut touched, mut truly) = (0, 0, 0, 0, 0);
        for (x, z, above) in EYES {
            let eye = Vec3::new(x, gen.shape(x, z).height + above, z);
            let far = FarSight::new(&gen, &heights, &[eye], OVER);
            let mut seen: HashSet<NodeKey> = HashSet::default();
            for ray in 0..360 {
                let dir = Vec2::from_angle(0.013 + ray as f32 * std::f32::consts::TAU / 360.0);
                let (mut slope, mut d) = (f32::NEG_INFINITY, 2.0f32);
                while d < 3300.0 {
                    let p = eye.xz() + dir * d;
                    let s = (gen.shape(p.x, p.y).height - eye.y) / d;
                    if s > slope {
                        slope = s;
                        if d > 500.0 {
                            in_sight += 1;
                            let node = holding(&gen, p, FAR_LEVEL);
                            missed += !far.touches(node) as usize;
                            seen.insert(node);
                        }
                    }
                    d += 6.0;
                }
            }
            truly += seen.len();
            for i in 0..12 * 12 {
                let p = eye.xz() + (Vec2::new((i % 12) as f32, (i / 12) as f32) - 5.5) * NODE;
                nodes += 1;
                touched += far.touches(holding(&gen, p, FAR_LEVEL)) as usize;
            }
        }
        let eye = Vec3::new(-629.0, 50.0, 544.0);
        let started = std::time::Instant::now();
        for _ in 0..20 {
            FarSight::new(&gen, &heights, &[eye], OVER);
        }
        println!("{:.0?} a walk; {in_sight} points in sight, {missed} missed; {touched} of {nodes} nodes touched, {truly} in sight", started.elapsed() / 20);
        assert!(in_sight > 1000 && missed * 200 <= in_sight, "{missed} of {in_sight} points in sight missed");
        assert!(touched * 4 < truly * 5, "{touched} nodes touched where {truly} are in sight: it hides little");
    }

    /// A coarser node is touched when a finer one in it is; several eyes touch
    /// what each does; near nodes always count; none far does unasked.
    #[test]
    fn levels_and_eyes_add_up() {
        let (gen, heights) = (WorldGen::default(), Heights::default());
        let eyes = [Vec3::new(-629.0, 50.0, 544.0), Vec3::new(-400.0, 200.0, 500.0)];
        let one = eyes.map(|e| FarSight::new(&gen, &heights, &[e], OVER));
        let both = FarSight::new(&gen, &heights, &eyes, OVER);
        let keys = |level: u8, r: i32| (-r..r).flat_map(move |z| (-1..2).flat_map(move |y| (-r..r).map(move |x| NodeKey { level, index: IVec3::new(x, y, z) })));
        for k in keys(FAR_LEVEL, 10) {
            assert_eq!(both.touches(k), one[0].touches(k) || one[1].touches(k), "{k:?}");
        }
        for k in keys(FAR_LEVEL + 1, 5).chain(keys(FAR_LEVEL + 2, 3)) {
            let finer = keys(FAR_LEVEL, 14).any(|f| k.contains(f) && both.touches(f));
            assert_eq!(both.touches(k), finer, "{k:?}");
        }
        assert!(FarSight::default().touches(NodeKey { level: FAR_LEVEL - 1, index: IVec3::ZERO }));
        assert!(!FarSight::default().touches(NodeKey { level: FAR_LEVEL, index: IVec3::ZERO }));
    }
}
