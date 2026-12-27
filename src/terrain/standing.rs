//! Trees of chunks that aren't there. A chunk out of sight has no ground and no samples, but its
//! trees may reach into one that counts, or stand over what hides their ground.
//!
//! - One that goes out of sight leaves its trees standing ([`Standing::keep`]).
//! - One never built is asked for the trees that may be in sight, by the few columns under them
//!   (`atlas_world::foliage::reaching`), in the background ([`TerrainLod::tend_standing`]). Their
//!   light is the land's and the edits' alone (`atlas_world::land::trees`), but for what was known
//!   of the chunk's own rock.
//!
//! A grove goes when nothing it could reach has counted for a while, and what of it is out of sight
//! goes before: it is found again when it is needed. A chunk that is built brings all its trees.

use bevy::{
    platform::collections::{HashMap, HashSet},
    prelude::*,
    tasks::{block_on, AsyncComputeTaskPool, Task},
};

use std::{collections::VecDeque, sync::Arc, time::Instant};

use atlas_visibility::objects::{lists::EVERYTHING, reach::reaching_into, Group, Kind};
use atlas_world::{edits::{bits::EditBits, EditStore}, foliage::{reaching, Tree as Plant}, land::{edited::light_box, relight::LEVEL as RELIT, trees::light_alone}, lod::NodeKey};

use super::stream::{despawn, edits_for, node_transform, Part, TerrainLod};
use crate::{
    dev::span,
    render::foliage::{groups::{tree_groups, TreeGroup}, impostors::CARD_LEVEL, trees::widening},
    visibility::Culling,
};

/// Seconds a grove stays though nothing near it counts, and between two looks at which of its trees
/// are out of sight.
const KEEP: f32 = 3.0;
/// Seconds between two looks at which chunks to ask.
const EVERY: f32 = 0.1;
/// Tasks at once, and what one takes on: little, for they share their threads with the builds of
/// the ground, which mustn't wait.
const TASKS: usize = 1;
const TASK_MS: f32 = 5.0;
/// Kept round a tree for the wind.
const MARGIN: f32 = 0.4;

/// Chunks that count, and from what height on.
type Asked = Vec<(NodeKey, f32)>;

/// The trees of a chunk that isn't there.
struct Grove {
    /// In the node's units, no one's children.
    parts: Vec<Part>,
    /// What it was asked for; `None`: it holds all of the chunk's trees.
    asked: Option<Asked>,
    /// But for these, which were let go.
    without: Vec<Group>,
    /// When those out of sight were last let go.
    thinned: f32,
    /// The ground or the trees changed since.
    stale: bool,
    /// When something near last counted.
    near: f32,
}

impl Grove {
    /// Whether all is there that may be in sight in these.
    fn answers(&self, into: &Asked) -> bool {
        let asked = |asked: &Asked| into.iter().all(|(k, from)| asked.iter().any(|a| a.0 == *k && a.1 <= *from));
        !self.stale && self.asked.as_ref().is_none_or(asked) && !self.without.iter().any(|g| g.seen_from(into))
    }
}

struct Found {
    key: NodeKey,
    asked: Asked,
    groups: Vec<TreeGroup>,
    trees: Vec<Plant>,
}

#[derive(Default)]
pub(super) struct Standing {
    groves: HashMap<NodeKey, Grove>,
    tasks: Vec<(Vec<NodeKey>, Task<Vec<Found>>)>,
    /// Found, and not in place yet.
    found: VecDeque<Found>,
    /// Being asked, and changed meanwhile.
    outdated: HashSet<NodeKey>,
    looked: f32,
}

impl Standing {
    /// A chunk goes out of sight: its trees stay, all of them, on their own.
    pub(super) fn keep(&mut self, commands: &mut Commands, key: NodeKey, parts: Vec<Part>, stale: bool, now: f32) {
        for p in &parts {
            commands.entity(p.entity).remove::<ChildOf>().insert(node_transform(key));
        }
        self.groves.insert(key, Grove { parts, asked: None, without: Vec::new(), thinned: now, stale, near: now });
    }

    /// Hands back what stands of a chunk.
    pub(super) fn take(&mut self, key: NodeKey) -> Vec<Part> {
        self.groves.remove(&key).map_or(Vec::new(), |g| g.parts)
    }

    pub(super) fn of(&self, key: NodeKey) -> &[Part] {
        self.groves.get(&key).map_or(&[], |g| &g.parts)
    }

    pub(super) fn parts(&self) -> impl Iterator<Item = (NodeKey, &Part)> + '_ {
        self.groves.iter().flat_map(|(k, g)| g.parts.iter().map(move |p| (*k, p)))
    }

    #[cfg(test)]
    pub(super) fn is_stale(&self, key: NodeKey) -> bool {
        self.groves.get(&key).is_none_or(|g| g.stale)
    }

    /// Hands back one of a chunk's parts, for another to take its place ([`Self::put`]).
    pub(super) fn take_one(&mut self, key: NodeKey, which: impl Fn(&Part) -> bool) -> Option<Part> {
        let parts = &mut self.groves.get_mut(&key)?.parts;
        Some(parts.swap_remove(parts.iter().position(which)?))
    }

    pub(super) fn put(&mut self, key: NodeKey, new: Vec<Part>) {
        if let Some(grove) = self.groves.get_mut(&key) {
            grove.parts.extend(new);
        }
    }

    /// Whether a chunk's trees are being looked for.
    fn asks(&self, key: NodeKey) -> bool {
        self.tasks.iter().any(|t| t.0.contains(&key)) || self.found.iter().any(|f| f.key == key)
    }

    /// Those of chunks that aren't shown yet.
    pub(super) fn waiting<'a>(&'a self, shown: impl Fn(NodeKey) -> bool + 'a) -> impl Iterator<Item = Entity> + 'a {
        self.parts().filter(move |(k, _)| !shown(*k)).map(|p| p.1.entity)
    }

    /// The samples or trees of these chunks changed.
    pub(super) fn changed(&mut self, which: impl Fn(&NodeKey) -> bool) {
        self.groves.iter_mut().filter(|g| which(g.0)).for_each(|g| g.1.stale = true);
        self.outdated.extend(self.asked().into_iter().filter(which));
    }

    /// The samples `lo..=hi` were edited: trees being looked for may be lit without that. Those
    /// that stand are relit (`stream/relight/trees.rs`).
    pub(super) fn light_changed(&mut self, lo: IVec3, hi: IVec3) {
        let in_reach = |k: &NodeKey| {
            let (a, b) = light_box(*k);
            a.cmple(hi).all() && b.cmpgt(lo).all()
        };
        self.outdated.extend(self.asked().into_iter().filter(in_reach));
    }

    /// The chunks whose trees are being looked for, or found and not in place yet.
    fn asked(&self) -> Vec<NodeKey> {
        self.tasks.iter().flat_map(|t| &t.0).chain(self.found.iter().map(|f| &f.key)).copied().collect()
    }
}

/// What a chunk is asked for: from a little lower than now, or it would be asked again each time a
/// line goes a little lower.
fn a_little_lower(key: NodeKey, from: f32) -> f32 {
    let (low, band) = (key.min().y as f32, key.size() as f32 * 0.25);
    if from == EVERYTHING { from } else { low + ((from - low) / band).floor() * band }
}

/// About what asking costs (`docs/research/object-visibility.md`), a third of it the light.
fn cost_ms(level: u8) -> f32 {
    [0.3, 1.0, 3.5, 3.0, 11.0][level.min(4) as usize]
}

impl TerrainLod {
    /// Puts in place what was found, asks the chunks that aren't there for trees in sight, and lets
    /// go of those out of sight. The frame waits for nothing, and puts nothing more in place after
    /// `until`.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn tend_standing(&mut self, commands: &mut Commands, meshes: &mut Assets<Mesh>, handles: &Query<&Mesh3d>, culling: &mut Culling, edits: &EditStore, eye: Vec3, now: f32, until: Instant) {
        span!("standing trees");
        self.put_found(commands, meshes, handles, culling, now, until);
        if now - self.standing.looked < EVERY || crate::dev::exp("notrees") {
            return;
        }
        self.standing.looked = now;
        let started = Instant::now();
        let sight = culling.sight();
        let from: Asked = culling.objects.from().iter().map(|(k, from)| (*k, *from)).collect();
        let counting: Vec<NodeKey> = from.iter().map(|f| f.0).collect();
        // Those with no ground to stand on have no trees.
        let gone: Vec<NodeKey> = self.beyond.iter().filter(|k| !sight.is_bare(**k) && !self.bounds.known_empty(**k)).copied().collect();
        let mut ask: Vec<(NodeKey, Asked)> = Vec::new();
        for (key, into) in reaching_into(&gone, &counting, Kind::Tree.reach()) {
            let into: Asked = into.into_iter().map(|i| from[i]).collect();
            let grove = self.standing.groves.get_mut(&key);
            if let Some(g) = grove {
                g.near = now;
                if g.answers(&into) {
                    continue;
                }
            }
            // One that others are about to replace is left as it is.
            if !self.wanted.contains(&key) || self.standing.asks(key) {
                continue;
            }
            ask.push((key, into.into_iter().map(|(k, from)| (k, a_little_lower(k, from))).collect()));
        }
        if crate::dev::exp("sightlog") {
            info!("standing trees: {} chunks not there, {} count, {} groves, {} to ask; looked in {} us", gone.len(), counting.len(), self.standing.groves.len(), ask.len(), started.elapsed().as_micros());
        }
        self.let_go(commands, meshes, handles, culling, now);
        // Before the camera first, then the nearest.
        let sight = culling.sight();
        ask.sort_by(|a, b| sight.in_view(b.0).cmp(&sight.in_view(a.0)).then(a.0.distance(eye).total_cmp(&b.0.distance(eye))));
        let mut ask = ask.into_iter().peekable();
        while self.standing.tasks.len() < TASKS && ask.peek().is_some() {
            let mut ms = 0.0;
            let mut batch = Vec::new();
            while let Some((key, into)) = ask.next_if(|_| ms < TASK_MS) {
                ms += cost_ms(key.level);
                let (lo, hi) = light_box(key);
                // What its trees had of its own rock, unless that changed.
                let known = self.trees.get(&key).filter(|_| !self.standing.groves.get(&key).is_some_and(|g| g.stale)).cloned();
                batch.push((key, into, edits_for(key, edits), edits.overlay(lo, hi), known));
            }
            let (gen, felled, cards) = (self.gen.clone(), self.felled.clone(), self.card_extents);
            self.standing.tasks.push((batch.iter().map(|b| b.0).collect(), AsyncComputeTaskPool::get().spawn(async move {
                span!("find standing trees");
                let one = |(key, asked, edits, sunward, known): (NodeKey, Asked, _, _, Option<Arc<[Plant]>>)| {
                    let boxes: Vec<(Vec3, Vec3)> = asked.iter().map(|(k, from)| (k.min().as_vec3().with_y(from.max(k.min().y as f32)), k.max().as_vec3())).collect();
                    let mut trees = reaching(&gen, key, &boxes, widening(key.level), MARGIN, &edits, &felled);
                    light_alone(&mut trees, key, &gen, &EditBits::of(&sunward), known.as_deref().unwrap_or_default());
                    let mut groups = tree_groups(key, &trees, cards.as_ref().filter(|_| key.level >= CARD_LEVEL));
                    // Some it finds reach into none of them.
                    groups.retain(|g| g.group.chunks.iter().any(|c| asked.iter().any(|a| a.0 == *c)));
                    Found { key, asked, groups, trees }
                };
                batch.into_iter().map(one).collect()
            })));
        }
    }

    /// Lets go of groves with nothing near that counts, and of trees out of sight.
    fn let_go(&mut self, commands: &mut Commands, meshes: &mut Assets<Mesh>, handles: &Query<&Mesh3d>, culling: &mut Culling, now: f32) {
        let trees = &mut self.trees;
        self.standing.groves.retain(|key, grove| {
            let over = now - grove.near > KEEP;
            if !over && now - grove.thinned <= KEEP {
                return true;
            }
            grove.thinned = now;
            for p in std::mem::take(&mut grove.parts) {
                match p.object {
                    Some(id) if over || !culling.objects.draws(id) => {
                        grove.without.push(culling.objects.remove(id).1);
                        despawn(commands, meshes, handles, p.entity);
                    }
                    _ => grove.parts.push(p),
                }
            }
            if over {
                trees.remove(key);
            }
            !over
        });
    }

    /// What was found takes the place of what stood there, until the frame's time for it is up.
    fn put_found(&mut self, commands: &mut Commands, meshes: &mut Assets<Mesh>, handles: &Query<&Mesh3d>, culling: &mut Culling, now: f32, until: Instant) {
        if let Some(i) = self.standing.tasks.iter().position(|t| t.1.is_finished()) {
            let (_, task) = self.standing.tasks.swap_remove(i);
            self.standing.found.extend(block_on(task));
        }
        while Instant::now() < until {
            let Some(Found { key, asked, groups, trees }) = self.standing.found.pop_front() else { return };
            let stale = self.standing.outdated.remove(&key);
            // Built meanwhile, or gone.
            if !self.beyond.contains(&key) {
                continue;
            }
            // More may count than when it was asked: trees in sight that it wasn't asked for mustn't
            // go. It is asked again.
            let lacks = |p: &Part| p.object.is_some_and(|id| culling.objects.draws(id) && !culling.objects.group(id).seen_from(&asked));
            if self.standing.groves.get(&key).is_some_and(|g| !g.stale && g.parts.iter().any(lacks)) {
                continue;
            }
            let old = self.standing.take(key);
            self.replace_trees(handles, culling, old);
            let shown = self.is_shown(key);
            let parts = self.spawn_trees(commands, meshes, culling, key, groups, None, shown);
            if trees.is_empty() {
                self.trees.remove(&key);
            } else if key.level <= RELIT {
                self.trees.insert(key, trees.into());
            }
            self.standing.groves.insert(key, Grove { parts, asked: Some(asked), without: Vec::new(), thinned: now, stale, near: now });
        }
    }
}
