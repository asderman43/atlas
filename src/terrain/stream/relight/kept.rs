//! What a build keeps for its light to be written anew.

use std::sync::Arc;

use atlas_mesh::{sky::Sky, Masks, Packed};
use atlas_world::{around::{loss, Shape, What}, generator::WorldGen, land::relight::LEVEL, lod::{BoundsCache, NodeKey}};

pub(in crate::terrain::stream) enum Kept {
    Ground {
        /// Its solid samples: they stay on the card while the chunk is there.
        solid: Box<[u64]>,
        /// What of them is asked here.
        shape: Arc<Shape>,
        /// The edits its light saw: [`atlas_world::edits::EditStore::stamp`].
        stamp: u64,
    },
    /// Without a surface.
    Plain {
        solid: bool,
        /// Whether the generator's height says otherwise.
        news: bool,
    },
}

impl Kept {
    /// Of a build with samples; `sky` is the light it gave its vertices.
    pub(in crate::terrain::stream) fn of(key: NodeKey, gen: &WorldGen, cache: &BoundsCache, ground: Option<&Packed>, masks: Masks, sky: &Sky, stamp: u64) -> Option<Kept> {
        if key.level > LEVEL {
            return None;
        }
        if ground.is_none() {
            let solid = masks.row(masks.size() / 2, masks.size() / 2) & 1 << 32 != 0;
            return Some(Kept::Plain { solid, news: What::is_news(solid, key, gen, cache.ground()) });
        }
        // Its light is to be worked out on the frame's thread.
        cache.ground().prepare(gen, key);
        let shape = Arc::new(Shape::of(&masks, sky, loss(key.level)));
        Some(Kept::Ground { solid: masks.into_rows(), shape, stamp })
    }
}
