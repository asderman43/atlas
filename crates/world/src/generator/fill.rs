//! Filling a block with samples: eight columns at a time, from the bottom up.
//!
//! The rules (`caves.rs`) are carved with noises read quickly ([`Block`]), a little off. Nearly
//! always that can't change the sample: its density is a whole number and its material a choice.
//! Where it might ([`Row::doubt`], or too near to where a density rounds), the sample is
//! worked out again exactly, by itself ([`WorldGen::sample_alone`]): so every sample is the one
//! that function gives, whatever the processor (`proofs_change_no_sample`).

use super::{
    caves::{carve, Below, Exact, Lists, Noise, Row, Rows, MOSS_FIELD, TOGETHER},
    cones::{cell_of, formations, most_inside, Cones, Formations, Wanted},
    params,
    rows::Block,
    shape::step as smooth,
    *,
};
use crate::lanes::{on_lanes, Eight, Lanes, Whole};
use atlas_voxel::{size::PER_UNIT, CROSSING, RAMP};

/// How far a density's sum may round off, where no quickly read noise went into it.
const ROUNDING: f32 = 3e-5;

/// Stands for a distance that has to be worked out exactly to know its side.
const UNSURE: f32 = f32::MAX;

/// A line of columns, filled eight at a time.
struct Line<'a> {
    columns: &'a [Column],
    /// Where each stands.
    xs: &'a [f32],
    zs: &'a [f32],
    /// The first sample's place in the block, for each column.
    first: &'a [usize],
    y0: i32,
    ny: usize,
    /// From a sample to the one over it.
    up: usize,
}

impl Line<'_> {
    /// The samples of eight columns from `start`, lying `together`, at height `j` (from 1), by
    /// their codes.
    #[inline(always)]
    fn put<V: Lanes>(&self, codes: V, start: usize, j: usize, together: bool, out: &mut [Sample]) {
        let up = self.up * (j - 1);
        if together {
            return codes.store_samples(&mut out[self.first[start] + up..][..8]);
        }
        let mut v = [Sample::AIR; 8];
        codes.store_samples(&mut v);
        for (i, v) in v.into_iter().enumerate() {
            out[self.first[start + i] + up] = v;
        }
    }
}

/// The formations of the block's cells, looked for where a cave needs them.
struct Forms {
    from: IVec2,
    wide: usize,
    /// By cell; none at steps with a cell a sample or fewer.
    cells: Vec<Option<Formations>>,
    /// Nothing is asked higher.
    limit: f32,
}

impl Forms {
    fn of_block(columns: &Columns, limit: f32) -> Forms {
        let from = cell_of(columns.origin.as_vec2() * VOXEL);
        let size = cell_of((columns.origin + IVec2::new(columns.n[0] as i32 - 1, columns.n[1] as i32 - 1) * columns.step).as_vec2() * VOXEL) - from + 1;
        let kept = units(columns.step) * 2.0 <= FORM_CELL;
        let cells = if kept { vec![None; (size.x * size.y) as usize] } else { Vec::new() };
        Forms { from, wide: size.x as usize, cells, limit }
    }

    /// Those of the cells of the columns at `at` whose lanes are in `need`, where they are
    /// `wanted`.
    #[inline(never)]
    fn of(&mut self, gen: &WorldGen, at: impl Fn(usize) -> Vec2, need: u32, wanted: &Wanted) -> [Formations; 8] {
        let mut out = [Formations::default(); 8];
        let lanes = || (0..8).filter(|i| need >> i & 1 != 0);
        let mut cells = [IVec2::ZERO; 8];
        let mut n = 0;
        if self.cells.is_empty() {
            for (i, c) in cells.iter_mut().enumerate() {
                *c = cell_of(at(i));
            }
            // (None for lanes not in need: they are wanted nowhere.)
            return formations(gen, &cells, 8, wanted);
        }
        let place = |c: IVec2| (c.x - self.from.x) as usize + self.wide * (c.y - self.from.y) as usize;
        for c in lanes().map(|i| cell_of(at(i))) {
            if self.cells[place(c)].is_none() && !cells[..n].contains(&c) {
                cells[n] = c;
                n += 1;
            }
        }
        if n > 0 {
            for (f, c) in formations(gen, &cells, n, &Wanted::up_to(self.limit)).into_iter().zip(cells).take(n) {
                self.cells[place(c)] = Some(f);
            }
        }
        for i in lanes() {
            out[i] = self.cells[place(cell_of(at(i)))].unwrap();
        }
        out
    }
}

/// The material codes of [`Material`], as numbers.
const DIRT: f32 = Material::Dirt as u8 as f32;
const STONE: f32 = Material::Stone as u8 as f32;
const DEEP: f32 = Material::DeepStone as u8 as f32;
const GRAVEL: f32 = Material::Gravel as u8 as f32;
const MOSSY: f32 = Material::Moss as u8 as f32;

/// How deep under the surface a column's top turns to dirt, and to stone (never: infinite).
fn layers(ground: &params::Ground, top: Material) -> (f32, f32) {
    match top {
        Material::Grass => ground.soil,
        Material::Dirt => (f32::INFINITY, ground.dirt_depth),
        Material::Sand | Material::Gravel => (f32::INFINITY, ground.sand_depth),
        Material::Snow => (f32::INFINITY, ground.snow_depth),
        _ => (f32::INFINITY, f32::INFINITY),
    }
}

/// How much further apart samples `step` apart are than a unit.
fn coarser_by(step: i32) -> f32 {
    (units(step) - 1.0).max(0.0)
}

on_lanes! {
    /// The samples over `columns`, `ny` of them up from `y0` at the
    /// columns' step, X-major (`x + nx · (y + ny · z)`).
    pub(super) fn fill(gen: &WorldGen, columns: &Columns, y0: i32, ny: usize) -> Vec<Sample> = fill_on
}

#[inline(always)]
pub(super) fn fill_on<V: Lanes>(gen: &WorldGen, columns: &Columns, y0: i32, ny: usize) -> Vec<Sample> {
    let [nx, nz] = columns.n;
    let step = columns.step;
    let mut out = vec![Sample::AIR; nx * ny * nz];
    if ny == 0 {
        return out;
    }
    // Rock is rough, and mouths open, to this far over the ground and under it.
    let least = columns.columns.iter().fold(1.0f32, |s, c| s.min(c.scale));
    let band = (gen.params().ground.cliff_roughness + 2.0 * units(step)) / least * 1.001 + 1.0;
    let mut forms = Forms::of_block(columns, columns.max + band);
    let mut room = Room::<V>::default();
    let x = |i: usize| units(columns.origin.x + i as i32 * step);
    let z = |k: usize| units(columns.origin.y + k as i32 * step);
    if nx >= 8 {
        let xs: Vec<f32> = (0..nx).map(x).collect();
        // A height under the block and one over it: what is beside a cave's wall there.
        let ys: Vec<f32> = (-1..=ny as i32).map(|j| units(y0 + j * step)).collect();
        // Nothing asks for a noise higher, or below the deep caves.
        let asked = ys.partition_point(|y| *y < DEEP_FLOOR.min(columns.min - band)).min(ys.len() - 1)..ys.partition_point(|y| *y <= columns.max + band).max(1);
        let mut rows = Block::new(gen, step, columns.origin.x, columns.origin.y, nx, nz, ys, asked);
        let mut zs = vec![0.0; nx];
        let mut first = vec![0; nx];
        for k in 0..nz {
            zs.fill(z(k));
            first.iter_mut().enumerate().for_each(|(i, f)| *f = i + nx * ny * k);
            let line = Line { columns: &columns.columns[nx * k..nx * (k + 1)], xs: &xs, zs: &zs, first: &first, y0, ny, up: nx };
            for g in 0..rows.starts.len() {
                let start = rows.starts[g];
                rows.at = [k, g];
                group::<V, _>(gen, &line, start, step, &mut rows, &mut forms, &mut room, &mut out);
            }
        }
        settle(gen, step, &room.doubts, &mut forms, &mut out);
        return out;
    }
    // A thin block: its columns one after another, as they come.
    let n = nx * nz;
    if n < 8 {
        return gen.fill_proving(columns, y0, ny, false);
    }
    let xs: Vec<f32> = (0..n).map(|c| x(c % nx)).collect();
    let zs: Vec<f32> = (0..n).map(|c| z(c / nx)).collect();
    let first: Vec<usize> = (0..n).map(|c| c % nx + nx * ny * (c / nx)).collect();
    let line = Line { columns: &columns.columns, xs: &xs, zs: &zs, first: &first, y0, ny, up: nx };
    let mut exact = Exact::of(gen);
    for g in 0..n.div_ceil(8) {
        group::<V, _>(gen, &line, (8 * g).min(n - 8), step, &mut exact, &mut forms, &mut room, &mut out);
    }
    settle(gen, step, &room.doubts, &mut forms, &mut out);
    out
}

/// What a group of columns needs beside its samples, kept from one to the next.
struct Room<V: Lanes> {
    rows: Vec<Row<V>>,
    lists: Lists,
    /// Per height, from one under the block.
    distances: Vec<Eight>,
    /// Heights, and the lanes there that are a cave's wall, and the noise of its moss.
    walls: Vec<u32>,
    lanes: Vec<u32>,
    /// Those rows' densities and materials so far.
    were: Vec<[Eight; 2]>,
    moss: Vec<Eight>,
    /// Per height, the lanes that have to be worked out exactly.
    doubted: Vec<u8>,
    /// Of the whole block: the samples that have to be worked out exactly.
    doubts: Vec<Doubt>,
}

/// A sample to work out exactly: its place in the block, its column, and where it is.
struct Doubt {
    place: usize,
    column: Column,
    at: Vec3,
}

impl<V: Lanes> Default for Room<V> {
    fn default() -> Self {
        Room { rows: Vec::new(), lists: Lists::default(), distances: Vec::new(), walls: Vec::new(), lanes: Vec::new(), were: Vec::new(), moss: Vec::new(), doubted: Vec::new(), doubts: Vec::new() }
    }
}

/// Fills [`Lanes::N`] columns from `start` on. What it can't be sure of is left to [`settle`].
#[inline(always)]
#[allow(clippy::too_many_arguments)]
fn group<V: Lanes, N: Noise<V>>(gen: &WorldGen, line: &Line, start: usize, step: i32, noise: &mut N, forms: &mut Forms, room: &mut Room<V>, out: &mut [Sample]) {
    let all = V::all;
    let (ground, moss_from) = (&gen.params().ground, gen.params().caves.moss_rarity);
    let (zero, s) = (all(0.0), units(step));
    let margin = 2.0 * s;
    let columns = &line.columns[start..start + V::N];
    let below = Below::<V>::of(columns);
    let (x, z) = (V::load(&line.xs[start..]), V::load(&line.zs[start..]));
    let tops = V::from_fn(|i| columns[i].top as u8 as f32);
    let dirt = V::from_fn(|i| layers(ground, columns[i].top).0);
    let stone = V::from_fn(|i| layers(ground, columns[i].top).1);
    let together = V::N == 8 && line.first[start + 7] == line.first[start] + 7;
    let height = |j: usize| units(line.y0 + (j as i32 - 1) * step);
    let Room { rows, lists, distances, walls, lanes, were, moss, doubted, doubts } = room;
    walls.clear();
    lanes.clear();
    were.clear();
    rows.clear();
    // The samples up to where all eight are in the air for good: there they are air, and the
    // top's material.
    let sky = -(all(ground.cliff_roughness) * below.rock + all(margin));
    for j in 0..line.ny + 2 {
        let y = height(j);
        let depth = below.height - all(y);
        let distance = depth * below.scale;
        if y >= 0.0 && V::bits(distance.le(sky)) == (1 << V::N) - 1 {
            break;
        }
        rows.push(Row::new(all(y), depth, distance));
    }
    for j in rows.len().max(1)..=line.ny {
        for (i, c) in columns.iter().enumerate() {
            out[line.first[start + i] + line.up * (j - 1)] = Sample::new(0, c.top);
        }
    }
    if rows.is_empty() {
        return;
    }
    distances.clear();
    distances.resize(rows.len() + 1, Eight([-1.0; 8]));
    doubted.clear();
    doubted.resize(rows.len(), 0);
    for (i, rows) in rows.chunks_mut(TOGETHER).enumerate() {
        carve(gen.params(), &below, &mut Rows { x, z, margin, first: i * TOGETHER, rows, room: lists }, noise);
    }
    // What stands in the caves: only where a sample is carved further than one there could reach.
    let mut cones = None;
    if V::any(below.deep.gt(zero)) {
        let reach = V::from_fn(|i| most_inside(gen, Vec2::new(line.xs[start + i], line.zs[start + i])));
        let (mut need, mut wanted) = (0, Wanted::nowhere());
        for (j, c) in rows.iter().enumerate() {
            let near = V::bits(V::and(below.deep.gt(zero), V::and(c.distance.lt(c.base), c.distance.lt(reach + c.error))));
            if near != 0 {
                need |= near;
                wanted.at(height(j), near);
            }
        }
        if need != 0 {
            cones = Some(Cones::<V>::of(&forms.of(gen, |i| Vec2::new(line.xs[start + i], line.zs[start + i]), need, &wanted)));
        }
    }
    for (j, c) in rows.iter_mut().enumerate() {
        let (y, depth) = (height(j), c.depth);
        let mut formed = zero.lt(zero);
        if let Some(cones) = cones.as_ref().filter(|c| c.from <= y && y <= c.to) {
            let carved = c.distance;
            let near = V::and(below.deep.gt(zero), carved.lt(c.base));
            for k in 0..3 {
                let (on, inside) = cones.inside(k, x, y, z);
                let on = V::and(on, near);
                if V::any(on) {
                    c.doubt = V::or(c.doubt, V::and(on, (inside - carved).abs().le(c.error)));
                    c.distance = V::pick(on, c.distance.max(inside), c.distance);
                }
            }
            formed = carved.lt(c.distance);
        }
        let distance = c.distance;
        // Which side it is on, for the samples under and over it.
        let unsure = V::or(c.doubt, distance.abs().le(c.error));
        V::pick(unsure, all(UNSURE), distance).store(&mut distances[j].0);
        if j == 0 || j > line.ny {
            continue;
        }

        // Density: as `density_from_distance`, away from where it rounds.
        let t = all(CROSSING) + distance / all(s) * all(RAMP);
        let up = t + all(0.5);
        let whole = up.floor();
        let off = c.error * all(RAMP / s) + all(ROUNDING);
        let past = up - whole;
        let rounds = V::or(past.lt(off), (all(1.0) - past).lt(off));
        let matters = V::and(t.gt(zero), t.lt(all(255.0)));
        let mut doubt = V::or(c.doubt, V::and(matters, rounds));
        let density = whole.max(zero).min(all(255.0));

        // Material: layers by depth, deep stone low down.
        let layer = depth - all(coarser_by(step));
        let mut material = V::pick(layer.gt(stone), all(STONE), V::pick(layer.gt(dirt), all(DIRT), tops));
        if y < ground.deep_stone + ground.deep_stone_blend {
            let t = smooth(ground.deep_stone + ground.deep_stone_blend, ground.deep_stone - ground.deep_stone_blend, y);
            let is_deep = if t >= 1.0 {
                zero.le(zero)
            } else {
                let h = (x * all(PER_UNIT)).whole().xor(V::Whole::all(((y * PER_UNIT) as i32 as u32).wrapping_mul(0x9e37_79b9) ^ gen.seed)).xor((z * all(PER_UNIT)).whole().times(V::Whole::all(0x85eb_ca6b)));
                (V::of(crate::noise::hash_of(h).shr::<8>()) / all((1u32 << 24) as f32)).lt(all(t))
            };
            // (Not in the air over the ground: the samples left out up there have the top's material.)
            let is_deep = V::and(is_deep, zero.lt(depth));
            let turned = V::pick(V::and(is_deep, V::and(all(STONE).le(material), material.le(all(STONE)))), all(DEEP), material);
            material = V::pick(formed, material, turned);
        }
        // A cave's wall: its floor and moss, once the sample over it is known.
        if V::any(distance.lt(c.base)) {
            let dug = c.base - all(1e-3);
            let error = c.error;
            let deep_enough = all(4.0 + s).le(depth);
            let wall = V::and(V::and(distance.lt(dug), deep_enough), V::and(distance.gt(zero), distance.le(all(margin))));
            let edge = V::or((distance - dug).abs().le(error), (distance - all(margin)).abs().le(error));
            doubt = V::or(doubt, V::and(V::and(edge, deep_enough), zero.lt(error)));
            let wall = V::bits(wall) & !V::bits(formed);
            if wall != 0 {
                walls.push(j as u32);
                lanes.push(wall);
                let mut was = [Eight([0.0; 8]); 2];
                density.store(&mut was[0].0);
                material.store(&mut was[1].0);
                were.push(was);
            }
        }
        doubted[j] = V::bits(doubt) as u8;
        line.put::<V>(density + material * all(256.0), start, j, together, out);
    }
    moss.resize(walls.len().max(moss.len()), Eight([0.0; 8]));
    noise.read(MOSS_FIELD, (x, z), 0, rows, walls, moss);
    for (i, &j) in walls.iter().enumerate() {
        let (j, moss, wall) = (j as usize, V::load(&moss[i].0), lanes[i]);
        // Gravel or moss where it is open over it, moss on walls too but not on ceilings.
        let (above, under) = (V::load(&distances[j + 1].0), V::load(&distances[j - 1].0));
        let mossy = moss.gt(all(moss_from));
        let near = V::or((moss - all(moss_from)).abs().lt(all(N::SLACK)), V::or(all(UNSURE).le(above), all(UNSURE).le(under)));
        doubted[j] |= (V::bits(near) & wall) as u8;
        let [density, was] = were[i];
        let was = V::load(&was.0);
        let side = V::pick(V::and(mossy, under.gt(zero)), all(MOSSY), was);
        let material = V::pick(above.le(zero), V::pick(mossy, all(MOSSY), all(GRAVEL)), side);
        let on = V::from_fn(|i| (wall >> i & 1) as f32).gt(zero);
        line.put::<V>(V::load(&density.0) + V::pick(on, material, was) * all(256.0), start, j, together, out);
    }
    let place = |i: usize, j: usize| line.first[start + i] + line.up * (j - 1);
    for (j, lanes) in doubted.iter().enumerate().filter(|d| *d.1 != 0) {
        for i in (0..V::N).filter(|i| lanes >> i & 1 != 0) {
            let at = Vec3::new(line.xs[start + i], height(j), line.zs[start + i]);
            doubts.push(Doubt { place: place(i, j), column: columns[i], at });
        }
    }
}

/// What a cave's wall is made of, if not what it was: gravel or moss where it is open `above`,
/// moss on walls too but not on ceilings (open `under` them). By those samples' distances.
#[inline(always)]
fn wall_material(above: f32, under: f32, mossy: bool) -> Option<Material> {
    match (above <= 0.0, mossy) {
        (true, true) => Some(Material::Moss),
        (true, false) => Some(Material::Gravel),
        (false, true) if under > 0.0 => Some(Material::Moss),
        _ => None,
    }
}

/// Works out the samples in doubt, eight at a time.
fn settle(gen: &WorldGen, step: i32, doubts: &[Doubt], forms: &mut Forms, out: &mut [Sample]) {
    for some in doubts.chunks(8) {
        // (The last eight filled up with one of them.)
        let of = |i: usize| some.get(i).unwrap_or(&some[0]);
        let columns: [Column; 8] = std::array::from_fn(|i| of(i).column);
        let at = |dy: i32| std::array::from_fn(|i| of(i).at + Vec3::Y * units(dy * step));
        let here = distances(gen, &columns, &at(0), step, forms);
        let walls = (0..8).any(|i| is_wall(&columns[i], of(i).at, step, here[i]));
        let beside = if walls { [1, -1].map(|dy| distances(gen, &columns, &at(dy), step, forms).map(|d| d.0)) } else { [[0.0; 8]; 2] };
        for (i, d) in some.iter().enumerate() {
            out[d.place] = gen.finish(&d.column, d.at, step, here[i], || (beside[0][i], beside[1][i]));
        }
    }
}

/// A sample's distance, the one before caves, and whether a formation made it rock.
type Distance = (f32, f32, bool);

on_lanes! {
    /// Eight samples' distances, exactly, before what stands in the caves, and before the caves:
    /// each at `at` in a column of its own.
    #[inline(never)]
    fn carved(gen: &WorldGen, columns: &[Column; 8], at: &[Vec3; 8], step: i32) -> [[f32; 8]; 2] = carved_on
}

/// Eight samples' distances, exactly.
fn distances(gen: &WorldGen, columns: &[Column; 8], at: &[Vec3; 8], step: i32, forms: &mut Forms) -> [Distance; 8] {
    let [carved, base] = carved(gen, columns, at, step);
    let (mut need, mut wanted) = (0, Wanted::nowhere());
    for i in 0..8 {
        if columns[i].deep > 0.0 && carved[i] < base[i] && carved[i] < most_inside(gen, at[i].xz()) {
            need |= 1 << i;
            wanted.at(at[i].y, 1 << i);
        }
    }
    if need == 0 {
        return std::array::from_fn(|i| (carved[i], base[i], false));
    }
    let forms = forms.of(gen, |i| at[i].xz(), need, &wanted);
    std::array::from_fn(|i| stand(carved[i], base[i], at[i], &forms[i]))
}

#[inline(always)]
fn carved_on<V: Lanes>(gen: &WorldGen, columns: &[Column; 8], at: &[Vec3; 8], step: i32) -> [[f32; 8]; 2] {
    let below = Below::<V>::of(columns);
    let (x, y, z) = (V::from_fn(|i| at[i].x), V::from_fn(|i| at[i].y), V::from_fn(|i| at[i].z));
    let depth = below.height - y;
    let mut rows = [Row::new(y, depth, depth * below.scale)];
    carve(gen.params(), &below, &mut Rows { x, z, margin: 2.0 * units(step), first: 0, rows: &mut rows, room: &mut Lists::default() }, &mut Exact::of(gen));
    let mut out = [[0.0; 8]; 2];
    rows[0].distance.store(&mut out[0]);
    rows[0].base.store(&mut out[1]);
    out
}

/// With what stands in the caves.
fn stand(carved: f32, base: f32, at: Vec3, forms: &Formations) -> Distance {
    let mut distance = carved;
    if carved < base {
        for f in forms.iter() {
            distance = distance.max(f.inside(at));
        }
    }
    (distance, base, distance > carved)
}

/// Whether a sample is a solid one by a cave, well under the surface layers.
fn is_wall(column: &Column, at: Vec3, step: i32, (distance, base, formed): Distance) -> bool {
    !formed && distance < base - 1e-3 && distance > 0.0 && distance <= 2.0 * units(step) && column.height - at.y >= 4.0 + units(step)
}

impl WorldGen {
    /// The samples over `columns`, `ny` of them up from `y0` at the
    /// columns' step, X-major (`x + nx · (y + ny · z)`).
    pub fn fill(&self, columns: &Columns, y0: i32, ny: usize) -> Vec<Sample> {
        self.fill_proving(columns, y0, ny, true)
    }

    /// [`Self::fill`], quickly or, without `quick`, every sample worked out alone: the same
    /// samples (`proofs_change_no_sample`).
    pub(super) fn fill_proving(&self, columns: &Columns, y0: i32, ny: usize, quick: bool) -> Vec<Sample> {
        if quick {
            return fill(self, columns, y0, ny);
        }
        let [nx, nz] = columns.n;
        let step = columns.step;
        let mut out = vec![Sample::AIR; nx * ny * nz];
        for k in 0..nz {
            for i in 0..nx {
                let column = &columns.columns[i + nx * k];
                let at = columns.origin + IVec2::new(i as i32, k as i32) * step;
                let forms = if column.deep > 0.0 { self.formations(cell_of(at.as_vec2() * VOXEL)) } else { Formations::default() };
                for j in 0..ny {
                    out[i + nx * (j + ny * k)] = self.sample_alone(column, IVec3::new(at.x, y0 + j as i32 * step, at.y), step, &forms);
                }
            }
        }
        out
    }

    /// Sample `p` of a column, exactly and by itself: what every other way must
    /// give. `forms`: the formations of the column's cell.
    fn sample_alone(&self, column: &Column, p: IVec3, step: i32, forms: &Formations) -> Sample {
        let distance = |dy: i32| {
            let at = (p + IVec3::Y * dy * step).as_vec3() * VOXEL;
            let [carved, base] = carved_on::<f32>(self, &[*column; 8], &[at; 8], step);
            stand(carved[0], base[0], at, forms)
        };
        self.finish(column, p.as_vec3() * VOXEL, step, distance(0), || (distance(1).0, distance(-1).0))
    }

    /// A sample from its distance, exactly; `beside`: those a step over and under it, asked
    /// only by a cave's wall.
    fn finish(&self, column: &Column, at: Vec3, step: i32, here: Distance, beside: impl FnOnce() -> (f32, f32)) -> Sample {
        let (distance, _, formed) = here;
        // Layers by depth below the surface, less the step: a coarse chunk's
        // solid sample next to the surface can be a whole step down, and must
        // still show the top layer, or the layers band along the contours.
        let layer = column.height - at.y - coarser_by(step);
        let ground = &self.params().ground;
        let (dirt, stone) = layers(ground, column.top);
        let mut material = if layer > stone {
            Material::Stone
        } else if layer > dirt {
            Material::Dirt
        } else {
            column.top
        };
        // Deep stone low down, dithered per sample: the vertex weights blend the band.
        if !formed && material == Material::Stone && column.height > at.y && at.y < ground.deep_stone + ground.deep_stone_blend {
            let t: f32 = smooth(ground.deep_stone + ground.deep_stone_blend, ground.deep_stone - ground.deep_stone_blend, at.y);
            let p = (at * PER_UNIT).as_ivec3();
            let h = (hash(p.x as u32 ^ (p.y as u32).wrapping_mul(0x9e37_79b9) ^ (p.z as u32).wrapping_mul(0x85eb_ca6b) ^ self.seed) >> 8) as f32 / (1u32 << 24) as f32;
            if h < t {
                material = Material::DeepStone;
            }
        }
        if is_wall(column, at, step, here) {
            let mossy = Exact::of(self).at(MOSS_FIELD, at.x, at.y, at.z) > self.params().caves.moss_rarity;
            let (above, under) = beside();
            material = wall_material(above, under, mossy).unwrap_or(material);
        }
        Sample::new(density_from_distance(distance / units(step)), material)
    }
}
