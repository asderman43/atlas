//! The 3D noises of a block read quickly, a row of samples along x at a time.
//!
//! Along a row a gradient noise is, from one lattice point to the next, two straight lines
//! blended by the fade: `lerp(a + b·t, c + d·t, fade(t))`. The lattice's gradients are looked up
//! once a block, blended across z once a plane and across y once a row; a sample then costs a
//! few operations where the noise itself hashes eight corners. The sums are the same, taken in
//! another order, so a value is up to [`NEAR`] off: `fill` keeps what that can't change, and
//! works out the rest exactly.

use super::{caves::{Exact, Field, Fields, Noise, Row, COUNT}, WorldGen};
use crate::{lanes::{flat, flat_mut, on_lanes, Eight, Lanes, Whole}, noise::{fade_of, gradients_of, lattice_seed, LATTICE}};
use atlas_voxel::size::units;

/// How far a value may be from [`perlin3`](crate::noise::perlin3)'s. Worked out: a corner's sum
/// rounds twice (under 2, so 1.5e-7 off), each of three blends adds up to 3.5e-7 (a difference
/// under 4, a product, a sum under 2), so 1.2e-6 in either order, twice that between them. The
/// most seen over 40 million samples is under 5e-7 (`rows_are_near_the_noise`).
pub(super) const NEAR: f32 = 2e-6;

/// Lattice points a table may have: more are not worth making for the samples that ask.
const MOST: usize = 40_000;

/// The samples a block's rows run through: `n` a row at `step` from sample `x0`, heights `ys` in
/// units, planes from sample `z0`.
pub(super) struct Block {
    pub seed: u32,
    pub fields: Fields,
    pub step: i32,
    pub x0: i32,
    pub z0: i32,
    /// Where each group of eight starts in a row.
    pub starts: Vec<usize>,
    pub ys: Vec<f32>,
    /// The heights anything is asked at, as places in `ys`.
    pub asked: std::ops::Range<usize>,
    pub planes: usize,
    tables: [Option<Table>; COUNT],
    /// The plane and the group whose values are asked next.
    pub at: [usize; 2],
}

/// One field's lattice over the block, and its rows; without points where it is worked out
/// sample by sample.
#[derive(Default)]
struct Table {
    /// Lattice points in a row, and with room for whole registers; rows in a plane.
    points: usize,
    wide: usize,
    high: usize,
    /// The gradients, by axis: `x + wide (y + high z)`.
    gradients: [Vec<f32>; 3],
    groups: Vec<Group>,
    /// Per height: the lattice row under it, how far over that it is, and the fade.
    y: Vec<(usize, f32, f32)>,
    /// The plane blended now, from 1, and which plane each row was made in.
    plane: usize,
    made: Vec<usize>,
    /// The gradients blended across z: x's, y's, and z's share of the value.
    blended: [Vec<f32>; 3],
    /// Per height: each lattice point's slope along x, then each one's value.
    lines: Vec<Eight>,
}

/// Where eight samples of a row lie among its lattice points.
struct Group {
    /// The point its lanes count from.
    from: usize,
    /// Per lane: the point before the sample, counted from there, how far past it the sample
    /// is, and the fade there.
    cell: [u32; 8],
    past: [f32; 8],
    fade: [f32; 8],
}

impl Block {
    #[allow(clippy::too_many_arguments)]
    pub fn new(gen: &WorldGen, step: i32, x0: i32, z0: i32, nx: usize, planes: usize, ys: Vec<f32>, asked: std::ops::Range<usize>) -> Block {
        // The last group reaches back over the one before it.
        let starts = (0..nx.div_ceil(8)).map(|g| (8 * g).min(nx - 8)).collect();
        Block { seed: gen.seed, fields: gen.rules.fields, step, x0, z0, starts, ys, asked, planes, tables: Default::default(), at: [0; 2] }
    }

    #[inline(always)]
    fn table<V: Lanes>(&self, field: &Field) -> Table {
        let split = |v: f32| {
            let floor = v.floor();
            (floor as i32, v - floor, fade_of(v - floor))
        };
        let along = |axis: usize, v: f32| split(field.along(axis, v));
        let x = |i: usize| along(0, units(self.x0 + i as i32 * self.step));
        let z = |k: usize| along(2, units(self.z0 + k as i32 * self.step));
        let last = self.starts[self.starts.len() - 1] + 7;
        // Eight samples and the point after them must lie in one register of points.
        let reach = self.starts.iter().map(|&s| x(s + 7).0 - x(s).0).max().unwrap();
        let (x0, z0) = (x(0).0, z(0).0);
        let (y0, y1) = (along(1, self.ys[self.asked.start]).0, along(1, self.ys[self.asked.end - 1]).0);
        let (nx, high, deep) = ((x(last).0 - x0 + 2) as usize, (y1 - y0 + 2) as usize, (z(self.planes - 1).0 - z0 + 2) as usize);
        // All in one register if they fit; else a group's window of eight begins anywhere.
        let wide = if nx <= 8 { 8 } else { (nx + 7).next_multiple_of(8) };
        if reach > 6 || wide * high * deep > MOST {
            return Table::default();
        }
        let mut t = Table { points: nx, wide, high, made: vec![0; self.ys.len()], ..Default::default() };
        t.gradients = [const { Vec::new() }; 3].map(|_: Vec<f32>| vec![0.0; wide * high * deep]);
        let seed = lattice_seed(self.seed + field.salt);
        let mut at = 0;
        for k in 0..deep {
            for j in 0..high {
                let row = LATTICE[1].wrapping_mul((y0 + j as i32) as u32) ^ LATTICE[2].wrapping_mul((z0 + k as i32) as u32) ^ seed;
                for i in (0..wide).step_by(V::N) {
                    let points = V::from_fn(|l| (x0 + (i + l) as i32) as f32).whole();
                    let g = gradients_of::<V>(points.times(V::Whole::all(LATTICE[0])).xor(V::Whole::all(row)));
                    for (to, g) in t.gradients.iter_mut().zip(g) {
                        g.store(&mut to[at..at + V::N]);
                    }
                    at += V::N;
                }
            }
        }
        for &s in &self.starts {
            let from = if nx <= 8 { x0 } else { x(s).0 };
            let lane = |l: usize| x(s + l);
            t.groups.push(Group {
                from: (from - x0) as usize,
                cell: std::array::from_fn(|l| (lane(l).0 - from) as u32),
                past: std::array::from_fn(|l| lane(l).1),
                fade: std::array::from_fn(|l| lane(l).2),
            });
        }
        t.y = self.ys.iter().map(|&y| along(1, y)).map(|(c, past, fade)| ((c - y0).clamp(0, high as i32 - 2) as usize, past, fade)).collect();
        t.blended = [const { Vec::new() }; 3].map(|_: Vec<f32>| vec![0.0; wide * high]);
        t.lines = vec![Eight([0.0; 8]); 2 * wide / 8 * self.ys.len()];
        t
    }
}

/// From `a` to `b` by `t`, near enough.
#[inline(always)]
fn blend<V: Lanes>(a: V, b: V, t: V) -> V {
    (b - a).near_mul_add(t, a)
}

impl Table {
    /// Blends the gradients across z for the plane at lattice plane `k`, `past` it.
    #[inline(always)]
    fn blend<V: Lanes>(&mut self, k: usize, past: f32, fade: f32) {
        let size = self.wide * self.high;
        let (near, far) = (k * size, (k + 1) * size);
        let fade = V::all(fade);
        for i in (0..size).step_by(V::N) {
            let [x, y, z] = &self.gradients;
            let x = blend(V::load(&x[near + i..]), V::load(&x[far + i..]), fade);
            let y = blend(V::load(&y[near + i..]), V::load(&y[far + i..]), fade);
            let z = blend(V::load(&z[near + i..]) * V::all(past), V::load(&z[far + i..]) * V::all(past - 1.0), fade);
            x.store(&mut self.blended[0][i..]);
            y.store(&mut self.blended[1][i..]);
            z.store(&mut self.blended[2][i..]);
        }
    }

    /// Makes the lines of the row at height `j`.
    #[inline(always)]
    fn row<V: Lanes>(&mut self, j: usize) {
        let (cell, past, fade) = self.y[j];
        let wide = self.wide;
        let (slope, value) = flat_mut(&mut self.lines[2 * j * wide / 8..2 * (j + 1) * wide / 8]).split_at_mut(wide);
        let [x, y, z] = self.blended.each_ref().map(|b| b[cell * wide..(cell + 2) * wide].split_at(wide));
        let (past, before, fade) = (V::all(past), V::all(past - 1.0), V::all(fade));
        for i in (0..self.points).step_by(V::N) {
            blend(V::load(&x.0[i..]), V::load(&x.1[i..]), fade).store(&mut slope[i..]);
            let a = V::load(&y.0[i..]).near_mul_add(past, V::load(&z.0[i..]));
            let b = V::load(&y.1[i..]).near_mul_add(before, V::load(&z.1[i..]));
            blend(a, b, fade).store(&mut value[i..]);
        }
    }
}

on_lanes! {
    /// Reads a field at `heights`, counted from `first`, of the plane and group `block` is at, having made its rows
    /// there, and its table and plane, if they aren't yet. Whether it has a table.
    #[inline(never)]
    pub(super) fn read(block: &mut Block, field: usize, first: usize, heights: &[u32], to: &mut [Eight]) -> bool = read_on
}

#[inline(always)]
fn read_on<V: Lanes>(block: &mut Block, field: usize, first: usize, heights: &[u32], to: &mut [Eight]) -> bool {
    let ([k, g], f) = (block.at, block.fields[field]);
    if heights.is_empty() {
        return true;
    }
    debug_assert!(heights.iter().all(|j| block.asked.contains(&(first + *j as usize))), "{heights:?} of {:?}", block.asked);
    if block.tables[field].is_none() {
        block.tables[field] = Some(block.table::<V>(&f));
    }
    let t = block.tables[field].as_mut().unwrap();
    if t.wide == 0 {
        return false;
    }
    if t.plane != k + 1 {
        let first = f.along(2, units(block.z0)).floor();
        let z = f.along(2, units(block.z0 + k as i32 * block.step));
        let past = z - z.floor();
        t.blend::<V>((z.floor() - first) as usize, past, fade_of(past));
        t.plane = k + 1;
    }
    for &j in heights {
        let j = first + j as usize;
        if t.made[j] != k + 1 {
            t.row::<V>(j);
            t.made[j] = k + 1;
        }
    }
    let g = &t.groups[g];
    let cell = V::Whole::load(&g.cell);
    let next = cell.plus(V::Whole::all(1));
    let (past, fade) = (V::load(&g.past), V::load(&g.fade));
    let before = past - V::all(1.0);
    for (to, &j) in to.iter_mut().zip(heights) {
        let row = &flat(&t.lines[2 * (first + j as usize) * t.wide / 8..][..2 * t.wide / 8])[g.from..];
        let slope: &[f32; 8] = row[..8].try_into().unwrap();
        let value: &[f32; 8] = row[t.wide..t.wide + 8].try_into().unwrap();
        let a = V::look(slope, cell).near_mul_add(past, V::look(value, cell));
        let b = V::look(slope, next).near_mul_add(before, V::look(value, next));
        blend(a, b, fade).store(&mut to.0);
    }
    true
}

impl<V: Lanes> Noise<V> for Block {
    const SLACK: f32 = NEAR;

    #[inline(always)]
    fn read(&mut self, field: usize, at: (V, V), first: usize, rows: &[Row<V>], list: &[u32], to: &mut [Eight]) {
        if !read(self, field, first, list, to) {
            Noise::<V>::read(&mut Exact { seed: self.seed, fields: &self.fields }, field, at, first, rows, list, to);
        }
    }
}
