//! What the world is made by: every value of `assets/world/generation.yaml`, with its default,
//! range and meaning.
//!
//! One table, [`params!`] below: a row makes the field the generator reads
//! (`gen.params().caves.cavern_size`), its default and its line in the file. This crate doesn't
//! read the file: the game does, and hands each value to [`Row::set`].
//!
//! **The ranges are what the rest holds for.** Seeds leave room for what each noise adds to them. Heights stay under `lod::WORLD_TOP` by the
//! summits' easing whatever is set, and over [`LOWEST`](super::LOWEST). A default changed here
//! moves the tests' world too; one changed in the file moves only the game's.

use std::fmt::Debug;

/// From one value to another, such as where a biome begins and where it is whole.
pub type Pair = (f32, f32);

/// One line of the file.
pub struct Row {
    pub section: &'static str,
    pub name: &'static str,
    pub help: &'static str,
    /// What it takes: `0.0 to 40.0`.
    pub range: &'static str,
    /// The value in `Params`, as the file has it.
    pub get: fn(&Params) -> String,
    /// Reads a value into `Params`; else what was expected, and nothing is changed.
    pub set: fn(&mut Params, &str) -> Result<(), String>,
}

/// A kind of value.
trait Value: Sized + Copy {
    type Limit: Copy;
    fn read(text: &str, default: Self, lo: Self::Limit, hi: Self::Limit) -> Result<Self, String>;
    fn write(self) -> String;
}

impl Value for f32 {
    type Limit = f32;

    fn read(text: &str, _: f32, lo: f32, hi: f32) -> Result<f32, String> {
        text.trim().parse().ok().filter(|v| (lo..=hi).contains(v)).ok_or_else(|| format!("expected a number from {lo} to {hi}"))
    }

    fn write(self) -> String {
        self.to_string()
    }
}

impl Value for u32 {
    type Limit = u32;

    fn read(text: &str, _: u32, lo: u32, hi: u32) -> Result<u32, String> {
        text.trim().parse().ok().filter(|v| (lo..=hi).contains(v)).ok_or_else(|| format!("expected a whole number from {lo} to {hi}"))
    }

    fn write(self) -> String {
        self.to_string()
    }
}

impl Value for Pair {
    type Limit = f32;

    /// The two in the default's order: turned round, a ramp would mean the opposite, and two
    /// alike would be no ramp.
    fn read(text: &str, default: Pair, lo: f32, hi: f32) -> Result<Pair, String> {
        let rises = default.0 < default.1;
        let one = |t: &str| t.trim().parse::<f32>().ok().filter(|v| (lo..=hi).contains(v));
        let pair = text.split_once(',').and_then(|(a, b)| Some((one(a)?, one(b)?)));
        pair.filter(|(a, b)| if rises { a < b } else { a > b })
            .ok_or_else(|| format!("expected two numbers from {lo} to {hi} with a comma between, the {} first", if rises { "smaller" } else { "larger" }))
    }

    fn write(self) -> String {
        format!("{}, {}", self.0, self.1)
    }
}

macro_rules! params {
    ($($(#[doc = $about:literal])* $section:ident: $Section:ident {
        $(#[doc = $help:literal] $name:ident: $kind:ty = $default:expr, $lo:literal to $hi:literal;)*
    })*) => {
        $($(#[doc = $about])* #[derive(Clone, Copy, Debug, PartialEq)]
        pub struct $Section { $(#[doc = $help] pub $name: $kind,)* }

        impl Default for $Section {
            fn default() -> Self {
                $Section { $($name: $default,)* }
            }
        })*

        /// Every value; [`Default`] is the world as it is without a file.
        #[derive(Clone, Copy, Debug, Default, PartialEq)]
        pub struct Params { $(pub $section: $Section,)* }

        /// The sections, and what each is about.
        pub const SECTIONS: &[(&str, &str)] = &[$((stringify!($section), concat!($($about, "\n"),*)),)*];

        /// Every line of the file, in its order.
        pub const ROWS: &[Row] = &[$($(Row {
            section: stringify!($section),
            name: stringify!($name),
            help: $help,
            range: concat!(stringify!($lo), " to ", stringify!($hi)),
            get: |p| Value::write(p.$section.$name),
            set: |p, text| {
                p.$section.$name = <$kind as Value>::read(text, $default, $lo, $hi)?;
                Ok(())
            },
        },)*)*];
    };
}

params! {
    /// The world as a whole.
    world: World {
        /// Which world. A world already saved keeps its own.
        seed: u32 = 7, 0 to 4000000000;
    }
    /// Lowlands and hills. Sizes are in units, one hill or bay to the next.
    land: Land {
        /// Height of the lowlands. The lowest ground is 11 under it, inland ground starts 7 over it.
        base_level: f32 = 17.3, 6.0 to 100.0;
        /// Size of the continents.
        continent_size: f32 = 9000.0, 500.0 to 100000.0;
        /// How much is inland: more for less lowland, 0 for about half.
        inland: f32 = 0.1, -0.6 to 0.6;
        /// How high hills rise and dip.
        hill_height: f32 = 8.0, 0.0 to 40.0;
        /// Size of the hills.
        hill_size: f32 = 190.0, 30.0 to 2000.0;
        /// The smaller bumps on them.
        bump_height: f32 = 2.5, 0.0 to 15.0;
        /// Size of the bumps.
        bump_size: f32 = 45.0, 12.0 to 500.0;
        /// Size of the regions that are gentle or wild.
        wild_size: f32 = 7000.0, 500.0 to 100000.0;
        /// Hills in gentle regions and in wild ones, as a share of their height.
        roughness: Pair = (0.45, 1.7), 0.0 to 4.0;
        /// How far all shapes are pushed about, so that none is round.
        warp: f32 = 90.0, 0.0 to 400.0;
        /// Size of those pushes.
        warp_size: f32 = 420.0, 100.0 to 5000.0;
    }
    /// Mountains, terraces and meadows. Summits ease off above 600: none reaches 690.
    mountains: Mountains {
        /// Size of the regions between mountain chains.
        range_size: f32 = 6000.0, 500.0 to 100000.0;
        /// Height of the massifs far from the start, over those near it (40).
        massif_height: f32 = 330.0, 0.0 to 800.0;
        /// Size of a massif.
        massif_size: f32 = 950.0, 100.0 to 10000.0;
        /// Size of the ridges on it.
        ridge_size: f32 = 330.0, 40.0 to 3000.0;
        /// How much the great peaks add along the chains.
        peak_height: f32 = 400.0, 0.0 to 800.0;
        /// Size of a peak.
        peak_size: f32 = 380.0, 60.0 to 3000.0;
        /// Where massifs are terraced: from where, and where wholly. Lower for more.
        mesa: Pair = (0.2, 0.26), -1.0 to 1.0;
        /// Height of a terrace, at the least and at the most.
        terrace: Pair = (4.5, 8.0), 1.5 to 60.0;
        /// Height of the high meadows, at the least and at the most.
        meadow: Pair = (150.0, 250.0), 20.0 to 500.0;
        /// Size of the regions with meadows.
        meadow_size: f32 = 3500.0, 300.0 to 50000.0;
    }
    /// Climate. Heat and moisture run from 0 to 1. A pair is where a biome begins and where it
    /// is whole. The start is 0.5 and 0.5, whatever is set.
    biomes: Biomes {
        /// Size of hot and cold regions.
        heat_size: f32 = 5200.0, 300.0 to 100000.0;
        /// Size of wet and dry regions.
        moisture_size: f32 = 3900.0, 300.0 to 100000.0;
        /// The world's heat: more for a hotter world.
        heat: f32 = 0.5, 0.0 to 1.0;
        /// The world's moisture: more for a wetter world.
        moisture: f32 = 0.5, 0.0 to 1.0;
        /// How far heat and moisture go to both sides.
        contrast: f32 = 0.75, 0.0 to 2.0;
        /// Heat of deserts.
        desert_heat: Pair = (0.56, 0.66), 0.51 to 2.0;
        /// Moisture of deserts.
        desert_moisture: Pair = (0.49, 0.39), -1.0 to 2.0;
        /// Heat of the savanna.
        savanna_heat: Pair = (0.6, 0.68), 0.51 to 2.0;
        /// Heat of the tundra.
        tundra_heat: Pair = (0.36, 0.27), -1.0 to 0.49;
        /// Moisture of closed, wet forest.
        lush_moisture: Pair = (0.6, 0.7), 0.51 to 2.0;
        /// Moisture of open plains.
        plains_moisture: Pair = (0.42, 0.33), -1.0 to 0.49;
        /// Heat of autumn woods.
        autumn_heat: Pair = (0.47, 0.41), -1.0 to 0.49;
        /// Height of the dunes, at the least and at the most.
        dune_height: Pair = (3.0, 9.0), 0.0 to 40.0;
        /// From one dune to the next.
        dune_size: f32 = 42.0, 15.0 to 500.0;
    }
    /// Snow and what lies under the ground's surface.
    ground: Ground {
        /// Snow lies above this height.
        snow_line: f32 = 300.0, 0.0 to 700.0;
        /// How far that line wanders up and down.
        snow_waver: f32 = 30.0, 0.0 to 200.0;
        /// The steepest slope snow holds on (1 is 45 degrees).
        snow_slope: f32 = 0.75, 0.0 to 3.0;
        /// How much higher the line is on slopes in the sun, and lower on the others.
        snow_sun: f32 = 45.0, 0.0 to 200.0;
        /// How deep under grass dirt begins, and stone.
        soil: Pair = (1.5, 5.0), 0.5 to 40.0;
        /// How deep snow lies on the stone.
        snow_depth: f32 = 1.5, 0.5 to 40.0;
        /// How deep sand lies on it.
        sand_depth: f32 = 3.0, 0.5 to 40.0;
        /// How deep dirt lies on it, where dirt is the surface.
        dirt_depth: f32 = 4.0, 0.5 to 40.0;
        /// Deep stone begins below this height.
        deep_stone: f32 = -10.0, -120.0 to 300.0;
        /// Half the height in which it takes over.
        deep_stone_blend: f32 = 8.0, 0.5 to 60.0;
        /// How far cliffs are hollowed and lean out.
        cliff_roughness: f32 = 3.0, 0.0 to 8.0;
        /// Size of those hollows.
        cliff_size: f32 = 22.0, 8.0 to 200.0;
    }
    /// Caves. None but the shallow ones within 300 of the start. The deepest close at -116.
    caves: Caves {
        /// Radius of the shallow tunnels, in the noise's units; 0 for none.
        shallow_width: f32 = 0.11, 0.0 to 0.5;
        /// Size of their windings.
        shallow_size: f32 = 45.0, 12.0 to 400.0;
        /// How rare caverns are: 0.4 for very many, 1.2 for none.
        cavern_rarity: f32 = 0.6, 0.35 to 1.5;
        /// Width of a cavern.
        cavern_size: f32 = 90.0, 20.0 to 600.0;
        /// Height of a cavern.
        cavern_height: f32 = 45.0, 12.0 to 200.0;
        /// No cavern is nearer the surface than this.
        cavern_cover: f32 = 12.0, 6.0 to 100.0;
        /// How rare pillars are in them: 0 for very many, 1 for none.
        pillar_rarity: f32 = 0.45, -0.5 to 1.5;
        /// From one pillar to the next.
        pillar_size: f32 = 16.0, 8.0 to 200.0;
        /// Percent of places in caverns where stalactites or stalagmites may stand.
        stalactites: u32 = 80, 0 to 100;
        /// Radius of the long tunnels, in the noise's units; 0 with tunnel_widen 0 for none.
        tunnel_width: f32 = 0.05, 0.0 to 0.4;
        /// How much wider they get.
        tunnel_widen: f32 = 0.07, 0.0 to 0.4;
        /// Size of their windings.
        tunnel_size: f32 = 70.0, 16.0 to 600.0;
        /// Radius of the narrow crawlways; 0 with crawl_widen 0 for none.
        crawl_width: f32 = 0.08, 0.0 to 0.4;
        /// How much wider they get.
        crawl_widen: f32 = 0.04, 0.0 to 0.4;
        /// Size of their windings.
        crawl_size: f32 = 24.0, 10.0 to 300.0;
        /// Where tunnels break through the surface: from where, and where wholly. Lower for more.
        entrances: Pair = (0.42, 0.58), -1.0 to 1.0;
        /// Where there are ravines, likewise.
        ravines: Pair = (0.15, 0.4), -1.0 to 1.0;
        /// Half a ravine's width at the top, at the least and at the most.
        ravine_width: Pair = (4.0, 10.0), 0.0 to 60.0;
        /// A ravine's depth, at the least and at the most.
        ravine_depth: Pair = (30.0, 80.0), 2.0 to 130.0;
        /// How rare moss is on cave walls: -1 for everywhere, 1 for none.
        moss_rarity: f32 = 0.4, -1.0 to 1.0;
        /// Size of its patches.
        moss_size: f32 = 40.0, 10.0 to 400.0;
    }
    /// Trees, grass, flowers and mushrooms.
    plants: Plants {
        /// Size of wooded and open regions.
        forest_size: f32 = 900.0, 100.0 to 20000.0;
        /// Where a forest begins and is closed. Lower for more forest.
        forest: Pair = (0.5, 0.56), -1.0 to 2.0;
        /// Share of the places in a closed forest that have a tree.
        forest_density: f32 = 0.9, 0.0 to 1.0;
        /// Size of clearings.
        clearing_size: f32 = 150.0, 30.0 to 3000.0;
        /// Share of the places in open country that have a tree.
        lone_trees: f32 = 0.012, 0.0 to 1.0;
        /// The same on the savanna, added.
        savanna_trees: f32 = 0.03, 0.0 to 1.0;
        /// Share of the places in a desert that have a cactus.
        cacti: f32 = 0.035, 0.0 to 1.0;
        /// Heights at which trees get fewer, and end.
        tree_line: Pair = (95.0, 160.0), 0.0 to 690.0;
        /// How much of the grass there is: 0 for none, 1 for all, up to 1.5 for no gaps on flat ground.
        grass: f32 = 1.0, 0.0 to 1.5;
        /// Share of the tufts that are flowers.
        flowers: f32 = 0.035, 0.0 to 1.0;
        /// The same on plains, added.
        plains_flowers: f32 = 0.14, 0.0 to 1.0;
        /// Share of places in a patch on a cave's floor that have mushrooms.
        mushrooms: f32 = 0.55, 0.0 to 1.0;
    }
}
