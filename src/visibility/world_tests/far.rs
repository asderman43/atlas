//! Far chunks (`visibility::far`): all there and drawn, whatever lies before them.

use super::*;

/// Those under the ground too: ravines and cave mouths open into them.
#[test]
fn every_far_chunk_with_a_surface_is_there_and_drawn() {
    let mut app = world(150.0, 120.0, 3.0);
    let samples = Samples::of(app.world().resource::<TerrainLod>(), app.world().resource::<EditStore>());
    let far: Vec<NodeKey> = samples.0.iter().filter(|(k, of)| k.level >= 4 && of.is_ok()).map(|(k, _)| *k).collect();
    let under = far.iter().filter(|k| k.index.y < 0).count();
    assert!(far.len() > 20 && under > 5, "{} far, {under} of them below 0: the view proves little", far.len());
    let hold = |app: &App, what: &str| {
        let (lod, culling) = (app.world().resource::<TerrainLod>(), app.world().resource::<Culling>());
        for &key in &far {
            assert!(lod.is_shown(key) && !culling.hides(key) && !lod.is_beyond(key), "{what}: {key:?}: shown {}, hidden {}, not there {}", lod.is_shown(key), culling.hides(key), lod.is_beyond(key));
        }
    };
    hold(&app, "built");
    // Built again after a change, they are there still.
    let (lo, hi) = (far[0].min(), far[0].min() + 8);
    app.world_mut().resource_mut::<TerrainLod>().edited(lo, hi);
    rest(&mut app, "changed");
    hold(&app, "changed");
}
