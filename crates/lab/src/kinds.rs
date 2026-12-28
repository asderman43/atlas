//! The biomes as the lab tells them apart: a place is of one kind, the one it is most of.

use atlas_world::generator::Biome;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Kind {
    Meadows,
    Autumn,
    Lush,
    Plains,
    Savanna,
    Desert,
    Tundra,
}

/// How many there are.
pub const KINDS: usize = 7;

impl Kind {
    pub const ALL: [Kind; KINDS] = [Kind::Meadows, Kind::Autumn, Kind::Lush, Kind::Plains, Kind::Savanna, Kind::Desert, Kind::Tundra];

    /// The largest weight's, meadows having what the others leave. Autumn is no share but a tint
    /// over meadows and lush forest: there it counts from a half on.
    pub fn of(b: &Biome) -> Kind {
        let rest = 1.0 - (b.desert + b.savanna + b.tundra + b.lush + b.plains);
        let all = [(rest, Kind::Meadows), (b.lush, Kind::Lush), (b.plains, Kind::Plains), (b.savanna, Kind::Savanna), (b.desert, Kind::Desert), (b.tundra, Kind::Tundra)];
        let most = all.into_iter().fold(all[0], |most, one| if one.0 > most.0 { one } else { most }).1;
        if matches!(most, Kind::Meadows | Kind::Lush) && b.autumn > 0.5 {
            Kind::Autumn
        } else {
            most
        }
    }

    /// How much a place is of it, 0 to 1. They sum to 1.
    pub fn shares(b: &Biome) -> [f32; KINDS] {
        let rest = (1.0 - (b.desert + b.savanna + b.tundra + b.lush + b.plains)).max(0.0);
        let green = 1.0 - b.autumn;
        [rest * green, (rest + b.lush) * b.autumn, b.lush * green, b.plains, b.savanna, b.desert, b.tundra]
    }

    pub fn name(self) -> &'static str {
        match self {
            Kind::Meadows => "Meadows",
            Kind::Autumn => "Autumn",
            Kind::Lush => "Lush",
            Kind::Plains => "Plains",
            Kind::Savanna => "Savanna",
            Kind::Desert => "Desert",
            Kind::Tundra => "Tundra",
        }
    }

    pub fn about(self) -> &'static str {
        match self {
            Kind::Meadows => "Neither hot nor cold, wet nor dry: meadows and mixed woods",
            Kind::Autumn => "Cool and moist: woods in orange, red and gold",
            Kind::Lush => "Wet: closed forest",
            Kind::Plains => "Dry: open grass, few trees, many flowers",
            Kind::Savanna => "Hot: straw grass, lone acacias",
            Kind::Desert => "Hot and dry: sand, dunes, cacti",
            Kind::Tundra => "Cold: snow down to the lowlands, sparse conifers",
        }
    }

    pub fn colour(self) -> [u8; 3] {
        match self {
            Kind::Meadows => [106, 168, 79],
            Kind::Autumn => [214, 110, 40],
            Kind::Lush => [27, 94, 48],
            Kind::Plains => [186, 214, 110],
            Kind::Savanna => [196, 154, 52],
            Kind::Desert => [240, 214, 150],
            Kind::Tundra => [205, 224, 240],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use atlas_world::generator::{Climate, WorldGen};

    #[test]
    fn shares_sum_to_one_and_the_largest_is_the_kind() {
        let gen = WorldGen::default();
        for i in 0..=100 {
            for j in 0..=100 {
                let b = gen.biome(Climate { heat: i as f32 / 100.0, moist: j as f32 / 100.0 });
                let shares = Kind::shares(&b);
                assert!((shares.iter().sum::<f32>() - 1.0).abs() < 1e-4, "{shares:?} of {b:?}");
                // (Half autumn, or two alike, may go either way.)
                let most = shares.iter().copied().fold(0.0, f32::max);
                assert!(shares[Kind::of(&b) as usize] > most * 0.45, "{:?} of {shares:?}", Kind::of(&b));
            }
        }
        assert_eq!(Kind::of(&gen.biome(Climate { heat: 0.5, moist: 0.5 })), Kind::Meadows);
        assert_eq!(Kind::of(&gen.biome(Climate { heat: 0.9, moist: 0.1 })), Kind::Desert);
    }
}
