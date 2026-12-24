//! The walk that looks back by turns ([`super::back`]), a row of samples at a time.
//!
//! Whose turn it is to step aside hangs on how deep a sample lies alone, so in a row the
//! samples that do lie past one place, and those that don't before it: a row is the row
//! before it, some of it shifted by one. Where lines run along the row, what is reached
//! runs on through it as far as there is air, a carry through the word.

use bevy_math::prelude::*;

use atlas_voxel::APRON;

use super::{super::{grid::Found, Meta, CELLS}, walk::{near_to_far, Tree}, Eyes, Fan, For, Here};

const N: i32 = CELLS as i32;
/// A row's own samples; bit 0 and bit 61 are those just outside.
const OWN: u64 = ((1 << CELLS) - 1) << 1;
const SIDE: usize = CELLS + 2;

pub(super) enum Lit {
    None,
    All,
    Some(Box<[u64]>),
}

fn at(y: i32, z: i32) -> usize {
    (y + 1) as usize + SIDE * (z + 1) as usize
}

/// The turns of a sample `depth` deep, for each axis (as `back::one_of`); all half-way with
/// `off` under 0: to the nearest sample.
fn turns(depth: i32, off: f32) -> Vec3 {
    if off < 0.0 {
        return Vec3::splat(0.5);
    }
    let turn = |k: f32| (depth as f32 * k + off).rem_euclid(1.0).clamp(1e-3, 1.0 - 1e-3);
    Vec3::new(turn(0.754_877_7), turn(0.569_840_3), turn(0.618_034))
}

/// The bits of samples `from..` up, or `..=to`.
fn up_from(from: f32) -> u64 {
    let f = from.ceil().clamp(0.0, N as f32) as u32;
    OWN & (u64::MAX << (f + 1))
}

fn down_to(to: f32) -> u64 {
    let t = to.floor().clamp(-1.0, N as f32 - 1.0) as i32;
    OWN & !(u64::MAX << (t + 2))
}

/// Whether a sample `d` from the eye steps aside, `far` along and turn `t`.
fn aside(d: f32, far: f32, t: f32) -> bool {
    d.abs() > 0.5 && if d > 0.0 { d > (1.0 - t) * far } else { -d >= t * far }
}

/// Runs `lit` on through `air`, up or down the row.
fn run_up(mut lit: u64, mut air: u64) -> u64 {
    for s in [1, 2, 4, 8, 16, 32] {
        lit |= air & (lit << s);
        air &= air << s;
    }
    lit
}

fn run_down(mut lit: u64, mut air: u64) -> u64 {
    for s in [1, 2, 4, 8, 16, 32] {
        lit |= air & (lit >> s);
        air &= air >> s;
    }
    lit
}

impl<M: Meta> Fan<M> {
    /// A pass by a walk that looks back: from the eye, and each third from near it.
    /// And `aimed` lines, as [`Fan::look`] sends them.
    /// `nearest`: each step to the nearest sample, not by turns.
    pub fn walk_swift(&mut self, eyes: Eyes, now: f32, aimed: usize, nearest: bool) {
        self.look(eyes, now, aimed);
        if self.in_rock(eyes.now) {
            return;
        }
        self.walks += 1;
        if self.walks % 3 != 0 {
            self.swift_from(eyes.now, now, For::Sight, nearest);
            return;
        }
        let way = self.place(eyes);
        if self.line(eyes.now, way.normalize_or(Vec3::Y), way.length() + 1.0, now, For::Way) {
            self.swift_from(eyes.now + way, now, For::Near, nearest);
        }
    }

    fn swift_from(&mut self, eye: Vec3, now: f32, what: For, nearest: bool) {
        self.turned = if nearest { -1.0 } else { self.random() };
        let (lit, met, asked) = self.swift(eye);
        self.tests = lit.iter().filter(|l| matches!(l, Lit::Some(_))).count();
        for id in 0..self.keys.len() {
            let key = self.keys[id];
            if asked[id] {
                self.asked.insert(key, now);
            }
            if met[id] && matches!(self.here[id], Here::Surface(..)) {
                let to = (key.min() + key.size() / 2).as_vec3();
                self.meet(id, to, (to - eye).normalize_or(Vec3::Y), now, what);
            }
        }
    }

    pub(super) fn swift(&mut self, eye: Vec3) -> (Vec<Lit>, Vec<bool>, Vec<bool>) {
        if self.tree.is_none() {
            self.tree = Some(Tree::new(&self.keys));
        }
        let n = self.keys.len();
        let mut lit: Vec<Lit> = (0..n).map(|_| Lit::None).collect();
        let (mut met, mut asked) = (vec![false; n], vec![false; n]);
        for id in near_to_far(self.tree.as_ref().unwrap(), eye) {
            lit[id] = self.swift_through(id, eye, &lit, &mut met, &mut asked);
        }
        (lit, met, asked)
    }

    fn swift_through(&self, id: usize, eye: Vec3, before: &[Lit], met: &mut [bool], asked: &mut [bool]) -> Lit {
        let (key, here) = (self.keys[id], &self.here[id]);
        let cell = key.step() as f32;
        let from = key.min().as_vec3() - self.grid.origin.as_vec3();
        let lo = (key.min().as_vec3() - eye) / cell;
        let find = |s: Vec3| self.grid.find(from + s * cell, key.level);
        // Which side of the chunk the eye is on, and the samples just outside there.
        let dir = [0, 1, 2].map(|a| if lo[a] > 0.0 { 1 } else if lo[a] + N as f32 <= 0.0 { -1 } else { 0 });
        let edge = dir.map(|d| if d == 1 { -1 } else { N });
        let range = |a: usize| (if dir[a] == 1 { -1 } else { 0 }, if dir[a] == -1 { N } else { N - 1 });
        let home = dir == [0; 3];
        let mut r = vec![0u64; SIDE * SIDE].into_boxed_slice();
        let ((x0, x1), (y0, y1), (z0, z1)) = (range(0), range(1), range(2));
        let (mut any, mut all) = (false, true);
        let whole = (u64::MAX >> (63 - (x1 - x0))) << (x0 + 1);
        if dir[1] != 0 {
            for z in z0..=z1 {
                let w = self.row_before(edge[1], z, x0, x1, from, cell, key.level, before);
                r[at(edge[1], z)] = w;
                (any, all) = (any | (w != 0), all & (w == whole));
            }
        }
        if dir[2] != 0 {
            for y in y0..=y1 {
                let w = self.row_before(y, edge[2], x0, x1, from, cell, key.level, before);
                r[at(y, edge[2])] = w;
                (any, all) = (any | (w != 0), all & (w == whole));
            }
        }
        if dir[0] != 0 {
            let bit = 1u64 << (edge[0] + 1);
            // By the chunks across: each as far as it goes.
            let mut z = 0;
            while z < N {
                let (mut y, mut deep) = (0, N);
                while y < N {
                    let s = Vec3::new(edge[0] as f32, y as f32, z as f32);
                    let Some(f) = find(s) else {
                        r[at(y, z)] |= bit;
                        any = true;
                        (y, deep) = (y + 1, deep.min(z + 1));
                        continue;
                    };
                    let past = |a: usize| (((f.lo[a] + f.size - from[a]) / cell).ceil() as i32).min(N);
                    let (ye, ze) = (past(1).max(y + 1), past(2).max(z + 1));
                    deep = deep.min(ze);
                    match &before[f.id] {
                        Lit::None => all = false,
                        Lit::All => {
                            any = true;
                            (z..ze).for_each(|z| (y..ye).for_each(|y| r[at(y, z)] |= bit));
                        }
                        Lit::Some(rows) => {
                            let scale = CELLS as f32 / f.size;
                            let place = |a: usize, v: i32| (((from[a] + v as f32 * cell - f.lo[a]) * scale).round() as i32).clamp(0, N - 1);
                            let x = place(0, edge[0]) + 1;
                            for z in z..ze {
                                let tz = place(2, z);
                                for y in y..ye {
                                    if rows[at(place(1, y), tz)] >> x & 1 != 0 {
                                        r[at(y, z)] |= bit;
                                        any = true;
                                    } else {
                                        all = false;
                                    }
                                }
                            }
                        }
                    }
                    y = ye;
                }
                z = deep.max(z + 1);
            }
        }
        if !home && !any {
            return Lit::None;
        }
        let rock = match here {
            Here::Air if all && !home => return Lit::All,
            Here::Air => None,
            Here::Surface(m, ..) => m.rows(),
            Here::Unknown => {
                asked[id] = true;
                return Lit::None;
            }
            Here::Rock => Some(vec![u64::MAX; 64 * 64].into()),
        };
        let rock_row = |y: i32, z: i32| rock.as_ref().map_or(0, |r: &Box<[u64]>| (r[(y as usize + APRON) + 64 * (z as usize + APRON)] >> APRON << 1) & OWN);
        // Where lines run along the rows: which samples step aside, by row.
        let turn = |axis: usize| -> [Vec3; CELLS] { std::array::from_fn(|v| turns(key.index[axis].wrapping_mul(N) + v as i32, self.turned)) };
        let [tx, ty, tz] = [turn(0), turn(1), turn(2)];
        // Worked out when a row first asks: most rows of most chunks don't.
        let mut steps = [[u64::MAX; CELLS]; 2];
        let mut step = |axis: usize, v: i32| -> u64 {
            let w = &mut steps[axis - 1][v as usize];
            if *w == u64::MAX {
                let d = lo[axis] + v as f32;
                let mut bits = [0u8; CELLS];
                for x in 0..CELLS {
                    let (far, t) = ((lo.x + x as f32).abs(), tx[x][axis]);
                    bits[x] = (if d > 0.0 { d > (1.0 - t) * far } else { -d >= t * far }) as u8;
                }
                *w = if d.abs() > 0.5 { bits.iter().enumerate().fold(0, |w, (x, b)| w | (*b as u64) << (x + 1)) } else { 0 };
            }
            *w
        };
        let near = |axis: usize| {
            let e = (-lo[axis]).round().clamp(0.0, N as f32 - 1.0) as i32;
            let mut v: [i32; CELLS] = std::array::from_fn(|i| i as i32);
            if e == N - 1 {
                v.reverse();
            } else if e != 0 {
                v.sort_by_key(|s| (s - e).abs());
            }
            v
        };
        let layer = |axis: usize| if dir[axis] == 1 { 0 } else if dir[axis] == -1 { N - 1 } else { -9 };
        let x_layer = if dir[0] == 0 { 0 } else { 1u64 << (layer(0) + 1) };
        let (mut own, mut some, mut full) = (met[id], false, true);
        for z in near(2) {
            let dz = lo.z + z as f32;
            let zt = z - dz.signum() as i32;
            for y in near(1) {
                let dy = lo.y + y as f32;
                let yt = y - dy.signum() as i32;
                let (rock, here_row) = (rock_row(y, z), at(y, z));
                let edge_bits = r[here_row];
                let far = dy.abs().max(dz.abs());
                let beside = |y: i32, z: i32| if (-1..=N).contains(&y) && (-1..=N).contains(&z) { r[at(y, z)] } else { 0 };
                let (a, b, c) = (beside(yt, z), beside(y, zt), beside(yt, zt));
                if far > 1.0 {
                    // Dark before it: dark. All lit before it and at its end, and air: lit.
                    if a | b | c | edge_bits == 0 {
                        full = false;
                        continue;
                    }
                    let ends = OWN | if dir[0] == 0 { 0 } else { 1 << (edge[0] + 1) };
                    if dir[0] != 0 && rock == 0 && a & b & c & ends == ends && edge_bits & ends & !OWN != 0 {
                        r[here_row] = edge_bits | OWN;
                        some = true;
                        own |= y > 0 && rock_row(y - 1, z) != 0;
                        continue;
                    }
                }
                // Lines that run most along the row, away from the eye up it and down it.
                let (up, down) = (up_from(far - lo.x), down_to(-far - lo.x) & !up_from(far - lo.x));
                let mid = OWN & !up & !down;
                let mut lit = 0u64;
                if mid != 0 {
                    // From one row before: which, and what of it from one sample aside.
                    let along_y = dy.abs() >= dz.abs();
                    let t = if along_y { ty[y as usize] } else { tz[z as usize] };
                    let (yb, zb) = if along_y { (yt, if aside(dz, far, t.z) { zt } else { z }) } else { (if aside(dy, far, t.y) { yt } else { y }, zt) };
                    if (-1..=N).contains(&yb) && (-1..=N).contains(&zb) {
                        let p = r[at(yb, zb)];
                        if p != 0 {
                            // The first past the place where they step aside, not on it.
                            let place = ((1.0 - t.x) * far).max(0.5) - lo.x;
                            let right = up_from(place) & !if place == place.ceil() { up_from(place) & down_to(place) } else { 0 };
                            let place = -(t.x * far).max(0.5) - lo.x;
                            let left = down_to(place) & !if t.x * far <= 0.5 && place == place.floor() { up_from(place) & down_to(place) } else { 0 };
                            lit = ((p & !right & !left) | (p << 1 & right) | (p >> 1 & left)) & mid;
                        }
                    }
                }
                // Beside the eye there is nothing between.
                if far <= 1.0 {
                    lit |= up_from(-1.0 - lo.x) & down_to(1.0 - lo.x);
                }
                if up | down != 0 {
                    let (sy, sz) = (step(1, y), step(2, z));
                    let of = |a: u64, b: u64, c: u64| (a & sy & !sz) | (b & !sy & sz) | (c & sy & sz);
                    lit |= of(a << 1, b << 1, c << 1) & up | of(a >> 1, b >> 1, c >> 1) & down;
                    let along = !sy & !sz;
                    let start = (lit & !rock) | edge_bits;
                    if start != 0 {
                        // As far as there is air, and the rock it ends at.
                        let on = run_up(start, along & up & !rock);
                        lit |= on & up | (on << 1) & along & up;
                        let on = run_down(start, along & down & !rock);
                        lit |= on & down | (on >> 1) & along & down;
                    }
                }
                let (hit, new) = (lit & rock, lit & !rock & OWN);
                r[here_row] = edge_bits | new;
                some |= new != 0;
                full &= new == OWN;
                if !own && y > 0 && new != 0 {
                    // The mesh stands up to a cell over a sample.
                    own = new & rock_row(y - 1, z) != 0;
                }
                if hit != 0 {
                    let outer = if y == layer(1) || z == layer(2) { u64::MAX } else { x_layer };
                    own |= hit & !outer != 0;
                    let out = hit & outer;
                    if out != 0 {
                        // Between two chunks of a level the surface is the one before's.
                        let x = if out & x_layer != 0 { layer(0) } else { out.trailing_zeros() as i32 - 1 };
                        let mut s = Vec3::new(x as f32, y as f32, z as f32);
                        if y == layer(1) {
                            s.y = edge[1] as f32;
                        } else if z == layer(2) {
                            s.z = edge[2] as f32;
                        } else {
                            s.x = edge[0] as f32;
                        }
                        match find(s) {
                            Some(f) => {
                                met[f.id] = true;
                                own |= f.level != key.level;
                            }
                            None => own = true,
                        }
                    }
                }
            }
        }
        met[id] |= own;
        if !some {
            Lit::None
        } else if full {
            Lit::All
        } else {
            Lit::Some(r)
        }
    }

    /// The samples `x0..=x1` of a row just outside a chunk, from the chunks there.
    #[allow(clippy::too_many_arguments)]
    fn row_before(&self, y: i32, z: i32, x0: i32, x1: i32, from: Vec3, cell: f32, level: u8, before: &[Lit]) -> u64 {
        let (mut out, mut x) = (0u64, x0);
        let mut last: Option<Found> = None;
        while x <= x1 {
            let s = from + Vec3::new(x as f32, y as f32, z as f32) * cell;
            let Some(f) = self.grid.find(s, last.map_or(level, |l| l.level)) else {
                // Out of the world, where all is open.
                out |= 1 << (x + 1);
                x += 1;
                continue;
            };
            last = Some(f);
            let end = ((((f.lo.x + f.size - from.x) / cell).ceil() as i32) - 1).clamp(x, x1);
            let these = (u64::MAX >> (63 - (end - x))) << (x + 1);
            match &before[f.id] {
                Lit::None => {}
                Lit::All => out |= these,
                Lit::Some(rows) => {
                    let scale = CELLS as f32 / f.size;
                    let place = |a: usize, w: f32| (((w - f.lo[a]) * scale).round() as i32).clamp(0, N - 1);
                    let w = rows[at(place(1, s.y), place(2, s.z))];
                    if w != 0 {
                        if f.level == level {
                            let off = x - place(0, s.x);
                            out |= (if off >= 0 { (w & OWN) << off } else { (w & OWN) >> -off }) & these;
                        } else {
                            for x in x..=end {
                                out |= (w >> (place(0, from.x + x as f32 * cell) + 1) & 1) << (x + 1);
                            }
                        }
                    }
                }
            }
            x = end + 1;
        }
        out
    }
}
