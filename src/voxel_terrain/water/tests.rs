//! Water simulation tests.

use bevy::math::UVec3;

use super::*;
use crate::voxel_terrain::isosurface::{density_from_distance, Material, Sample};

/// A closed tank: ground at y = 0..1, walls on the side columns, open
/// above.
fn tank(dims: UVec3) -> WaterSim {
    let mut g = WaterSim::new(dims);
    g.params = WaterParams { drain_edges: false, edge_level: 0, drain_floor: false, evaporate_at: 0, source_water: false };
    for z in 0..dims.z {
        for x in 0..dims.x {
            let wall = x == 0 || z == 0 || x + 1 == dims.x || z + 1 == dims.z;
            if wall {
                g.set_rooms(x, z, &[]);
            } else {
                g.set_rooms(x, z, &[(FULL, dims.y * FULL)]);
            }
        }
    }
    g
}

/// Surfaces of every wet room, in units.
fn surfaces(g: &WaterSim) -> Vec<u32> {
    let d = g.dims();
    let mut out = Vec::new();
    for z in 0..d.z {
        for x in 0..d.x {
            for r in &g.column(x, z).rooms {
                if r.water > 0 {
                    out.push(r.surface());
                }
            }
        }
    }
    out
}

#[test]
fn water_is_conserved() {
    let mut g = tank(UVec3::new(10, 10, 10));
    g.add(UVec3::new(3, 8, 3), FULL);
    g.add(UVec3::new(6, 5, 2), 700);
    g.add(UVec3::new(2, 1, 7), 3 * FULL);
    let total = g.total();
    for _ in 0..400 {
        g.step();
        assert_eq!(g.total(), total);
    }
}

#[test]
fn water_added_high_lands_on_the_floor_as_a_waterfall() {
    let mut g = tank(UVec3::new(5, 10, 5));
    g.add(UVec3::new(2, 8, 2), 300);
    let col = g.column(2, 2);
    assert_eq!(col.rooms[0].water, 300);
    assert_eq!(col.falls.len(), 1);
    assert!(col.falls[0].top > 8 * FULL && col.falls[0].bottom == FULL + 300);
}

#[test]
fn a_pool_settles_flat_and_goes_quiet() {
    let mut g = tank(UVec3::new(12, 8, 12));
    for _ in 0..30 {
        g.add(UVec3::new(3, 6, 3), FULL);
        g.step();
    }
    let ticks = g.settle(5000);
    assert!(ticks < 5000, "never settled ({} active)", g.active_count());
    let s = surfaces(&g);
    let (lo, hi) = (*s.iter().min().unwrap(), *s.iter().max().unwrap());
    // 30 cells over 100 floor columns: under a third of a cell deep, flat
    // to a fiftieth of a cell.
    assert!(hi - lo <= FULL / 50, "surface not flat: {lo}..{hi}");
    assert_eq!(s.len(), 100, "didn't spread over the whole floor");
}

#[test]
fn momentum_carries_a_wave_across() {
    // A dam break: water released at one end reaches the far end sooner
    // than a diffusion would, and overshoots before settling.
    let mut g = tank(UVec3::new(24, 6, 3));
    for x in 1..5 {
        g.add(UVec3::new(x, 1, 1), 3 * FULL);
    }
    let far = |g: &WaterSim| g.column(22, 1).rooms[0].water;
    let mut reached = None;
    for t in 0..200 {
        g.step();
        if reached.is_none() && far(&g) > 0 {
            reached = Some(t);
        }
    }
    let reached = reached.expect("the wave never arrived");
    assert!(reached < 60, "the wave took {reached} ticks");
}

#[test]
fn a_u_tube_equalises() {
    // Two shafts joined by a tunnel at the bottom: the middle columns have a
    // one-cell room under rock.
    let dims = UVec3::new(9, 12, 3);
    let mut g = tank(dims);
    for x in 3..6 {
        g.set_rooms(x, 1, &[(FULL, 2 * FULL)]);
    }
    for x in 1..3 {
        g.add(UVec3::new(x, 1, 1), 9 * FULL);
    }
    g.settle(30_000);
    let height = |x: u32| g.column(x, 1).rooms[0].surface() as f32 / FULL as f32;
    let (left, right) = (height(1), height(7));
    assert!(right > 3.0, "pressure never pushed water up the right shaft ({right})");
    assert!((left - right).abs() < 0.2, "shafts at {left} and {right}");
}

#[test]
fn stacked_rooms_keep_their_own_water() {
    // A cave under a ledge: the column has a room below rock and one above.
    let mut g = tank(UVec3::new(5, 10, 5));
    g.set_rooms(2, 2, &[(FULL, 3 * FULL), (5 * FULL, 10 * FULL)]);
    g.add(UVec3::new(2, 7, 2), 500);
    let col = g.column(2, 2);
    assert_eq!(col.rooms[1].water, 500, "water fell through the rock");
    assert_eq!(col.rooms[0].water, 0);
}

#[test]
fn a_source_never_rises_above_itself() {
    let mut g = tank(UVec3::new(6, 8, 6));
    g.sources.push(Source { cell: UVec3::new(2, 3, 2), rate: 200 });
    for _ in 0..3000 {
        g.step();
    }
    for s in surfaces(&g) {
        assert!(s <= 4 * FULL + 2 * MIN_HEAD, "water above the source: {s}");
    }
    assert!(g.column(3, 3).rooms[0].surface() >= 4 * FULL - 4 * MIN_HEAD, "never filled up to the source");
}

#[test]
fn a_ledge_makes_a_steady_waterfall() {
    // A high shelf (columns x < 3) fed by a source, dropping onto a low floor.
    let dims = UVec3::new(10, 12, 3);
    let mut g = tank(dims);
    for x in 1..3 {
        g.set_rooms(x, 1, &[(8 * FULL, 12 * FULL)]);
    }
    g.sources.push(Source { cell: UVec3::new(1, 8, 1), rate: 150 });
    // Before the closed tank fills up to the ledge.
    for _ in 0..100 {
        g.step();
    }
    let col = g.column(3, 1);
    assert_eq!(col.falls.len(), 1, "no waterfall off the ledge");
    let f = &col.falls[0];
    assert_eq!(f.top, 8 * FULL);
    assert!(f.bottom < 5 * FULL, "fall ends at {}", f.bottom);
    assert!((100.0..=200.0).contains(&f.rate), "fall rate {}", f.rate);
}

#[test]
fn edges_drain() {
    let mut g = WaterSim::new(UVec3::new(6, 3, 6));
    g.params = WaterParams::default();
    for z in 0..6 {
        for x in 0..6 {
            g.set_rooms(x, z, &[(FULL, 3 * FULL)]);
        }
    }
    g.add(UVec3::new(3, 1, 3), FULL);
    g.settle(2000);
    assert_eq!(g.total(), 0, "water should have run off the edge");
}

/// A one-chunk terrain with a flat floor at `height`.
fn flat_terrain(height: f32) -> Terrain {
    let mut t = Terrain::new(UVec3::ONE);
    let [nx, ny, nz] = t.dims();
    for z in 0..nz {
        for y in 0..ny {
            for x in 0..nx {
                let d = density_from_distance(height - y as f32);
                t.set(x, y, z, Sample::new(d, Material::Grass));
            }
        }
    }
    t
}

#[test]
fn rooms_come_from_the_terrain_crossing() {
    let t = flat_terrain(10.3);
    let g = WaterSim::for_terrain(&t);
    let col = g.column(5, 5);
    assert_eq!(col.rooms.len(), 1);
    // The mesher's crossing on the cell's vertical edges, as water units.
    let (lo, hi) = (t.get(5, 10, 5).density(), t.get(5, 11, 5).density());
    let expected = 10 * FULL + (crossing_t(lo, hi) * FULL as f32).round() as u32;
    assert_eq!(col.rooms[0].lo, expected);
    assert!((col.rooms[0].lo as f32 / FULL as f32 - 10.3).abs() < 0.02);
    assert_eq!(col.rooms[0].hi, g.dims().y * FULL);
}

#[test]
fn raising_the_ground_lifts_the_water() {
    let mut t = flat_terrain(10.3);
    let mut g = WaterSim::for_terrain(&t);
    g.params = WaterParams { drain_edges: false, edge_level: 0, drain_floor: false, evaporate_at: 0, source_water: false };
    let c = UVec3::new(20, 10, 20);
    g.add(c, 600);
    let total = g.total();
    // Rock up to 11.6 under that column.
    for y in 0..14 {
        for (dx, dz) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
            let d = density_from_distance(11.6 - y as f32);
            t.set(20 + dx, y, 20 + dz, Sample::new(d, Material::Stone));
        }
    }
    g.update_terrain(&t, c, c);
    assert_eq!(g.total(), total, "displaced water was lost");
    let room = &g.column(20, 20).rooms[0];
    assert!(room.lo > 11 * FULL && room.water == 600, "the water didn't ride up");
}


/// Source water (`docs/source-water.md`): a tank with `source_water` on.
fn source_tank(dims: UVec3) -> WaterSim {
    let mut g = tank(dims);
    g.params.source_water = true;
    g
}

/// Water held plus water that vanished: what the source rules conserve.
fn accounted(g: &WaterSim) -> u64 {
    g.total() + g.vanished
}

#[test]
fn a_thin_spread_goes_when_the_pour_stops() {
    // 3 cells over a 10×10 floor: a film a third of a cell deep, too thin
    // to settle. It runs on while poured, and goes once the pour stops.
    let mut g = source_tank(UVec3::new(12, 8, 12));
    for _ in 0..3 {
        g.add(UVec3::new(5, 5, 5), FULL);
        g.step();
    }
    let poured = accounted(&g);
    for _ in 0..2000 {
        g.step();
    }
    assert_eq!(accounted(&g), poured, "every unit is held or vanished");
    assert!(g.total() < poured / 10, "{} of {poured} units left", g.total());
}

#[test]
fn a_filled_pond_settles_and_stays() {
    // A 3×3 pit two cells deep in a floor otherwise solid to y = 3: the
    // water poured in comes to rest deep enough to settle.
    let mut g = source_tank(UVec3::new(9, 8, 9));
    for z in 1..8 {
        for x in 1..8 {
            let pit = (3..6).contains(&x) && (3..6).contains(&z);
            g.set_rooms(x, z, &[(if pit { FULL } else { 3 * FULL }, 8 * FULL)]);
        }
    }
    for _ in 0..12 {
        g.add(UVec3::new(4, 6, 4), FULL);
        g.step();
    }
    for _ in 0..400 {
        g.step();
    }
    let pond: Vec<&Room> = (3..6).flat_map(|z| (3..6).map(move |x| (x, z))).map(|(x, z)| &g.column(x, z).rooms[0]).collect();
    assert!(pond.iter().all(|r| r.source), "the pond settled into sources: {:?}", pond.iter().map(|r| (r.water, r.source, r.still, r.flux)).collect::<Vec<_>>());
    let held = g.total();
    assert!(held > 8 * FULL as u64, "most of it stayed: {held}");
    for _ in 0..1000 {
        g.step();
    }
    assert_eq!(g.total(), held, "a source stays");
}

#[test]
fn a_stream_dries_up_when_its_source_stops() {
    // A spring at one end of a long trough: the water runs along it while
    // it flows, and is gone some time after it stops.
    let mut g = source_tank(UVec3::new(30, 6, 5));
    // Open at the far end, which drains: the stream runs out there.
    g.params.drain_edges = true;
    for z in 1..4 {
        g.set_rooms(29, z, &[(FULL, 6 * FULL)]);
    }
    g.sources.push(Source { cell: UVec3::new(1, 2, 2), rate: FULL / 4 });
    for _ in 0..600 {
        g.step();
    }
    assert!(g.column(20, 2).rooms[0].water > 0, "the stream reached along the trough");
    g.sources.clear();
    for _ in 0..3000 {
        g.step();
    }
    assert!(g.total() < FULL as u64, "{} units left after the spring stopped", g.total());
}

#[test]
fn still_water_between_two_sources_becomes_one() {
    // Minecraft's rule: two source columns either side of a flowing one at
    // their level make it a source.
    let mut g = source_tank(UVec3::new(5, 4, 3));
    for x in [1, 3] {
        g.set_column_water(g.column_index(x, 1), &[(FULL, FULL / 4, [0.0; 4])]);
    }
    g.add(UVec3::new(2, 1, 1), FULL / 4);
    for _ in 0..20 {
        g.step();
    }
    assert!(g.column(2, 1).rooms[0].source, "the middle became a source");
}

#[test]
fn only_rooms_open_upward_flood() {
    // Deep down, under the sea's level: one column's top room is a sealed
    // cave (rock above it to the window's top), the other's runs up out of
    // the window (a shaft to the sea).
    let mut g = WaterSim::new(UVec3::new(2, 8, 1));
    g.params = WaterParams { drain_edges: false, edge_level: 0, drain_floor: false, evaporate_at: 0, source_water: false };
    g.set_rooms(0, 0, &[(FULL, 4 * FULL)]);
    g.set_rooms(1, 0, &[(FULL, 8 * FULL)]);
    let level = 20.0;
    assert!(g.flood_state(g.column_index(0, 0), level).is_empty(), "sealed cave flooded");
    assert_eq!(g.flood_state(g.column_index(1, 0), level), vec![(FULL, 7 * FULL, [0.0; 4])]);
    g.flood_below(level, UVec3::ZERO, UVec3::new(1, 7, 0));
    assert_eq!(g.column(0, 0).rooms[0].water, 0);
    assert_eq!(g.column(1, 0).rooms[0].water, 7 * FULL);
}

#[test]
fn sleeping_the_still_columns_changes_no_tick() {
    // A new sim wakes every column (as a moved window's does). Letting the
    // still ones sleep first, the ticks after come out exactly as without.
    for source_water in [false, true] {
        let mut g = tank(UVec3::new(30, 6, 12));
        g.params.source_water = source_water;
        for z in 1..11 {
            for x in 1..29 {
                g.add(UVec3::new(x, 1, z), FULL);
            }
        }
        for x in 1..4 {
            g.add(UVec3::new(x, 1, 5), 3 * FULL);
        }
        let awake = g.active_count();
        let (mut full, mut slept) = (g.clone(), g.clone());
        slept.sleep_still();
        // (With source water this unfed water all drains: nothing sleeps.)
        assert!(source_water || slept.active_count() < awake / 2, "{} of {awake} still awake", slept.active_count());
        let d = g.dims();
        for t in 0..40 {
            full.step();
            slept.step();
            for i in 0..(d.x * d.z) as usize {
                assert_eq!(full.column_water(i), slept.column_water(i), "column {i} after tick {t} (source water {source_water})");
            }
        }
    }
}

#[test]
fn a_shallow_ditch_off_a_lake_fills_and_settles() {
    // A lake of source water (surface at 3 cells) and a one-wide ditch off
    // its shore, floored a quarter cell under the lake's level: too thin
    // to settle as flowing water, but joined to the lake. It must fill to
    // the lake's level and stay, not drain and refill for ever.
    let mut g = source_tank(UVec3::new(14, 8, 9));
    for z in 1..8 {
        for x in 1..13 {
            let lake = x < 6;
            let ditch = !lake && z == 4;
            let floor = if lake { FULL } else if ditch { 3 * FULL - FULL / 4 } else { 4 * FULL };
            g.set_rooms(x, z, &[(floor, 8 * FULL)]);
            if lake {
                let i = g.column_index(x, z);
                g.set_column_water(i, &[(FULL, 2 * FULL, [0.0; 4])]);
                g.columns[i].rooms[0].source = true;
            }
        }
    }
    for _ in 0..600 {
        g.step();
    }
    // Level with the lake (which filling it lowered a little).
    let lake = g.column(3, 4).rooms[0].surface();
    let ditch: Vec<(u32, bool)> = (6..13).map(|x| &g.column(x, 4).rooms[0]).map(|r| (r.surface(), r.source)).collect();
    assert!(ditch.iter().all(|&(s, source)| source && s.abs_diff(lake) <= 4 * MIN_HEAD), "the ditch settled at the lake's level {lake}: {ditch:?}");
    let (held, vanished) = (g.total(), g.vanished);
    for _ in 0..600 {
        g.step();
    }
    assert_eq!((g.total(), g.vanished), (held, vanished), "nothing drains away once settled");
}
