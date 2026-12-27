use bevy_math::prelude::*;

use super::*;
use crate::{edits::EditStore, land::{edited::{dug_top, shaded}, LandShadow}, terrain::CHUNK};
use atlas_voxel::{Material, Sample};

fn plainly(f: &(dyn Fn(usize) + Sync), n: usize) {
    (0..n).for_each(f);
}

fn fill(store: &mut EditStore, lo: IVec3, hi: IVec3, s: Sample) {
    for (z, y, x) in (lo.z..=hi.z).flat_map(|z| (lo.y..=hi.y).flat_map(move |y| (lo.x..=hi.x).map(move |x| (z, y, x)))) {
        store.set(IVec3::new(x, y, z), s);
    }
}

fn ask(key: NodeKey) -> Ask {
    Ask { key, bounds: (key.min().as_vec3(), key.max().as_vec3()), always: false }
}

fn work(store: &EditStore, changed: Vec<(IVec3, IVec3)>, asks: Vec<Ask>) -> Work {
    let (lo, hi) = Work::reach(&changed, &asks, &[]);
    Work { edits: store.overlay(lo, hi), changed, asks, trees: Vec::new() }
}

/// What a build of `key` would have for its light of the edits: `C`, and its shaded samples.
fn fresh(gen: &WorldGen, store: &EditStore, key: NodeKey) -> (Vec<f32>, Option<Vec<u64>>) {
    let (lo, hi) = light_box(key);
    let bits = EditBits::of(&store.overlay(lo, hi));
    let land = LandShadow::new(gen, Footprint::node(key), Some(&|column, height| dug_top(&bits, column, height)));
    (land.casters().to_vec(), shaded(&bits, key.sample_origin(), key.step(), CHUNK))
}

/// After every edit: a chunk that is skipped would be built with the light it had, and one that
/// is relit is given what a build would work out.
#[test]
fn a_skipped_chunk_keeps_its_light_and_a_relit_one_gets_a_builds() {
    let gen = WorldGen::default();
    let ground = gen.shape(150.0, 90.0).height as i32;
    let middle = NodeKey::holding(IVec3::new(150, ground, 90), 0).index;
    let keys: Vec<NodeKey> = [0, 1].into_iter().flat_map(|level| (0..27).map(move |i| NodeKey { level, index: (middle >> level as i32) + IVec3::new(i % 3, i / 3 % 3 - 1, i / 9 - 2) })).collect();
    let mut store = EditStore::default();
    let mut relighter = Relighter::new(gen.clone());
    let mut light: Vec<_> = keys.iter().map(|k| fresh(&gen, &store, *k)).collect();
    let (rock, air) = (Sample::new(250, Material::Stone), Sample::AIR);
    let at = |x, y, z| IVec3::new(150 + x, ground + y, 90 + z);
    let edits = [
        (at(-3, -6, 0), at(3, 4, 6), air),
        (at(-10, 1, 10), at(-6, 45, 14), rock),
        (at(-10, 20, 10), at(-6, 45, 14), air),
        // High over everything: nothing under it is out of its shade's way but by the reach.
        (at(0, 300, 0), at(5, 302, 5), rock),
        (at(-40, -30, 40), at(-20, 30, 60), air),
        (at(-40, -30, 40), at(-20, -10, 60), rock),
    ];
    let (mut skipped, mut relit) = (0, 0);
    for (n, (lo, hi, s)) in edits.into_iter().enumerate() {
        fill(&mut store, lo, hi, s);
        let plan = relighter.plan(work(&store, vec![(lo, hi)], keys.iter().map(|k| ask(*k)).collect()), plainly);
        assert_eq!(plan.made > 0, n == 0, "edit {n}: {} footprints made", plan.made);
        for (key, had) in keys.iter().zip(&mut light) {
            let want = fresh(&gen, &store, *key);
            match plan.relit.iter().find(|r| r.key == *key) {
                None => {
                    skipped += 1;
                    let (lo, hi) = (key.min().y as f32, key.max().y as f32);
                    for (i, (a, b)) in had.0.iter().zip(&want.0).enumerate() {
                        let same = |y| super::super::lit(y, *a) == super::super::lit(y, *b);
                        assert!(same(lo) && same(hi) && (a == b || a.max(*b) <= lo || a.min(*b) - SOFT >= hi), "edit {n}, {key:?} skipped, column {i}: C was {a}, is {b}");
                    }
                    assert!(had.1 == want.1 || !owned_differs(&had.1, &want.1), "edit {n}: {key:?} is skipped, and rock shades it otherwise");
                }
                Some(r) => {
                    relit += 1;
                    for (i, want) in want.0.iter().enumerate() {
                        let got = (r.land[i / 2] >> (16 * (i % 2)) & 0xffff) as f32 / 64.0 - 256.0;
                        // A build doesn't look at edits far under its chunk: all of it is over `C` then.
                        let under = got.max(*want) < key.min().y as f32;
                        assert!(under || (got - want).abs() <= 0.009, "edit {n}, {key:?}, column {i}: {got} for {want}");
                    }
                    assert!(want.1.is_none() || r.rock.is_some(), "edit {n}: {key:?} is in the shade of edited rock, and isn't told");
                }
            }
            *had = want;
        }
    }
    assert!(skipped > 30 && relit > 30, "{skipped} skipped, {relit} relit: that proves little");
    let (land, bits) = relighter.bytes();
    assert!(land <= KEPT * 160_000 && bits < 400_000, "{land} bytes of land, {bits} of edits");
}

/// Whether samples next to the chunk's own cells are shaded otherwise.
fn owned_differs(a: &Option<Vec<u64>>, b: &Option<Vec<u64>>) -> bool {
    let row = |r: &Option<Vec<u64>>, i: usize| r.as_ref().map_or(0, |r| r[i]);
    let own = (u64::MAX >> 3) << 2;
    (2..63).flat_map(|z| (2..63).map(move |y| y + 64 * z)).any(|i| (row(a, i) ^ row(b, i)) & own != 0)
}

/// Rock from a save is known to the first edit near it, and what the edit takes of it is news.
#[test]
fn edits_from_a_save_are_there_before_the_first_edit() {
    use crate::regions::{encode_edited, Blob, ChunkStore};
    let gen = WorldGen::default();
    let ground = gen.shape(150.0, 90.0).height as i32;
    let mut first = EditStore::default();
    let (lo, hi) = (IVec3::new(150, ground, 90), IVec3::new(154, ground + 40, 94));
    fill(&mut first, lo, hi, Sample::new(250, Material::Stone));
    let chunks = first.chunks().into_iter().map(|c| {
        let mask = first.edited_in(c);
        let base = c * 60 + 2;
        let samples: Vec<Sample> = (0..mask.len() as i32).map(|i| first.get(base + IVec3::new(i % 60, i / 60 % 60, i / 3600)).unwrap_or(Sample::AIR)).collect();
        (c, Blob { bytes: encode_edited(&samples, Some(&mask)), edited: true })
    });
    let mut store = EditStore::with_saved(ChunkStore::new(chunks));
    let key = NodeKey::holding(IVec3::new(180, ground, 60), 0);
    let mut relighter = Relighter::new(gen);
    // Something small far under the ground, out of the tower's way.
    let deep = IVec3::new(150, ground - 60, 90);
    store.set(deep, Sample::AIR);
    let plan = relighter.plan(work(&store, vec![(deep, deep)], vec![ask(key)]), plainly);
    assert!(plan.relit.is_empty(), "an edit nothing sees");
    assert!(plan.bricks.len() >= 3, "the saved tower goes to the card: {} bricks", plan.bricks.len());
    fill(&mut store, lo, hi, Sample::AIR);
    let plan = relighter.plan(work(&store, vec![(lo, hi)], vec![ask(key)]), plainly);
    assert_eq!(plan.relit.len(), 1, "the tower is gone, and so is its shadow");
    assert!(plan.relit[0].rock.is_none() && plan.bricks.iter().all(|b| b.1.iter().all(|w| *w == 0)));
}
