use std::sync::Arc;

use bevy_math::prelude::*;

use atlas_mesh::{sun::Sun, Masks};
use atlas_voxel::{Material, Sample};

use super::*;
use crate::{
    edits::EditStore,
    foliage::{place, reaching, Felled, Kind},
    land::relight::{Relighter, TreeAsk, Work},
    lod::{node_buffer, BoundsCache, LEVELS},
    terrain::CHUNK,
};

/// The middle of a wood at the foot of a mountain that keeps the sun off it.
const SHADED: IVec2 = IVec2::new(-298, -1138);

fn fill(store: &mut EditStore, lo: IVec3, hi: IVec3, s: Sample) {
    for (z, y, x) in (lo.z..=hi.z).flat_map(|z| (lo.y..=hi.y).flat_map(move |y| (lo.x..=hi.x).map(move |x| (z, y, x)))) {
        store.set(IVec3::new(x, y, z), s);
    }
}

fn rock() -> Sample {
    Sample::new(250, Material::Stone)
}

fn over(gen: &WorldGen, at: IVec2, level: u8) -> NodeKey {
    NodeKey::holding(IVec3::new(at.x, gen.shape(at.x as f32, at.y as f32).height as i32, at.y), level)
}

/// The trees of a node as a build lights them, and its samples.
fn built(gen: &WorldGen, store: &EditStore, key: NodeKey) -> (Vec<Tree>, Masks) {
    let lo = key.sample_origin();
    let buffer = node_buffer(key, gen, &store.overlay(lo, lo + CHUNK as i32 * key.step()), &BoundsCache::default()).expect("a node with a surface");
    let masks = Masks::of_buffer(&buffer);
    let (lo, hi) = light_box(key);
    let edits = EditBits::of(&store.overlay(lo, hi));
    let mut trees = place(gen, key, &buffer, &Felled::default());
    let land = LandShadow::new(gen, Footprint::node(key), Some(&|column, height| dug_top(&edits, column, height)));
    light(&mut trees, key, gen, &masks, &edits, |p| land.sun(p));
    (trees, masks)
}

/// Near by, in the distance and as cards: each tree has the land test times the near test, and
/// a wood behind a mountain is dark at every level.
#[test]
fn a_wood_behind_a_mountain_is_dark_at_every_level() {
    let gen = WorldGen::default();
    for level in 0..LEVELS {
        let key = over(&gen, SHADED, level);
        let (trees, masks) = built(&gen, &EditStore::default(), key);
        let land = LandShadow::new(&gen, Footprint::node(key), None);
        let to_buffer = |p: Vec3| (p - key.sample_origin().as_vec3()) / key.step() as f32;
        let open_land = |_| 1.0;
        let sun = Sun::of(&masks, &open_land);
        for t in &trees {
            let at = t.root + Vec3::Y * t.height() * 2.0 / 3.0;
            // (The sweep has no answer over the buffer: nothing is there.)
            let near = if to_buffer(at).y > 63.0 { 1.0 } else { sun.at(&masks, to_buffer(at)) };
            let want = land.sun(at) * near * 255.0;
            assert!((t.light.sun as f32 - want).abs() <= 1.0, "level {level}, {t:?}: the two tests give {want}");
            assert_eq!(t.light.sky, 255, "level {level}: under open sky");
        }
        let wood: Vec<&Tree> = trees.iter().filter(|t| (t.root.xz() - SHADED.as_vec2()).abs().max_element() < 50.0).collect();
        let lit = wood.iter().filter(|t| t.light.sun > 25).count();
        let least = [15, 40, 40, 10, 2, 0, 0][level as usize];
        assert!(wood.len() >= least, "level {level}: {} trees", wood.len());
        assert!(lit * 10 <= wood.len(), "level {level}: {lit} of {} trees stand in the sun", wood.len());
    }
}

/// After every edit, the trees that get other light are those a build would give another, and it
/// is the build's, to the bit; the rest are left.
#[test]
fn an_edit_changes_the_trees_a_build_would_change() {
    let gen = WorldGen::default();
    let middle = IVec2::new(1742, 182);
    let ground = gen.shape(middle.x as f32, middle.y as f32).height as i32;
    let keys: Vec<NodeKey> = [0, 1].into_iter().flat_map(|level| (0..9).map(move |i| (level, IVec3::new(i % 3 - 1, 0, i / 3 - 1)))).map(|(level, by)| NodeKey { level, index: over(&gen, middle, level).index + by }).collect();
    let mut store = EditStore::default();
    let mut relighter = Relighter::new(gen.clone());
    let mut had: Vec<Arc<[Tree]>> = keys.iter().map(|k| built(&gen, &store, *k).0.into()).collect();
    assert!(had.iter().map(|t| t.len()).sum::<usize>() > 500, "few trees: proves little");
    let at = |x, y, z| IVec3::new(middle.x + x, ground + y, middle.y + z);
    // High enough that none is in a chunk of the wood: there it would be built again.
    let edits = [
        ("a tower", at(-90, 100, 60), at(-80, 170, 70), rock()),
        ("half of it dug away", at(-90, 100, 60), at(-80, 130, 70), Sample::AIR),
        ("a roof", at(0, 64, 0), at(50, 66, 50), rock()),
        ("a hole in it", at(20, 64, 20), at(26, 66, 26), Sample::AIR),
        ("something far away", at(400, 100, -400), at(405, 105, -395), rock()),
    ];
    for (what, lo, hi, s) in edits {
        fill(&mut store, lo, hi, s);
        let changed = vec![(lo, hi)];
        let trees: Vec<TreeAsk> = keys.iter().zip(&had).map(|(key, trees)| TreeAsk { key: *key, trees: trees.clone() }).collect();
        let (from, to) = Work::reach(&changed, &[], &trees);
        let plan = relighter.plan(Work { edits: store.overlay(from, to), changed, asks: Vec::new(), trees }, |f, n| (0..n).for_each(f));
        let mut other = 0;
        for (key, had) in keys.iter().zip(&mut had) {
            // One the edit is in is built again, and may lose trees.
            let (origin, size) = (key.sample_origin(), CHUNK as i32 * key.step());
            let want = built(&gen, &store, *key).0;
            if lo.cmplt(origin + size).all() && hi.cmpge(origin).all() {
                *had = want.into();
                continue;
            }
            let got = plan.trees.iter().find(|a| a.key == *key).map(|a| &a.trees);
            assert_eq!(got.is_some(), had[..] != want[..], "{what}: {key:?}");
            let got = got.unwrap_or(had).clone();
            for (got, want) in got.iter().zip(&want) {
                assert_eq!(got, want, "{what}: {key:?}");
            }
            other += had.iter().zip(got.iter()).filter(|(a, b)| a != b).count();
            *had = got;
        }
        eprintln!("{what}: {other} trees have other light");
        assert_eq!(other == 0, what == "something far away", "{what}: {other} trees have other light");
    }
}

/// A tree of an open plain at `(x, z)`, and its node.
fn lone(gen: &WorldGen, at: IVec2) -> (NodeKey, Tree) {
    let root = Vec3::new(at.x as f32 + 0.5, gen.shape(at.x as f32, at.y as f32).height, at.y as f32 + 0.5);
    let tree = Tree { cell: IVec2::ZERO, root, kind: Kind::Broadleaf, scale: 1.0, yaw: 0.0, lean: Vec2::ZERO, tint: 0.0, dry: 0.0, autumn: 0.0, light: TreeLight::OPEN };
    (NodeKey::holding(root.as_ivec3(), 0), tree)
}

fn shone(gen: &WorldGen, store: &EditStore, key: NodeKey, tree: Tree) -> TreeLight {
    let (lo, hi) = light_box(key);
    let mut trees = [tree];
    light_alone(&mut trees, key, gen, &EditBits::of(&store.overlay(lo, hi)), &[]);
    trees[0].light
}

/// Under a roof light comes from its edge, a level less a unit; with walls round it none does,
/// and the tree is black.
#[test]
fn a_tree_under_a_roof_is_dark_and_one_walled_in_is_black() {
    let gen = WorldGen::default();
    // (In the middle of a chunk, so that nothing is out of its sight.)
    let (key, tree) = lone(&gen, IVec2::new(1712, 152));
    let at = tree.lit_at().floor().as_ivec3();
    let open = shone(&gen, &EditStore::default(), key, tree);
    assert_eq!((open.sun, open.sky), (255, 255));
    for (half, level) in [(4, 10), (9, 5), (13, 1), (14, 0), (40, 0)] {
        let mut store = EditStore::default();
        fill(&mut store, at + IVec3::new(-half, 5, -half), at + IVec3::new(half, 6, half), rock());
        let light = shone(&gen, &store, key, tree);
        assert_eq!(light.sky, level * 17, "a roof {half} out");
        assert_eq!(light.sun == 0, half >= 6, "a roof {half} out, 5 up: {light:?}");
    }
    let mut store = EditStore::default();
    fill(&mut store, at + IVec3::new(-5, -20, -5), at + IVec3::new(5, 6, 5), rock());
    fill(&mut store, at + IVec3::new(-4, -5, -4), at + IVec3::new(4, 5, 4), Sample::AIR);
    let light = shone(&gen, &store, key, tree);
    assert_eq!((light.sun, light.sky), (0, 0), "walled in");
    // A door.
    fill(&mut store, at + IVec3::new(5, -2, 0), at + IVec3::new(5, 0, 0), Sample::AIR);
    let light = shone(&gen, &store, key, tree);
    assert_eq!((light.sun, light.sky), (0, 9 * 17), "a door six units away");
}

/// The trees of a node that isn't there are lit as the node's own, but for its own rock, and
/// that too if it was known.
#[test]
fn trees_without_their_chunk_have_the_lands_light() {
    let gen = WorldGen::default();
    let mut store = EditStore::default();
    let mut shaded = 0;
    for at in [SHADED, IVec2::new(-298, -778), IVec2::new(1742, 182)] {
        let ground = gen.shape(at.x as f32, at.y as f32).height as i32;
        fill(&mut store, IVec3::new(at.x - 90, ground + 90, at.y + 70), IVec3::new(at.x - 60, ground + 140, at.y + 100), rock());
        for level in 0..3 {
            let key = over(&gen, at, level);
            let (whole, _) = built(&gen, &store, key);
            let (lo, hi) = light_box(key);
            let bits = EditBits::of(&store.overlay(lo, hi));
            let (lo, hi) = (key.min().as_vec3(), key.max().as_vec3());
            let mut few = reaching(&gen, key, &[(lo.with_x(hi.x - 1.0), hi + 60.0)], 1.0, 0.4, &Default::default(), &Felled::default());
            for known in [&[][..], &whole] {
                light_alone(&mut few, key, &gen, &bits, known);
                for t in &few {
                    let own = whole.iter().find(|w| w.cell == t.cell).expect("one of the node's").light;
                    let near = if known.is_empty() { 255 } else { own.near };
                    assert_eq!((t.light.near, t.light.sky), (near, own.sky), "{key:?}: {t:?}");
                    // Its chunk's rock can only take from it.
                    let same = t.light.sun.abs_diff(own.sun) <= 1 || near > own.near && t.light.sun > own.sun;
                    assert!(same, "{key:?}: {t:?} has {own:?} in its chunk");
                    shaded += (t.light.sun < 128) as usize;
                }
            }
        }
    }
    assert!(shaded > 10, "{shaded} in the shade: proves little");
}
