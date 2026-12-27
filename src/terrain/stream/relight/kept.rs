//! What a build keeps for its light to be written anew.

use std::sync::Arc;

use atlas_mesh::{sky::Sky, Masks};
use atlas_world::{around::{loss, Shape, What}, edits::Overlay, generator::WorldGen, land::{relight::LEVEL, rim::Rim, LandShadow}, lod::{BoundsCache, NodeKey}};

pub(in crate::terrain::stream) enum Kept {
    Ground {
        /// Its solid samples: they stay on the card while the chunk is there.
        solid: Box<[u64]>,
        /// What of them is asked here.
        shape: Arc<Shape>,
        /// The edits its light saw: [`atlas_world::edits::EditStore::stamp`].
        stamp: u64,
        sun: SunKept,
    },
    /// Without a surface.
    Plain {
        solid: bool,
        /// Whether the generator's height says otherwise.
        news: bool,
    },
}

/// What shade from other chunks is worked out from ([`super::suns`]).
pub(in crate::terrain::stream) struct SunKept {
    pub(in crate::terrain::stream) rim: Arc<Rim>,
    pub(super) land: Arc<LandShadow>,
    /// There were edits its light could see.
    pub(super) edits: bool,
}

impl Kept {
    /// Of a build with samples: `sky` is the light it gave its vertices, `land` the shadow over them
    /// (`None` without a surface), `sunward` the edits its light saw.
    pub(in crate::terrain::stream) fn of(key: NodeKey, gen: &WorldGen, cache: &BoundsCache, land: Option<Arc<LandShadow>>, masks: Masks, sky: &Sky, sunward: &Overlay) -> Option<Kept> {
        if key.level > LEVEL {
            return None;
        }
        let Some(land) = land else {
            let solid = masks.row(masks.size() / 2, masks.size() / 2) & 1 << 32 != 0;
            return Some(Kept::Plain { solid, news: What::is_news(solid, key, gen, cache.ground()) });
        };
        // Its light is to be worked out on the frame's thread.
        cache.ground().prepare(gen, key);
        let shape = Arc::new(Shape::of(&masks, sky, loss(key.level)));
        let rim = Arc::new(Rim::of(&masks, land.casters(), key.sample_origin().y, key.step()));
        let sun = SunKept { rim, land, edits: !sunward.is_empty() };
        Some(Kept::Ground { solid: masks.into_rows(), shape, stamp: sunward.stamp(), sun })
    }
}
