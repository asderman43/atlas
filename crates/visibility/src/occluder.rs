//! Occlusion by rock (`docs/culling.md`): drawn parts hidden behind solid
//! rock, from a small depth cube round the eye.
//!
//! - **Rock** ([`Rock`]): per level-0 node, its cells with all eight
//!   corners solid. Such a cell holds no surface and lies on the solid
//!   side of it, so a line of sight that reaches one has already met a
//!   drawn triangle: anything behind it along that line is hidden.
//! - **The cube** ([`DepthCube`]): six faces of [`RES`]² pixels round the
//!   eye, along the world axes. A pixel is blocked at depth `t` if, on the
//!   plane at that depth, the whole of its footprint (every line through
//!   the pixel crosses the plane inside it) lies in rock cells. Pixels are
//!   marched through the cells only when a test needs them, and only as far
//!   as it needs. Occlusion depends only on where the eye is, so the camera
//!   turning never makes an answer wrong.
//! - **Tests** ([`DepthCube::hides`]): a box is hidden if, in every face it
//!   shows in, every pixel its projection touches is blocked nearer than
//!   the box's nearest point.
//!
//! The eye may move within a box (`moves`) while an answer is used: a
//! footprint must lie in rock grown by that box, and tested boxes grow by
//! it the other way, which is the same as testing from every eye in it
//! (moving the eye by `w` moves the scene by `−w`). The game makes the box
//! long along the camera's velocity and drops the answer once the eye
//! leaves it.

use std::sync::{Arc, LazyLock};

use bevy_math::prelude::*;

use atlas_voxel::{VoxelBuffer, APRON};

use atlas_mesh::Masks;
use atlas_world::{lod::NodeKey, terrain::STRIDE};

/// Pixels per side of each cube face, at its finest.
pub const RES: usize = 128;

/// Coarser levels over the finest, each half the pixels per side: a
/// coarse pixel whose whole frustum is blocked answers for all the fine
/// ones in it, unmarched.
pub const LEVELS: usize = 5;

/// Pixels per side at level `l` (0 coarsest).
pub const fn res(l: usize) -> usize {
    RES >> (LEVELS - 1 - l)
}

/// Nearest depth marched or tested: boxes within twice this of the eye
/// are never hidden.
const NEAR: f32 = 0.5;

/// Cells per node side.
const C: usize = STRIDE;

/// Cells per brick side, for skipping air and taking whole bricks of rock.
const BRICK: usize = 4;
const BRICKS: usize = C / BRICK;

/// A node's rock: its owned cells with all eight corners solid.
pub struct Rock {
    /// Per row along x (`y + C z`), a bit per cell.
    rows: Box<[u64]>,
    /// Per brick (`x + BRICKS (y + BRICKS z)`): no rock, some, or all.
    bricks: Box<[Fill]>,
}

impl std::fmt::Debug for Rock {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Rock({} cells)", self.rows.iter().map(|r| r.count_ones()).sum::<u32>())
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Fill {
    Air,
    Some,
    Full,
}

static FULL: LazyLock<Arc<Rock>> = LazyLock::new(|| Arc::new(Rock { rows: vec![(1u64 << C) - 1; C * C].into(), bricks: vec![Fill::Full; BRICKS.pow(3)].into() }));

impl Rock {
    /// From a node's buffer; `None` without a single rock cell. (For tests
    /// and tools: a build calls [`Rock::of_masks`].)
    pub fn of_buffer(buffer: &VoxelBuffer) -> Option<Arc<Rock>> {
        Rock::of_masks(&Masks::of_buffer(buffer))
    }

    /// From a chunk buffer's masks: per owned row, the cells with all eight
    /// corners solid.
    pub fn of_masks(masks: &Masks) -> Option<Arc<Rock>> {
        let rows: Vec<u64> = (0..C * C).map(|i| crate::occlusion::owned(masks.rock(APRON + i % C, APRON + i / C))).collect();
        if rows.iter().all(|&r| r == 0) {
            return None;
        }
        let brick_mask = (1u64 << BRICK) - 1;
        let bricks = (0..BRICKS.pow(3))
            .map(|i| {
                let (bx, by, bz) = (i % BRICKS, i / BRICKS % BRICKS, i / (BRICKS * BRICKS));
                let mut count = 0;
                for z in bz * BRICK..(bz + 1) * BRICK {
                    for y in by * BRICK..(by + 1) * BRICK {
                        count += (rows[y + C * z] >> (bx * BRICK) & brick_mask).count_ones();
                    }
                }
                match count as usize {
                    0 => Fill::Air,
                    c if c == BRICK.pow(3) => Fill::Full,
                    _ => Fill::Some,
                }
            })
            .collect();
        Some(Arc::new(Rock { rows: rows.into(), bricks }))
    }

    /// All rock: a node known to be solid.
    pub fn full() -> Arc<Rock> {
        FULL.clone()
    }

    /// Whether every cell of `a..=b` (this node's cells) is rock; if not,
    /// an air brick or cell meeting it.
    fn all_in(&self, a: UVec3, b: UVec3) -> Result<(), (UVec3, UVec3)> {
        let (ba, bb) = (a / BRICK as u32, b / BRICK as u32);
        for bz in ba.z..=bb.z {
            for by in ba.y..=bb.y {
                for bx in ba.x..=bb.x {
                    match self.bricks[(bx + BRICKS as u32 * (by + BRICKS as u32 * bz)) as usize] {
                        Fill::Full => {}
                        Fill::Air => {
                            let lo = UVec3::new(bx, by, bz) * BRICK as u32;
                            return Err((lo, lo + BRICK as u32 - 1));
                        }
                        Fill::Some => {
                            // The cells of this brick inside a..=b.
                            let lo = (UVec3::new(bx, by, bz) * BRICK as u32).max(a);
                            let hi = ((UVec3::new(bx, by, bz) + 1) * BRICK as u32 - 1).min(b);
                            let mask = ((1u64 << (hi.x - lo.x + 1)) - 1) << lo.x;
                            for z in lo.z..=hi.z {
                                for y in lo.y..=hi.y {
                                    let missing = !self.rows[(y + C as u32 * z) as usize] & mask;
                                    if missing != 0 {
                                        let cell = UVec3::new(missing.trailing_zeros(), y, z);
                                        return Err((cell, cell));
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        Ok(())
    }
}

/// One level's leaves in a [`RockMap`]: a dense grid of node indices, each
/// slot absent (no leaf of this level there), a leaf without rock, or its
/// rock.
struct LevelGrid {
    lo: IVec3,
    dims: IVec3,
    nodes: Vec<Slot>,
}

#[derive(Clone, Copy)]
enum Slot {
    Absent,
    NoRock,
    /// An index into [`RockMap::rocks`].
    Rock(u32),
}

/// The rock round the eye: the drawn leaves of every level, each with its
/// rock (a coarse node's rock cell is `step³` world cells). Anywhere no leaf
/// covers, no rock is known, which never hides anything.
pub struct RockMap {
    levels: Vec<LevelGrid>,
    /// The leaves with rock, and their rock.
    rocks: Vec<(NodeKey, Arc<Rock>)>,
    /// World cells the leaves cover: `lo..hi`.
    lo: IVec3,
    hi: IVec3,
}

impl RockMap {
    /// From leaves (which don't overlap) and their rock (`None`: none).
    pub fn new(nodes: impl IntoIterator<Item = (NodeKey, Option<Arc<Rock>>)>) -> RockMap {
        let mut by_level = vec![Vec::new(); atlas_world::lod::LEVELS as usize];
        for (k, rock) in nodes {
            by_level[k.level as usize].push((k, rock));
        }
        let (mut levels, mut rocks) = (Vec::new(), Vec::new());
        let (mut lo, mut hi) = (IVec3::MAX, IVec3::MIN);
        for of in by_level {
            let a = of.iter().map(|(k, _)| k.index).reduce(IVec3::min).unwrap_or(IVec3::ZERO);
            let b = of.iter().map(|(k, _)| k.index).reduce(IVec3::max).unwrap_or(IVec3::NEG_ONE);
            let dims = (b - a + 1).max(IVec3::ZERO);
            let mut grid = vec![Slot::Absent; (dims.x * dims.y * dims.z) as usize];
            for (k, rock) in of {
                let i = k.index - a;
                grid[(i.x + dims.x * (i.y + dims.y * i.z)) as usize] = match rock {
                    Some(rock) => {
                        rocks.push((k, rock));
                        Slot::Rock(rocks.len() as u32 - 1)
                    }
                    None => Slot::NoRock,
                };
                lo = lo.min(k.min());
                hi = hi.max(k.max());
            }
            levels.push(LevelGrid { lo: a, dims, nodes: grid });
        }
        if lo.cmpgt(hi).any() {
            (lo, hi) = (IVec3::ZERO, IVec3::ZERO);
        }
        RockMap { levels, rocks, lo, hi }
    }

    /// The leaf holding world cell `c`: its key and slot.
    fn leaf(&self, c: IVec3) -> Option<(NodeKey, Slot)> {
        for (level, grid) in self.levels.iter().enumerate() {
            let key = NodeKey::holding(c, level as u8);
            let n = key.index - grid.lo;
            if n.cmplt(IVec3::ZERO).any() || n.cmpge(grid.dims).any() {
                continue;
            }
            match grid.nodes[(n.x + grid.dims.x * (n.y + grid.dims.y * n.z)) as usize] {
                Slot::Absent => continue,
                slot => return Some((key, slot)),
            }
        }
        None
    }

    /// Whether every cell of `lo..=hi` (world cells) is rock; if not, a
    /// box of world cells (inclusive) that holds no rock and meets it: a
    /// node without rock, an air brick, or one (coarse) cell. Marks in
    /// `used` the rock it read ([`RockMap::rocks`]).
    fn all_rock(&self, lo: IVec3, hi: IVec3, used: &mut [bool]) -> Result<(), (IVec3, IVec3)> {
        if lo.cmpgt(hi).any() {
            return Ok(());
        }
        let Some((key, slot)) = self.leaf(lo) else {
            // No leaf here at any level: nor anywhere in the level-0 node
            // box round it (leaves are aligned on that grid).
            let base = NodeKey::holding(lo, 0).min();
            return Err((base, base + C as i32 - 1));
        };
        let (base, top) = (key.min(), key.max() - 1);
        let Slot::Rock(i) = slot else { return Err((base, top)) };
        used[i as usize] = true;
        let rock = &self.rocks[i as usize].1;
        // The part of the box in this leaf, in its cells.
        let step = key.step();
        let in_hi = hi.min(top);
        let (a, b) = ((lo - base) / step, (in_hi - base) / step);
        if let Err((wa, wb)) = rock.all_in(a.as_uvec3(), b.as_uvec3()) {
            return Err((base + wa.as_ivec3() * step, base + (wb.as_ivec3() + 1) * step - 1));
        }
        // The rest of the box: past the leaf along x, then y, then z.
        self.all_rock(IVec3::new(in_hi.x + 1, lo.y, lo.z), hi, used)?;
        self.all_rock(IVec3::new(lo.x, in_hi.y + 1, lo.z), IVec3::new(in_hi.x, hi.y, hi.z), used)?;
        self.all_rock(IVec3::new(lo.x, lo.y, in_hi.z + 1), IVec3::new(in_hi.x, in_hi.y, hi.z), used)
    }
}

/// Samples per side of the blocks a part is tested by.
pub const BLOCK: usize = 8;
const BLOCKS: usize = atlas_world::terrain::CHUNK / BLOCK;

/// The blocks of a node's buffer (8 samples a side, over all 64 of it)
/// that some of a part's triangles touch: what [`DepthCube::hides_part`]
/// tests.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Blocks([u64; BLOCKS * BLOCKS * BLOCKS / 64]);

impl Blocks {
    /// The blocks the triangles' boxes meet (positions in buffer samples),
    /// or `None` if any reaches outside the buffer (skirts can): such a
    /// part is never hidden.
    pub fn touched(positions: &[Vec3], indices: &[u32]) -> Option<Blocks> {
        let mut bits = [0u64; BLOCKS * BLOCKS * BLOCKS / 64];
        let size = atlas_world::terrain::CHUNK as f32;
        for tri in indices.chunks_exact(3) {
            let [a, b, c] = [0, 1, 2].map(|i| positions[tri[i] as usize]);
            let (lo, hi) = (a.min(b).min(c), a.max(b).max(c));
            if lo.cmplt(Vec3::ZERO).any() || hi.cmpgt(Vec3::splat(size)).any() {
                return None;
            }
            let last = BLOCKS as i32 - 1;
            let (l, h) = ((lo / BLOCK as f32).floor().as_ivec3().min(IVec3::splat(last)), (hi / BLOCK as f32).floor().as_ivec3().min(IVec3::splat(last)));
            for z in l.z..=h.z {
                for y in l.y..=h.y {
                    for x in l.x..=h.x {
                        let i = (x + BLOCKS as i32 * (y + BLOCKS as i32 * z)) as usize;
                        bits[i / 64] |= 1 << (i % 64);
                    }
                }
            }
        }
        Some(Blocks(bits))
    }

    fn iter(&self) -> impl Iterator<Item = UVec3> + '_ {
        self.0.iter().enumerate().flat_map(|(w, &word)| {
            let mut bits = word;
            std::iter::from_fn(move || {
                (bits != 0).then(|| {
                    let i = w * 64 + bits.trailing_zeros() as usize;
                    bits &= bits - 1;
                    UVec3::new((i % BLOCKS) as u32, (i / BLOCKS % BLOCKS) as u32, (i / (BLOCKS * BLOCKS)) as u32)
                })
            })
        })
    }
}

/// A face of the cube: its axis, which way along it, and its two other
/// axes (in x, y, z order) as pixel u and v.
fn face(f: usize) -> (usize, f32, usize, usize) {
    let a = f / 2;
    let (u, v) = match a {
        0 => (1, 2),
        1 => (0, 2),
        _ => (0, 1),
    };
    (a, if f % 2 == 0 { -1.0 } else { 1.0 }, u, v)
}

/// A box clipped to depth ≥ [`NEAR`] in face `f` from `eye`: its nearest
/// and farthest depth, and its extent along u and v less the eye's.
/// `None` if nothing of it is that far in front.
fn in_front(eye: Vec3, lo: Vec3, hi: Vec3, f: usize) -> Option<(f32, f32, Vec2, Vec2)> {
    let (a, s, u, v) = face(f);
    let (d0, d1) = (s * (lo[a] - eye[a]), s * (hi[a] - eye[a]));
    let (near, far) = (d0.min(d1).max(NEAR), d0.max(d1));
    (near < far).then(|| (near, far, Vec2::new(lo[u] - eye[u], lo[v] - eye[v]), Vec2::new(hi[u] - eye[u], hi[v] - eye[v])))
}

/// What is known of a pixel: blocked at a depth, or clear up to one.
#[derive(Clone, Copy)]
enum Known {
    Blocked(f32),
    /// Clear of rock up to this depth, and the next layer to march.
    Clear(f32, i32),
    /// Never blocked within the rock map.
    Open,
}

/// The depth cube round an eye ([`mod@self`]), filled in as tests ask.
pub struct DepthCube<'a> {
    eye: Vec3,
    /// Where the eye may be while the answer is used, less `eye`.
    moves: (Vec3, Vec3),
    rock: &'a RockMap,
    /// Per level, per face, per pixel (`u + res v`).
    known: [Vec<Option<Known>>; LEVELS],
    /// The map's rock it read: its answers hold while that rock does.
    used: Vec<bool>,
}

/// A cube's pixel memory (about 1.6 MB), kept from one cube to the next so
/// a pass every frame doesn't allocate it anew ([`DepthCube::reusing`]).
#[derive(Default)]
pub struct CubeMemory([Vec<Option<Known>>; LEVELS]);

impl<'a> DepthCube<'a> {
    /// The cube for an eye anywhere in `eye + moves.0 ..= eye + moves.1`.
    pub fn new(eye: Vec3, moves: (Vec3, Vec3), rock: &'a RockMap) -> DepthCube<'a> {
        Self::reusing(eye, moves, rock, CubeMemory::default())
    }

    /// [`DepthCube::new`] in the memory of an earlier cube.
    pub fn reusing(eye: Vec3, moves: (Vec3, Vec3), rock: &'a RockMap, memory: CubeMemory) -> DepthCube<'a> {
        let mut known = memory.0;
        for (l, k) in known.iter_mut().enumerate() {
            k.clear();
            k.resize(6 * res(l) * res(l), None);
        }
        DepthCube { eye, moves, rock, known, used: vec![false; rock.rocks.len()] }
    }

    /// Its memory, for the next cube.
    pub fn memory(self) -> CubeMemory {
        CubeMemory(self.known)
    }

    /// The leaves whose rock its answers read, with that rock (as a
    /// pointer): they hold while those leaves keep it.
    pub fn rock_used(&self) -> impl Iterator<Item = (NodeKey, usize)> + '_ {
        self.used.iter().zip(&self.rock.rocks).filter(|(u, _)| **u).map(|(_, (k, r))| (*k, Arc::as_ptr(r) as usize))
    }

    /// Whether every line through pixel `(i, j)` of face `f` at level `l`
    /// passes rock before depth `depth`.
    fn blocked_before(&mut self, l: usize, f: usize, i: usize, j: usize, depth: f32) -> bool {
        let r = res(l);
        let slot = f * r * r + i + r * j;
        let (a, s, u, v) = face(f);
        let eye = self.eye;
        // Layers of cells along the face's axis, from the eye out: layer `c`
        // is the cells based at `c`; its middle plane is at depth `t`.
        let first = if s > 0.0 { (eye[a] + NEAR).floor() as i32 } else { (eye[a] - NEAR).floor() as i32 };
        let mut c = match self.known[l][slot] {
            Some(Known::Blocked(t)) => return t < depth,
            Some(Known::Open) => return false,
            Some(Known::Clear(t, _)) if t >= depth => return false,
            Some(Known::Clear(_, next)) => next,
            None => first,
        };
        let step = if s > 0.0 { 1 } else { -1 };
        let pixel = 2.0 / r as f32;
        let (u0, v0) = (i as f32 * pixel - 1.0, j as f32 * pixel - 1.0);
        let (u1, v1) = (u0 + pixel, v0 + pixel);
        let (w0, w1) = self.moves;
        // The map's extent along the axis: past it nothing blocks.
        let (map_lo, map_hi) = (self.rock.lo, self.rock.hi);
        // The cells layer `c`'s footprint must have all rock: on the plane,
        // every line through the pixel, grown by where the eye may go (from
        // an eye moved by `w` the scene is as moved by `−w`).
        let footprint = |c: i32| {
            let plane = c as f32 + 0.5;
            let t = s * (plane - eye[a]);
            let (mut lo, mut hi) = (Vec3::ZERO, Vec3::ZERO);
            lo[a] = plane;
            hi[a] = plane;
            lo[u] = eye[u] + t * u0;
            hi[u] = eye[u] + t * u1;
            lo[v] = eye[v] + t * v0;
            hi[v] = eye[v] + t * v1;
            (t, (lo + w0).floor().as_ivec3(), (hi + w1).floor().as_ivec3())
        };
        let past = |c: i32| (s > 0.0 && c >= map_hi[a]) || (s < 0.0 && c < map_lo[a]);
        loop {
            let (t, lo, hi) = footprint(c);
            if past(c) {
                self.known[l][slot] = Some(Known::Open);
                return false;
            }
            if t >= depth {
                self.known[l][slot] = Some(Known::Clear(t, c));
                return false;
            }
            if t < NEAR {
                c += step;
                continue;
            }
            match self.rock.all_rock(lo, hi, &mut self.used) {
                Ok(()) => {
                    self.known[l][slot] = Some(Known::Blocked(t));
                    return t < depth;
                }
                Err((ra, rb)) => {
                    // Every layer whose footprint still meets that air fails
                    // too: skip them. They are a run from `c` (the footprint
                    // moves steadily), found by doubling, then halving.
                    let meets = |c: i32| {
                        let (_, lo, hi) = footprint(c);
                        lo.cmple(rb).all() && hi.cmpge(ra).all()
                    };
                    let (mut good, mut k) = (0, 1);
                    while k < 4096 && meets(c + k * step) && !past(c + k * step) {
                        good = k;
                        k *= 2;
                    }
                    let mut bad = k;
                    while bad - good > 1 {
                        let mid = (good + bad) / 2;
                        if meets(c + mid * step) && !past(c + mid * step) {
                            good = mid;
                        } else {
                            bad = mid;
                        }
                    }
                    c += (good + 1) * step;
                }
            }
        }
    }

    /// Where pixel `(i, j)` of face `f` at pyramid level `l` (0 coarsest,
    /// [`res`]`(l)` a side) is blocked: the depth of the first plane whose
    /// footprint is all rock, or `None` if none is within the rock map.
    /// Marches the whole way (the debug probe: tests stop at their box).
    pub fn blocked_at(&mut self, l: usize, f: usize, i: usize, j: usize) -> Option<f32> {
        self.blocked_before(l, f, i, j, f32::INFINITY);
        let r = res(l);
        match self.known[l][f * r * r + i + r * j] {
            Some(Known::Blocked(t)) => Some(t),
            _ => None,
        }
    }

    /// The corners of pixel `(i, j)` of face `f` at level `l` on the plane
    /// at depth `t` from the eye (from the eye itself, not grown by
    /// `moves`).
    pub fn pixel_corners(&self, l: usize, f: usize, i: usize, j: usize, t: f32) -> [Vec3; 4] {
        let (a, s, u, v) = face(f);
        let pixel = 2.0 / res(l) as f32;
        let (u0, v0) = (i as f32 * pixel - 1.0, j as f32 * pixel - 1.0);
        [(u0, v0), (u0 + pixel, v0), (u0 + pixel, v0 + pixel), (u0, v0 + pixel)].map(|(pu, pv)| {
            let mut p = self.eye;
            p[a] += s * t;
            p[u] += t * pu;
            p[v] += t * pv;
            p
        })
    }

    /// Whether a part of node `key` (its [`Blocks`]) is hidden: every
    /// block it touches is.
    pub fn hides_part(&mut self, key: NodeKey, blocks: &Blocks) -> bool {
        let (o, step) = (key.sample_origin().as_vec3(), key.step() as f32);
        let side = BLOCK as f32 * step;
        blocks.iter().all(|b| {
            let lo = o + b.as_vec3() * side;
            self.hides(lo, lo + side)
        })
    }

    /// Whether pixel `(i, j)` of level `l` is blocked before `depth` where
    /// it overlaps `rect` (finest pixels, inclusive): itself, or else each
    /// of its children over the rectangle.
    fn covered(&mut self, l: usize, f: usize, i: usize, j: usize, rect: (UVec2, UVec2), depth: f32) -> bool {
        if self.blocked_before(l, f, i, j, depth) {
            return true;
        }
        if l == LEVELS - 1 {
            return false;
        }
        let shift = LEVELS - 2 - l;
        let (lo, hi) = (rect.0 >> shift as u32, rect.1 >> shift as u32);
        for cj in 2 * j..2 * j + 2 {
            for ci in 2 * i..2 * i + 2 {
                if (ci as u32) < lo.x || (ci as u32) > hi.x || (cj as u32) < lo.y || (cj as u32) > hi.y {
                    continue;
                }
                if !self.covered(l + 1, f, ci, cj, rect, depth) {
                    return false;
                }
            }
        }
        true
    }

    /// Whether every line of sight to the box (world `lo..hi`), from any
    /// eye the cube allows for, is in rock before it.
    pub fn hides(&mut self, lo: Vec3, hi: Vec3) -> bool {
        // Seen from an eye moved by `w`, the box is as if moved by `−w`.
        let (lo, hi) = (lo - self.moves.1, hi - self.moves.0);
        let eye = self.eye;
        if eye.clamp(lo, hi).distance(eye) < 2.0 * NEAR {
            return false;
        }
        let mut shown = false;
        for f in 0..6 {
            let Some((near, far, o0, o1)) = in_front(eye, lo, hi, f) else { continue };
            let (p0, p1) = ((o0 / near).min(o0 / far), (o1 / near).max(o1 / far));
            if p0.cmpgt(Vec2::ONE).any() || p1.cmplt(-Vec2::ONE).any() {
                continue;
            }
            shown = true;
            let to_pixel = |t: Vec2| ((t + 1.0) * 0.5 * RES as f32).floor().clamp(Vec2::ZERO, Vec2::splat(RES as f32 - 1.0)).as_uvec2();
            let (i0, i1) = (to_pixel(p0), to_pixel(p1));
            // From the coarsest pixels over it down.
            let shift = LEVELS - 1;
            for j in i0.y >> shift..=i1.y >> shift {
                for i in i0.x >> shift..=i1.x >> shift {
                    if !self.covered(0, f, i as usize, j as usize, (i0, i1), near) {
                        return false;
                    }
                }
            }
        }
        shown
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A rock map of level-0 nodes `lo..hi` (indices), rock where `solid`
    /// says (world cell base corners).
    fn map(lo: IVec3, hi: IVec3, solid: impl Fn(IVec3) -> bool) -> RockMap {
        let mut nodes = Vec::new();
        for z in lo.z..hi.z {
            for y in lo.y..hi.y {
                for x in lo.x..hi.x {
                    let key = NodeKey { level: 0, index: IVec3::new(x, y, z) };
                    // A sample is solid if a rock cell has it as a corner.
                    let buffer = VoxelBuffer::from_fn(atlas_world::terrain::CHUNK, |i, j, k| {
                        let p = key.sample_origin() + IVec3::new(i as i32, j as i32, k as i32);
                        let rock = (0..8).any(|c| solid(p - IVec3::new(c & 1, c >> 1 & 1, c >> 2 & 1)));
                        if rock { atlas_voxel::Sample::new(255, atlas_voxel::Material::Stone) } else { atlas_voxel::Sample::AIR }
                    });
                    nodes.push((key, Rock::of_buffer(&buffer)));
                }
            }
        }
        RockMap::new(nodes)
    }

    #[test]
    fn rock_cells_have_eight_solid_corners() {
        // Noise and a generated node with caves.
        let noise = VoxelBuffer::from_fn(atlas_world::terrain::CHUNK, |x, y, z| {
            let solid = ((x * 73_856_093) ^ (y * 19_349_663) ^ (z * 83_492_791)).wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 61 != 0;
            if solid { atlas_voxel::Sample::new(255, atlas_voxel::Material::Stone) } else { atlas_voxel::Sample::AIR }
        });
        let key = NodeKey { level: 0, index: IVec3::new(24, -1, 20) };
        let gen = atlas_world::generator::WorldGen::default();
        let cave = atlas_world::lod::node_buffer(key, &gen, &atlas_world::edits::Overlay::default(), &atlas_world::lod::BoundsCache::default()).expect("a node with caves");
        for b in [noise, cave] {
            let rock = Rock::of_buffer(&b).expect("some rock");
            let mut count = 0;
            for z in 0..C {
                for y in 0..C {
                    for x in 0..C {
                        let want = (0..8).all(|c| b.get(APRON + x + (c & 1), APRON + y + (c >> 1 & 1), APRON + z + (c >> 2)).density() > atlas_voxel::ISO);
                        assert_eq!(rock.rows[y + C * z] >> x & 1 == 1, want, "cell {x} {y} {z}");
                        count += want as usize;
                    }
                }
            }
            assert!(count > 0 && count < C * C * C);
        }
    }

    #[test]
    fn rock_hides_what_is_behind_it() {
        // A wall of rock cells x 10..14 (bases), y and z −20..20.
        let wall = |c: IVec3| (10..14).contains(&c.x) && (-20..20).contains(&c.y) && (-20..20).contains(&c.z);
        let rock = map(IVec3::new(-1, -1, -1), IVec3::new(1, 1, 1), wall);
        let mut cube = DepthCube::new(Vec3::splat(0.5), (Vec3::ZERO, Vec3::ZERO), &rock);
        assert!(cube.hides(Vec3::new(20.0, -2.0, -2.0), Vec3::new(22.0, 2.0, 2.0)));
        // In front, behind the eye, past the wall's edge, or starting in
        // front of it: in sight.
        assert!(!cube.hides(Vec3::new(5.0, -2.0, -2.0), Vec3::new(6.0, 2.0, 2.0)));
        assert!(!cube.hides(Vec3::new(-22.0, -2.0, -2.0), Vec3::new(-20.0, 2.0, 2.0)));
        assert!(!cube.hides(Vec3::new(20.0, 25.0, -2.0), Vec3::new(22.0, 40.0, 2.0)));
        assert!(!cube.hides(Vec3::new(9.0, -2.0, -2.0), Vec3::new(13.0, 2.0, 2.0)));
        // With slack the wall (4 thick) still hides it; with more slack
        // than half its thickness, not.
        assert!(DepthCube::new(Vec3::splat(0.5), (Vec3::splat(-1.0), Vec3::splat(1.0)), &rock).hides(Vec3::new(20.0, -2.0, -2.0), Vec3::new(22.0, 2.0, 2.0)));
        assert!(!DepthCube::new(Vec3::splat(0.5), (Vec3::splat(-2.5), Vec3::splat(2.5)), &rock).hides(Vec3::new(20.0, -2.0, -2.0), Vec3::new(22.0, 2.0, 2.0)));
        // A hole through the wall in line with the box: in sight. (3×3
        // cells: a lone cell's corners are its neighbours', so it stays
        // rock.)
        let holed = map(IVec3::new(-1, -1, -1), IVec3::new(1, 1, 1), |c| wall(c) && !((-1..=1).contains(&c.y) && (-1..=1).contains(&c.z)));
        assert!(!DepthCube::new(Vec3::splat(0.5), (Vec3::ZERO, Vec3::ZERO), &holed).hides(Vec3::new(20.0, -0.5, -0.5), Vec3::new(22.0, 1.5, 1.5)));
    }

    #[test]
    fn pixels_stop_at_the_first_plane_all_in_rock() {
        // The same wall: the centre pixels of +x stop on its first layer's
        // middle plane (cells based at 10: plane 10.5, depth 10 from the
        // eye); −x meets no rock.
        let wall = |c: IVec3| (10..14).contains(&c.x) && (-20..20).contains(&c.y) && (-20..20).contains(&c.z);
        let rock = map(IVec3::new(-1, -1, -1), IVec3::new(1, 1, 1), wall);
        let mut cube = DepthCube::new(Vec3::splat(0.5), (Vec3::ZERO, Vec3::ZERO), &rock);
        let (l, r) = (2, res(2));
        assert_eq!(cube.blocked_at(l, 1, r / 2, r / 2), Some(10.0));
        assert_eq!(cube.blocked_at(l, 0, r / 2, r / 2), None);
        // The footprint drawn there: on that plane, 10 · 2/32 a side.
        let corners = cube.pixel_corners(l, 1, r / 2, r / 2, 10.0);
        assert!(corners.iter().all(|p| p.x == 10.5 && [0.5, 1.125].contains(&p.y) && [0.5, 1.125].contains(&p.z)), "{corners:?}");
    }

    #[test]
    fn coarse_rock_hides_too() {
        // Level-1 leaves holding a wall of rock x 40..60 (world), y and z
        // −40..40; beside them a level-0 leaf with no rock.
        let wall = |p: IVec3| (40..=60).contains(&p.x) && (-40..=40).contains(&p.y) && (-40..=40).contains(&p.z);
        let mut nodes = Vec::new();
        for z in -1..=0 {
            for y in -1..=0 {
                let key = NodeKey { level: 1, index: IVec3::new(0, y, z) };
                let buffer = VoxelBuffer::from_fn(atlas_world::terrain::CHUNK, |i, j, k| {
                    let p = key.sample_origin() + IVec3::new(i as i32, j as i32, k as i32) * key.step();
                    if wall(p) { atlas_voxel::Sample::new(255, atlas_voxel::Material::Stone) } else { atlas_voxel::Sample::AIR }
                });
                nodes.push((key, Rock::of_buffer(&buffer)));
            }
        }
        nodes.push((NodeKey { level: 0, index: IVec3::new(-1, 0, 0) }, None));
        let map = RockMap::new(nodes);
        let mut cube = DepthCube::new(Vec3::new(10.5, 0.5, 0.5), (Vec3::ZERO, Vec3::ZERO), &map);
        assert!(cube.hides(Vec3::new(80.0, -2.0, -2.0), Vec3::new(82.0, 2.0, 2.0)));
        assert!(!cube.hides(Vec3::new(20.0, -2.0, -2.0), Vec3::new(22.0, 2.0, 2.0)));
        assert!(!cube.hides(Vec3::new(-30.0, -2.0, -2.0), Vec3::new(-28.0, 2.0, 2.0)));
        // Seen over the wall's top: in sight.
        assert!(!cube.hides(Vec3::new(80.0, 100.0, -2.0), Vec3::new(82.0, 104.0, 2.0)));
    }

    /// Brute force: random rock, random eyes and boxes; whenever a box is
    /// called hidden, lines from eyes over the slack box to points of it all
    /// pass through a rock cell.
    #[test]
    fn hidden_boxes_are_behind_rock() {
        let mut seed = 99u64;
        let mut rand = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 11) as f32 / (1u64 << 53) as f32
        };
        // Lumpy rock: blobs.
        let blobs: Vec<(Vec3, f32)> = (0..40).map(|_| (Vec3::new(rand(), rand(), rand()) * 100.0 - 50.0, rand() * 12.0 + 3.0)).collect();
        let solid = |c: IVec3| blobs.iter().any(|(p, r)| (c.as_vec3() + 0.5).distance(*p) < *r);
        let rock = map(IVec3::splat(-1), IVec3::splat(1), solid);
        let mut checked = 0;
        for round in 0..30 {
            let eye = Vec3::new(rand(), rand(), rand()) * 60.0 - 30.0;
            if solid(eye.floor().as_ivec3()) {
                continue;
            }
            // Still, a little every way, or a long way along one axis.
            let moves = [(Vec3::ZERO, Vec3::ZERO), (Vec3::splat(-0.6), Vec3::splat(0.6)), (Vec3::new(-4.0, -0.3, -0.3), Vec3::new(0.0, 0.3, 0.3))][round % 3];
            let mut cube = DepthCube::new(eye, moves, &rock);
            for _ in 0..200 {
                let c = Vec3::new(rand(), rand(), rand()) * 100.0 - 50.0;
                let h = Vec3::new(rand(), rand(), rand()) * 3.0 + 0.3;
                if !cube.hides(c - h, c + h) {
                    continue;
                }
                checked += 1;
                for k in 0..27 {
                    let pick = |i: usize, axis: usize| [moves.0[axis], (moves.0[axis] + moves.1[axis]) * 0.5, moves.1[axis]][i];
                    let e = eye + Vec3::new(pick(k % 3, 0), pick(k / 3 % 3, 1), pick(k / 9, 2));
                    for m in 0..9 {
                        let t = if m == 8 { c } else { c + h * Vec3::new([-1.0, 1.0][m & 1], [-1.0, 1.0][m >> 1 & 1], [-1.0, 1.0][m >> 2]) * 0.999 };
                        let steps = (e.distance(t) / 0.02) as usize + 1;
                        let blocked = (0..steps).any(|s| solid((e + (t - e) * (s as f32 / steps as f32)).floor().as_ivec3()));
                        assert!(blocked, "round {round}: box {c}±{h} called hidden, but {t} is in sight from {e}");
                    }
                }
            }
        }
        assert!(checked > 100, "only {checked} boxes hidden: the test proves little");
    }
}
