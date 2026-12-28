//! The world counted: a large square of it sampled, for the biomes' and materials' shares, the
//! climates there are, and where which biomes meet.

use std::f32::consts::PI;

use atlas_world::generator::WorldGen;
use bevy_math::Vec2;

use crate::{
    kinds::{Kind, KINDS},
    work::Turn,
};

/// Climates are counted in a grid of so many a side.
pub const CLIMATES: usize = 96;
/// Materials by their ids.
pub const MATERIALS: usize = 9;
/// Meeting places kept of each pair.
const PLACES: usize = 64;

/// What to count: a square round the start, `side` units long, `n` samples a side.
#[derive(Clone, Debug)]
pub struct CensusAsk {
    pub gen: WorldGen,
    pub side: f32,
    pub n: usize,
}

/// The counts.
pub struct Census {
    pub side: f32,
    pub kinds: [f32; KINDS],
    pub tops: [f32; MATERIALS],
    /// Samples by climate, heat fastest, and one place with each.
    pub climates: Vec<u32>,
    pub example: Vec<Vec2>,
    /// How long each pair's border is, in units, and places on it; at `[a][b]` with a < b.
    pub borders: Vec<Vec<Border>>,
}

#[derive(Clone, Default)]
pub struct Border {
    pub length: f32,
    pub places: Vec<Vec2>,
}

impl Census {
    pub fn border(&self, a: Kind, b: Kind) -> &Border {
        &self.borders[(a as usize).min(b as usize)][(a as usize).max(b as usize)]
    }

    pub fn length(&self) -> f32 {
        self.borders.iter().flatten().map(|b| b.length).sum()
    }
}

/// The cell of [`Census::climates`] a value from 0 to 1 is in.
pub fn climate_cell(v: f32) -> usize {
    ((v * CLIMATES as f32) as usize).min(CLIMATES - 1)
}

fn kind(gen: &WorldGen, p: Vec2) -> Kind {
    Kind::of(&gen.biome(gen.climate(p)))
}

/// The changes of biome on the way from `a` to `b`, to about a unit: more than one where a strip
/// of another lies between.
fn changes(gen: &WorldGen, (a, of_a): (Vec2, Kind), (b, of_b): (Vec2, Kind), out: &mut Vec<(Kind, Kind, Vec2)>) {
    if of_a == of_b {
        return;
    }
    let middle = (a + b) * 0.5;
    if a.distance_squared(b) <= 1.0 {
        return out.push((of_a.min_of(of_b), of_a.max_of(of_b), middle));
    }
    let of_middle = kind(gen, middle);
    changes(gen, (a, of_a), (middle, of_middle), out);
    changes(gen, (middle, of_middle), (b, of_b), out);
}

impl Kind {
    fn min_of(self, other: Kind) -> Kind {
        if (self as u8) < other as u8 { self } else { other }
    }

    fn max_of(self, other: Kind) -> Kind {
        if (self as u8) < other as u8 { other } else { self }
    }
}

pub fn make(ask: &CensusAsk, turn: &Turn<Census>) {
    // A quick look first, then all of it.
    for n in [ask.n / 5, ask.n] {
        if n < 2 {
            continue;
        }
        let Some(census) = count(&ask.gen, ask.side, n, turn) else { return };
        turn.give(census);
    }
}

fn count(gen: &WorldGen, side: f32, n: usize, turn: &Turn<Census>) -> Option<Census> {
    let apart = side / n as f32;
    let corner = gen.window_centre() - side * 0.5;
    let at = |x: usize, z: usize| corner + (Vec2::new(x as f32, z as f32) + 0.5) * apart;
    let rows = turn.share(n, |z| {
        let places: Vec<Vec2> = (0..n).map(|x| at(x, z)).collect();
        let row = gen.surfaces_at(&places).iter().zip(&places).map(|(s, p)| (Kind::of(&s.shape.biome), s.top as u8, gen.climate(*p))).collect::<Vec<_>>();
        row
    })?;
    let borders = turn.share(n, |z| {
        let mut found = Vec::new();
        for x in 0..n {
            let here = (at(x, z), rows[z][x].0);
            if x + 1 < n {
                changes(gen, here, (at(x + 1, z), rows[z][x + 1].0), &mut found);
            }
            if z + 1 < n {
                changes(gen, here, (at(x, z + 1), rows[z + 1][x].0), &mut found);
            }
        }
        found
    })?;
    let mut out = Census {
        side,
        kinds: [0.0; KINDS],
        tops: [0.0; MATERIALS],
        climates: vec![0; CLIMATES * CLIMATES],
        example: vec![Vec2::ZERO; CLIMATES * CLIMATES],
        borders: vec![vec![Border::default(); KINDS]; KINDS],
    };
    let one = 1.0 / (n * n) as f32;
    for (z, row) in rows.iter().enumerate() {
        for (x, (kind, top, climate)) in row.iter().enumerate() {
            out.kinds[*kind as usize] += one;
            out.tops[(*top as usize).min(MATERIALS - 1)] += one;
            let cell = climate_cell(climate.heat) + CLIMATES * climate_cell(climate.moist);
            out.climates[cell] += 1;
            out.example[cell] = at(x, z);
        }
    }
    for (a, b, place) in borders.into_iter().flatten() {
        let border = &mut out.borders[a as usize][b as usize];
        // A line crosses a grid's lines, both ways, about 4/π times for each `apart` of its length.
        border.length += PI / 4.0 * apart;
        border.places.push(place);
    }
    for border in out.borders.iter_mut().flatten() {
        // The nearest to the start first, and then ones from all over.
        let places = &mut border.places;
        places.sort_by(|a, b| a.distance_squared(gen.window_centre()).total_cmp(&b.distance_squared(gen.window_centre())));
        let step = places.len().div_ceil(PLACES).max(1);
        *places = places.iter().copied().step_by(step).collect();
    }
    Some(out)
}

/// Which way a border between `a` and `b` is crossed at `p`: a unit vector from `a` to `b`.
pub fn across(gen: &WorldGen, p: Vec2, a: Kind, b: Kind) -> Vec2 {
    let more_b = |p: Vec2| {
        let shares = Kind::shares(&gen.biome(gen.climate(p)));
        shares[b as usize] - shares[a as usize]
    };
    const FAR: f32 = 12.0;
    let slope = Vec2::new(more_b(p + Vec2::X * FAR) - more_b(p - Vec2::X * FAR), more_b(p + Vec2::Y * FAR) - more_b(p - Vec2::Y * FAR));
    slope.try_normalize().unwrap_or(Vec2::X)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        rules::{Rules, Touch},
        work::{last, Worker},
    };

    fn census(gen: &WorldGen, side: f32, n: usize) -> Census {
        let worker = Worker::new(|| (), make);
        worker.ask(CensusAsk { gen: gen.clone(), side, n });
        last(&worker)
    }

    /// No two biomes meet in the world that the rules keep apart; and the main ones that can, do.
    #[test]
    fn the_world_keeps_to_the_rules() {
        for seed in [7, 12345] {
            let gen = WorldGen::default().with_seed(seed);
            let (census, rules) = (census(&gen, 40_000.0, 320), Rules::of(&gen));
            let mut met = 0;
            for a in Kind::ALL {
                for b in Kind::ALL.into_iter().filter(|b| *b as u8 > a as u8) {
                    let border = census.border(a, b);
                    let touch = rules.touch[a as usize][b as usize];
                    assert!(border.length == 0.0 || touch != Touch::Never, "seed {seed}: {a:?} and {b:?} meet for {}", border.length);
                    met += matches!(touch, Touch::Edge(l) if l > 0.05 && border.length > 0.0) as usize;
                }
            }
            assert!(met >= 6, "seed {seed}: only {met} pairs met");
            assert!((census.kinds.iter().sum::<f32>() - 1.0).abs() < 1e-2);
        }
    }

    #[test]
    fn meeting_places_have_both_beside_them() {
        let gen = WorldGen::default();
        let census = census(&gen, 40_000.0, 320);
        let border = census.border(Kind::Savanna, Kind::Desert);
        assert!(!border.places.is_empty());
        for p in &border.places {
            let way = across(&gen, *p, Kind::Savanna, Kind::Desert);
            assert_eq!((kind(&gen, *p - way * 6.0), kind(&gen, *p + way * 6.0)), (Kind::Savanna, Kind::Desert), "at {p}");
        }
    }

    /// A straight border's length, from its crossings.
    #[test]
    fn lengths_are_near_the_truth() {
        let gen = WorldGen::default();
        let (rough, fine) = (census(&gen, 30_000.0, 200).length(), census(&gen, 30_000.0, 600).length());
        assert!((rough / fine - 1.0).abs() < 0.1, "{rough} and {fine}");
    }
}
