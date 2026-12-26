//! Far chunks (`visibility::far`): all there and drawn but for those under the ground, and
//! those too once dug into.

use super::*;

/// The wanted far chunks with a surface, and whether each lies wholly under the ground: by
/// samples and ground made afresh.
fn surfaces(lod: &TerrainLod, edits: &EditStore) -> Vec<(NodeKey, bool)> {
    let cache = BoundsCache::default();
    let surface = |k: &NodeKey| {
        let lo = k.sample_origin();
        node_buffer(*k, &lod.gen, &edits.overlay(lo, lo + CHUNK as i32 * k.step()), &cache)?;
        Some((*k, k.max().y as f32 <= cache.lowest_ground(*k).unwrap() - 4.0))
    };
    lod.wanted().iter().filter(|k| k.level >= 4).filter_map(surface).collect()
}

#[test]
fn far_chunks_are_there_but_for_those_under_the_ground() {
    let mut app = world(150.0, 120.0, 3.0);
    let w = app.world();
    let (lod, culling) = (w.resource::<TerrainLod>(), w.resource::<Culling>());
    let (buried, open): (Vec<_>, Vec<_>) = surfaces(lod, w.resource::<EditStore>()).into_iter().partition(|s| s.1);
    assert!(open.len() > 10 && !buried.is_empty(), "{} open and {} under the ground: the view proves little", open.len(), buried.len());
    for &(key, _) in &open {
        assert!(lod.is_shown(key) && !culling.hides(key) && !lod.is_beyond(key), "{key:?}: shown {}, hidden {}, not there {}", lod.is_shown(key), culling.hides(key), lod.is_beyond(key));
    }
    for &(key, _) in &buried {
        assert!(lod.is_beyond(key) && !lod.parts().contains_key(&key), "{key:?} lies under the ground, and is there");
    }
    // Dug down into one, from just above the ground to below its top.
    let key = buried.iter().map(|b| b.0).min_by_key(|k| (k.level, k.index.to_array())).unwrap();
    let middle = (key.min() + key.max()) / 2;
    let ground = lod.gen.shape(middle.x as f32, middle.z as f32).height as i32;
    let (lo, hi) = (IVec3::new(middle.x - 16, key.max().y - 64, middle.z - 16), IVec3::new(middle.x + 16, ground + 2, middle.z + 16));
    let mut edits = app.world_mut().resource_mut::<EditStore>();
    for y in lo.y..=hi.y {
        for z in lo.z..=hi.z {
            for x in lo.x..=hi.x {
                edits.set(IVec3::new(x, y, z), Sample::new(0, Material::Stone));
            }
        }
    }
    app.world_mut().resource_mut::<TerrainLod>().edited(lo, hi);
    rest(&mut app, "dug far off");
    let w = app.world();
    let (lod, culling) = (w.resource::<TerrainLod>(), w.resource::<Culling>());
    assert!(lod.wanted().contains(&key) && lod.is_shown(key) && !culling.hides(key) && !lod.is_beyond(key), "{key:?} was dug into, and isn't built");
    assert!(lod.parts().contains_key(&key), "{key:?} was dug into, and has no mesh");
}
