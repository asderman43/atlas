use super::*;
use crate::{edits::EditStore, land::{edited::dug_top, LandShadow}, terrain::STRIDE};
use atlas_voxel::{Material, Sample};

/// Digs, refills and builds over and over: what is kept is what is worked out afresh.
#[test]
fn kept_and_dug_into_it_is_as_worked_out_afresh() {
    let gen = WorldGen::default();
    let mut random = 11u32;
    let mut next = |n: i32| {
        random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (random >> 8) as i32 % n
    };
    for (level, index) in [(0, IVec2::new(2, 1)), (0, IVec2::new(-13, -4)), (1, IVec2::new(-7, 3))] {
        let f = Footprint { level, min: index * STRIDE as i32, n: UVec2::splat(STRIDE as u32 + 1) };
        let mut store = EditStore::default();
        let everywhere = |store: &EditStore| EditBits::of(&store.overlay(IVec3::splat(-9000), IVec3::splat(9000)));
        let mut kept = KeptShadow::new(&gen, f, &everywhere(&store));
        assert!(kept.bytes() < 160_000, "{} bytes a footprint", kept.bytes());
        let mut changes = 0;
        for round in 0..60 {
            let at = f.world(f.min) + IVec2::new(next(75) - 20, next(75)) * f.step();
            let ground = gen.shape(at.x as f32, at.y as f32).height as i32;
            let lo = IVec3::new(at.x, ground - next(30), at.y);
            // Mostly from over the ground down; some are tunnels.
            let top = if next(4) == 0 { ground - 5 } else { ground + 12 };
            let hi = IVec3::new(at.x + 3 + next(12), top.max(lo.y), at.y + 3 + next(12));
            let s = if next(3) == 0 { Sample::new(250, Material::Stone) } else { Sample::AIR };
            for (z, y, x) in (lo.z..=hi.z).flat_map(|z| (lo.y..=hi.y).flat_map(move |y| (lo.x..=hi.x).map(move |x| (z, y, x)))) {
                store.set(IVec3::new(x, y, z), s);
            }
            let edits = everywhere(&store);
            let before = kept.casters().to_vec();
            let range = kept.edited(&edits, lo, hi);
            let want = LandShadow::new(&gen, f, Some(&|column, height| dug_top(&edits, column, height)));
            for (i, (got, want)) in kept.casters().iter().zip(want.casters()).enumerate() {
                assert_eq!(got, want, "level {level}, round {round}, column {i}, {lo}..={hi}");
            }
            let changed = before.iter().zip(kept.casters()).filter(|(a, b)| a != b).flat_map(|(a, b)| [*a, *b]);
            let true_range = changed.fold(None, |r: Option<(f32, f32)>, v| Some(r.map_or((v, v), |(a, b)| (a.min(v), b.max(v)))));
            assert_eq!(range, true_range, "level {level}, round {round}");
            changes += range.is_some() as u32;
        }
        assert!(changes > 8, "level {level}: only {changes} of 60 edits changed anything");
    }
}
