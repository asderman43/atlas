//! Filling a block with samples: eight columns at a time, from the bottom up.
//!
//! The rules (`caves.rs`) are carved with noises read quickly ([`Block`]), a little off. Nearly
//! always that can't change the sample: its density is a whole number and its material a choice.
//! Where it might ([`Row::doubt`], or too near to where a density rounds), the sample is
//! worked out again exactly, by itself ([`WorldGen::sample_alone`]): so every sample is the one
//! that function gives, whatever the processor (`proofs_change_no_sample`).

use super::{
    caves::{carve, Below, Exact, Lists, Noise, Row, Rows, MOSS_FIELD},
    cones::{cell_of, formations, Cones, Formations, FORMATION_INSIDE},
    rows::Block,
    shape::step as smooth,
    *,
};
use crate::lanes::{on_lanes, Lanes, Whole};
use atlas_voxel::{CROSSING, RAMP};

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
        let from = cell_of(columns.origin.as_vec2());
        let size = cell_of((columns.origin + IVec2::new(columns.n[0] as i32 - 1, columns.n[1] as i32 - 1) * columns.step).as_vec2()) - from + 1;
        let kept = columns.step as f32 * 2.0 <= FORM_CELL;
        let cells = if kept { vec![None; (size.x * size.y) as usize] } else { Vec::new() };
        Forms { from, wide: size.x as usize, cells, limit }
    }

    /// Those of the eight columns from `start`, none of which asks higher than `limit`.
    #[inline(never)]
    fn of(&mut self, gen: &WorldGen, line: &Line, start: usize, limit: f32) -> [Formations; 8] {
        let cell = |i: usize| cell_of(Vec2::new(line.xs[start + i], line.zs[start + i]));
        if self.cells.is_empty() {
            return formations(gen, &std::array::from_fn(cell), 8, limit);
        }
        std::array::from_fn(|i| {
            let c = cell(i) - self.from;
            let at = c.x as usize + self.wide * c.y as usize;
            if self.cells[at].is_none() {
                // The eight cells of the row it is among.
                let x = c.x as usize / 8 * 8;
                let n = (self.wide - x).min(8);
                let all = std::array::from_fn(|k| self.from + IVec2::new((x + k) as i32, c.y));
                let first = x + self.wide * c.y as usize;
                for (to, f) in self.cells[first..first + n].iter_mut().zip(formations(gen, &all, n, self.limit)) {
                    *to = Some(f);
                }
            }
            self.cells[at].unwrap()
        })
    }
}

/// The material codes of [`Material`], as numbers.
const DIRT: f32 = Material::Dirt as u8 as f32;
const STONE: f32 = Material::Stone as u8 as f32;
const DEEP: f32 = Material::DeepStone as u8 as f32;

/// How deep under the surface a column's top turns to dirt, and to stone (never: infinite).
fn layers(top: Material) -> (f32, f32) {
    match top {
        Material::Grass => (1.5, 5.0),
        Material::Dirt => (f32::INFINITY, 4.0),
        Material::Sand | Material::Gravel => (f32::INFINITY, 3.0),
        Material::Snow => (f32::INFINITY, 1.5),
        _ => (f32::INFINITY, f32::INFINITY),
    }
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
    let band = (ROCK_AMPLITUDE + 2.0 * step as f32) / least * 1.001 + 1.0;
    let mut forms = Forms::of_block(columns, columns.max + band);
    let mut room = Room::<V>::default();
    let x = |i: usize| (columns.origin.x + i as i32 * step) as f32;
    let z = |k: usize| (columns.origin.y + k as i32 * step) as f32;
    if nx >= 8 {
        let xs: Vec<f32> = (0..nx).map(x).collect();
        // A height under the block and one over it: what is beside a cave's wall there.
        let ys: Vec<f32> = (-1..=ny as i32).map(|j| (y0 + j * step) as f32).collect();
        // Nothing asks for a noise higher, or below the deep caves.
        let asked = ys.partition_point(|y| *y < DEEP_FLOOR.min(columns.min - band)).min(ys.len() - 1)..ys.partition_point(|y| *y <= columns.max + band).max(1);
        let mut rows = Block::new(gen.seed, step, columns.origin.x, columns.origin.y, nx, nz, ys, asked);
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
        settle(gen, step, &room.doubts, &mut out);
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
    let mut exact = Exact { seed: gen.seed };
    for g in 0..n.div_ceil(8) {
        group::<V, _>(gen, &line, (8 * g).min(n - 8), step, &mut exact, &mut forms, &mut room, &mut out);
    }
    settle(gen, step, &room.doubts, &mut out);
    out
}

/// What a group of columns needs beside its samples, kept from one to the next.
struct Room<V: Lanes> {
    rows: Vec<Row<V>>,
    lists: Lists,
    /// Per height, from one under the block.
    distances: Vec<[f32; 8]>,
    /// Heights, and the lanes there that are a cave's wall, and the noise of its moss.
    walls: Vec<u32>,
    lanes: Vec<u32>,
    moss: Vec<[f32; 8]>,
    /// Per height, the lanes that have to be worked out exactly.
    doubted: Vec<u8>,
    /// Of the whole block: the samples that have to be worked out exactly.
    doubts: Vec<Doubt>,
}

/// A sample to work out exactly: its place in the block, its column, where it is, and what may
/// stand there.
struct Doubt {
    place: usize,
    column: Column,
    at: Vec3,
    forms: Formations,
}

impl<V: Lanes> Default for Room<V> {
    fn default() -> Self {
        Room { rows: Vec::new(), lists: Lists::default(), distances: Vec::new(), walls: Vec::new(), lanes: Vec::new(), moss: Vec::new(), doubted: Vec::new(), doubts: Vec::new() }
    }
}

/// Fills [`Lanes::N`] columns from `start` on. What it can't be sure of is left to [`settle`].
#[inline(always)]
#[allow(clippy::too_many_arguments)]
fn group<V: Lanes, N: Noise<V>>(gen: &WorldGen, line: &Line, start: usize, step: i32, noise: &mut N, forms: &mut Forms, room: &mut Room<V>, out: &mut [Sample]) {
    let all = V::all;
    let (zero, s) = (all(0.0), step as f32);
    let margin = 2.0 * s;
    let columns = &line.columns[start..start + V::N];
    let below = Below::<V>::of(columns);
    let (x, z) = (V::load(&line.xs[start..]), V::load(&line.zs[start..]));
    let tops = V::from_fn(|i| columns[i].top as u8 as f32);
    let dirt = V::from_fn(|i| layers(columns[i].top).0);
    let stone = V::from_fn(|i| layers(columns[i].top).1);
    let together = V::N == 8 && line.first[start + 7] == line.first[start] + 7;
    let height = |j: usize| (line.y0 + (j as i32 - 1) * step) as f32;
    let Room { rows, lists, distances, walls, lanes, moss, doubted, doubts } = room;
    walls.clear();
    lanes.clear();
    rows.clear();
    let mut codes = [0.0f32; 8];
    // The samples up to where all eight are in the air for good: there they are air, and the
    // top's material.
    let sky = -(all(ROCK_AMPLITUDE) * below.rock + all(margin));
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
    distances.resize(rows.len() + 1, [-1.0; 8]);
    doubted.clear();
    doubted.resize(rows.len(), 0);
    carve(&below, &mut Rows { x, z, margin, rows, room: lists }, noise);
    // Nothing of the group is asked higher.
    let limit = height(rows.len() - 1);
    let mut found: Option<([Formations; 8], Cones<V>)> = None;
    for (j, c) in rows.iter_mut().enumerate() {
        let (y, depth) = (height(j), c.depth);
        // What stands in the caves.
        let near = V::and(V::and(below.deep.gt(zero), c.distance.lt(c.base)), c.distance.lt(all(FORMATION_INSIDE)));
        let mut formed = zero.lt(zero);
        if V::any(near) {
            let (_, cones) = match &found {
                Some(f) => f,
                None => {
                    let forms = forms.of(gen, line, start, limit);
                    found.insert((forms, Cones::of(&forms)))
                }
            };
            if cones.from <= y && y <= cones.to {
                let carved = c.distance;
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
        }
        let distance = c.distance;
        // Which side it is on, for the samples under and over it.
        let unsure = V::or(c.doubt, distance.abs().le(c.error));
        V::pick(unsure, all(UNSURE), distance).store(&mut distances[j]);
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
        let layer = depth - all((step - 1) as f32);
        let mut material = V::pick(layer.gt(stone), all(STONE), V::pick(layer.gt(dirt), all(DIRT), tops));
        if y < DEEP_STONE_Y + DEEP_STONE_BLEND {
            let t = smooth(DEEP_STONE_Y + DEEP_STONE_BLEND, DEEP_STONE_Y - DEEP_STONE_BLEND, y);
            let is_deep = if t >= 1.0 {
                zero.le(zero)
            } else {
                let h = x.whole().xor(V::Whole::all((y as i32 as u32).wrapping_mul(0x9e37_79b9) ^ gen.seed)).xor(z.whole().times(V::Whole::all(0x85eb_ca6b)));
                (V::of(crate::noise::hash_of(h).shr::<8>()) / all((1u32 << 24) as f32)).lt(all(t))
            };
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
            }
        }
        doubted[j] = V::bits(doubt) as u8;
        let packed = density + material * all(256.0);
        let at = line.first[start] + line.up * (j - 1);
        if together {
            packed.store_samples(&mut out[at..at + 8]);
        } else {
            packed.store(&mut codes);
            for (i, c) in codes.iter().enumerate().take(V::N) {
                out[line.first[start + i] + line.up * (j - 1)] = Sample(*c as u16);
            }
        }
    }
    let place = |i: usize, j: usize| line.first[start + i] + line.up * (j - 1);
    noise.read(MOSS_FIELD, (x, z), rows, walls, moss);
    for ((&j, &wall), moss) in walls.iter().zip(lanes.iter()).zip(moss.iter()) {
        let (j, moss) = (j as usize, V::load(moss));
        let mossy = V::bits(moss.gt(all(MOSS)));
        if N::SLACK > 0.0 {
            doubted[j] |= (V::bits((moss - all(MOSS)).abs().le(all(N::SLACK))) & wall) as u8;
        }
        for i in (0..V::N).filter(|i| wall >> i & 1 != 0) {
            let (above, under) = (distances[j + 1][i], distances[j - 1][i]);
            if above == UNSURE || under == UNSURE {
                doubted[j] |= 1 << i;
            } else if let Some(material) = wall_material(above, under, mossy >> i & 1 != 0) {
                let to = &mut out[place(i, j)];
                *to = Sample::new(to.density(), material);
            }
        }
    }
    for (j, lanes) in doubted.iter().enumerate().filter(|d| *d.1 != 0) {
        let all = match &found {
            _ if !V::any(below.deep.gt(zero)) => [Formations::default(); 8],
            Some((forms, _)) => *forms,
            None => {
                let f = forms.of(gen, line, start, limit);
                found = Some((f, Cones::of(&f)));
                f
            }
        };
        for i in (0..V::N).filter(|i| lanes >> i & 1 != 0) {
            let at = Vec3::new(line.xs[start + i], height(j), line.zs[start + i]);
            doubts.push(Doubt { place: place(i, j), column: columns[i], at, forms: all[i] });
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
fn settle(gen: &WorldGen, step: i32, doubts: &[Doubt], out: &mut [Sample]) {
    for some in doubts.chunks(8) {
        // (The last eight filled up with one of them.)
        let of = |i: usize| some.get(i).unwrap_or(&some[0]);
        let columns: [Column; 8] = std::array::from_fn(|i| of(i).column);
        let forms: [Formations; 8] = std::array::from_fn(|i| of(i).forms);
        let at = |dy: i32| std::array::from_fn(|i| of(i).at + Vec3::Y * (dy * step) as f32);
        let here = distances(gen, &columns, &at(0), step, &forms);
        let walls = (0..8).any(|i| is_wall(&columns[i], of(i).at, step, here[i]));
        let beside = if walls { [1, -1].map(|dy| distances(gen, &columns, &at(dy), step, &forms).map(|d| d.0)) } else { [[0.0; 8]; 2] };
        for (i, d) in some.iter().enumerate() {
            out[d.place] = gen.finish(&d.column, d.at, step, here[i], || (beside[0][i], beside[1][i]));
        }
    }
}

/// A sample's distance, the one before caves, and whether a formation made it rock.
type Distance = (f32, f32, bool);

on_lanes! {
    /// Eight samples' distances, exactly: each at `at` in a column of its own.
    #[inline(never)]
    fn distances(gen: &WorldGen, columns: &[Column; 8], at: &[Vec3; 8], step: i32, forms: &[Formations; 8]) -> [Distance; 8] = distances_on
}

#[inline(always)]
fn distances_on<V: Lanes>(gen: &WorldGen, columns: &[Column; 8], at: &[Vec3; 8], step: i32, forms: &[Formations; 8]) -> [Distance; 8] {
    let below = Below::<V>::of(columns);
    let (x, y, z) = (V::from_fn(|i| at[i].x), V::from_fn(|i| at[i].y), V::from_fn(|i| at[i].z));
    let depth = below.height - y;
    let mut rows = [Row::new(y, depth, depth * below.scale)];
    carve(&below, &mut Rows { x, z, margin: 2.0 * step as f32, rows: &mut rows, room: &mut Lists::default() }, &mut Exact { seed: gen.seed });
    let (mut distance, mut base) = ([0.0; 8], [0.0; 8]);
    rows[0].distance.store(&mut distance);
    rows[0].base.store(&mut base);
    std::array::from_fn(|i| if i < V::N { stand(distance[i], base[i], at[i], &forms[i]) } else { (0.0, 0.0, false) })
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
    !formed && distance < base - 1e-3 && distance > 0.0 && distance <= 2.0 * step as f32 && column.height - at.y >= 4.0 + step as f32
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
                let forms = if column.deep > 0.0 { self.formations(cell_of(at.as_vec2())) } else { Formations::default() };
                for j in 0..ny {
                    out[i + nx * (j + ny * k)] = self.sample_alone(column, IVec3::new(at.x, y0 + j as i32 * step, at.y), step, &forms);
                }
            }
        }
        out
    }

    /// The sample at world `p` of a column, exactly and by itself: what every other way must
    /// give. `forms`: the formations of the column's cell.
    fn sample_alone(&self, column: &Column, p: IVec3, step: i32, forms: &Formations) -> Sample {
        let distance = |dy: i32| distances_on::<f32>(self, &[*column; 8], &[(p + IVec3::Y * dy * step).as_vec3(); 8], step, &[*forms; 8])[0];
        self.finish(column, p.as_vec3(), step, distance(0), || (distance(1).0, distance(-1).0))
    }

    /// A sample from its distance, exactly; `beside`: those a step over and under it, asked
    /// only by a cave's wall.
    fn finish(&self, column: &Column, at: Vec3, step: i32, here: Distance, beside: impl FnOnce() -> (f32, f32)) -> Sample {
        let (distance, _, formed) = here;
        // Layers by depth below the surface, less the step: a coarse chunk's
        // solid sample next to the surface can be a whole step down, and must
        // still show the top layer, or the layers band along the contours.
        let layer = column.height - at.y - (step - 1) as f32;
        let (dirt, stone) = layers(column.top);
        let mut material = if layer > stone {
            Material::Stone
        } else if layer > dirt {
            Material::Dirt
        } else {
            column.top
        };
        // Deep stone low down, dithered per sample: the vertex weights blend the band.
        if !formed && material == Material::Stone && at.y < DEEP_STONE_Y + DEEP_STONE_BLEND {
            let t: f32 = smooth(DEEP_STONE_Y + DEEP_STONE_BLEND, DEEP_STONE_Y - DEEP_STONE_BLEND, at.y);
            let p = at.as_ivec3();
            let h = (hash(p.x as u32 ^ (p.y as u32).wrapping_mul(0x9e37_79b9) ^ (p.z as u32).wrapping_mul(0x85eb_ca6b) ^ self.seed) >> 8) as f32 / (1u32 << 24) as f32;
            if h < t {
                material = Material::DeepStone;
            }
        }
        if is_wall(column, at, step, here) {
            let mossy = Exact { seed: self.seed }.at(MOSS_FIELD, at.x, at.y, at.z) > MOSS;
            let (above, under) = beside();
            material = wall_material(above, under, mossy).unwrap_or(material);
        }
        Sample::new(density_from_distance(distance / step as f32), material)
    }
}
