//! Who writes the light anew: the graphics card, or a build in its place.

use super::{Support, TerrainLod};

impl TerrainLod {
    /// Who relights from now on. If the card can't after all, what it was given is built again.
    pub(super) fn relight_by(&mut self, support: Support) {
        let had = std::mem::replace(&mut self.relight.support, support);
        if had == Support::Card && support == Support::Rebuild {
            let relit = self.relight.chunks.iter().filter(|c| c.1.relit).map(|c| *c.0).chain(self.relight.borders.written()).chain(self.relight.suns.shaded()).collect();
            // Every torch is news to the builds.
            self.relight.torches_changed(&[]);
            self.make_stale(relit);
        }
    }
}
