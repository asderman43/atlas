//! Far chunks (`visibility::far`): all there and drawn, whatever lies before them.

use super::{super::far::is_far, *};

/// Those under the ground too: ravines and cave mouths open into them.
#[test]
fn every_far_chunk_with_a_surface_is_there_and_drawn() {
    let mut app = world(150.0, 120.0, 3.0);
    let samples = Samples::of(app.world().resource::<TerrainLod>(), app.world().resource::<EditStore>());
    let there: Vec<NodeKey> = samples.0.iter().filter(|(k, of)| is_far(**k) && of.is_ok()).map(|(k, _)| *k).collect();
    let under = there.iter().filter(|k| k.index.y < 0).count();
    assert!(there.len() > 20 && under > 5, "{} far, {under} of them below 0: the view proves little", there.len());
    let hold = |app: &App, what: &str| {
        let (lod, culling) = (app.world().resource::<TerrainLod>(), app.world().resource::<Culling>());
        for &key in &there {
            assert!(lod.is_shown(key) && !culling.hides(key) && !lod.is_beyond(key), "{what}: {key:?}: shown {}, hidden {}, not there {}", lod.is_shown(key), culling.hides(key), lod.is_beyond(key));
        }
    };
    hold(&app, "built");
    // Built again after a change, they are there still.
    let (lo, hi) = (there[0].min(), there[0].min() + 8);
    app.world_mut().resource_mut::<TerrainLod>().edited(lo, hi);
    rest(&mut app, "changed");
    hold(&app, "changed");
}
