//! Which biomes can meet, by the rules alone: the square of heat and moisture, and which biomes'
//! regions touch in it.
//!
//! Heat and moisture change without a jump from one place to the next, so the way from one biome
//! to another is a line in this square: only regions that touch there can touch in the world.

use atlas_world::generator::{Climate, WorldGen};

use crate::{
    kinds::{Kind, KINDS},
    work::Turn,
};

/// Points a side of the square.
pub const SIDE: usize = 480;

/// How two biomes can meet.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Touch {
    Never,
    /// Their regions share a corner: in the world that is a point here and there, no border.
    Corner,
    /// They share an edge, this long in the square, whose side is 1.
    Edge(f32),
}

/// The square, and what touches in it.
pub struct Rules {
    /// The biome at each climate, heat fastest; both rise from 0 to 1.
    pub kinds: Vec<Kind>,
    /// The least and the most heat, and moisture, the values let a place have.
    pub heat: [f32; 2],
    pub moist: [f32; 2],
    /// The share of what can be had that each biome takes.
    pub shares: [f32; KINDS],
    pub touch: [[Touch; KINDS]; KINDS],
}

/// The climate at a point of the square.
fn climate(heat: usize, moist: usize) -> Climate {
    let at = |i: usize| (i as f32 + 0.5) / SIDE as f32;
    Climate { heat: at(heat), moist: at(moist) }
}

impl Rules {
    pub fn of(gen: &WorldGen) -> Rules {
        let b = &gen.params().biomes;
        // The noise stays within -1 and 1. (The start is 0.5 whatever is set, on the way to
        // which any climate may turn up, so the range has that in it.)
        // A point stands for what is around it, or a narrow range would have none.
        let around = 0.5 / SIDE as f32;
        let range = |middle: f32| [(middle - b.contrast).clamp(0.0, 0.5) - around, (middle + b.contrast).clamp(0.5, 1.0) + around];
        let (heat, moist) = (range(b.heat), range(b.moisture));
        let kinds: Vec<Kind> = (0..SIDE * SIDE).map(|i| Kind::of(&gen.biome(climate(i % SIDE, i / SIDE)))).collect();
        let within = |i: usize| {
            let c = climate(i % SIDE, i / SIDE);
            (heat[0]..=heat[1]).contains(&c.heat) && (moist[0]..=moist[1]).contains(&c.moist)
        };
        let (mut counts, mut edges, mut all) = ([0usize; KINDS], [[0usize; KINDS]; KINDS], 0);
        for i in (0..SIDE * SIDE).filter(|i| within(*i)) {
            counts[kinds[i] as usize] += 1;
            all += 1;
            let beside = [(i % SIDE + 1 < SIDE).then_some(i + 1), (i + SIDE < SIDE * SIDE).then_some(i + SIDE)];
            for j in beside.into_iter().flatten().filter(|j| within(*j) && kinds[*j] != kinds[i]) {
                edges[kinds[i] as usize][kinds[j] as usize] += 1;
                edges[kinds[j] as usize][kinds[i] as usize] += 1;
            }
        }
        // Where four regions come near each other a few points touch that a finer grid would part.
        let touch = edges.map(|row| {
            row.map(|n| match n {
                0 => Touch::Never,
                1..=4 => Touch::Corner,
                n => Touch::Edge(n as f32 / SIDE as f32),
            })
        });
        Rules { kinds, heat, moist, shares: counts.map(|n| n as f32 / all.max(1) as f32), touch }
    }
}

pub fn make(gen: &WorldGen, turn: &Turn<Rules>) {
    turn.give(Rules::of(gen));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn far_climates_never_meet_and_near_ones_do() {
        let rules = Rules::of(&WorldGen::default());
        let touch = |a: Kind, b: Kind| rules.touch[a as usize][b as usize];
        assert!(matches!(touch(Kind::Desert, Kind::Savanna), Touch::Edge(_)));
        assert!(matches!(touch(Kind::Meadows, Kind::Plains), Touch::Edge(_)));
        assert_eq!(touch(Kind::Desert, Kind::Tundra), Touch::Never);
        assert_eq!(touch(Kind::Savanna, Kind::Autumn), Touch::Never);
        assert!((rules.shares.iter().sum::<f32>() - 1.0).abs() < 1e-3);
    }

    /// With no contrast every place has the world's own climate, or is on the way to it.
    #[test]
    fn what_no_place_can_have_meets_nothing() {
        let mut params = atlas_world::generator::Params::default();
        params.biomes.contrast = 0.0;
        params.biomes.heat = 0.9;
        params.biomes.moisture = 0.5;
        let rules = Rules::of(&WorldGen::new(params));
        assert_eq!(rules.shares[Kind::Tundra as usize], 0.0);
        assert!(rules.touch[Kind::Tundra as usize].iter().all(|t| *t == Touch::Never));
        assert!(rules.shares[Kind::Savanna as usize] > 0.1);
    }
}
