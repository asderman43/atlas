//! After a dig or build, new light for the chunks down-sun of it whose ground stays
//! (`docs/plans/graphics/lighting.md`, "Relighting after an edit"): which ones, and in what order.
//! What their light is, is worked out by [`Relighter`] on the compute pool; the graphics card
//! writes it (`render/relight/`). Nothing is meshed.
//!
//! **Order.** One plan is under way at a time and takes every edit since the last, so plans go in
//! the order of the edits, and each leaves a chunk's light as a build then would. A chunk that
//! is built again drops what was planned for it. One whose build began before an edit it could
//! see ([`EditStore::stamp`]) is relit once it is in place. A cap made for a chunk that was
//! relit has the light of the chunk's build, and is relit alone.

#[cfg(test)]
mod afresh;
mod borders;
mod kept;
mod merged;
mod support;
pub(crate) mod trees;

use std::{collections::VecDeque, sync::Arc};

use atlas_world::{edits::EditStore, foliage::Tree as Plant, land::{edited::light_box, relight::{Ask, Plan, Relighter, TreeAsk, Work}}, lod::NodeKey, terrain::CHUNK};
use bevy::{
    camera::primitives::Aabb,
    platform::collections::HashMap,
    prelude::*,
    tasks::{block_on, ComputeTaskPool, Task},
};

pub(super) use kept::Kept;
pub(crate) use trees::relight_trees;
use merged::merged;

use super::TerrainLod;
use crate::{dev::span, render::{light::torches::Torches, relight::{Change, Job, Support, ToCard}}};

/// A chunk that can be relit.
struct Chunk {
    /// Which of its builds this is.
    build: u32,
    bounds: (Vec3, Vec3),
    ground: AssetId<Mesh>,
    caps: [Option<AssetId<Mesh>>; 6],
    /// Its vertices have other light than its build gave them.
    relit: bool,
}

/// What of a chunk a plan is to relight.
#[derive(Clone, Copy, PartialEq)]
enum What {
    All,
    /// Caps, a bit a face.
    Caps(u8),
}

/// The plan under way: for which build of each chunk, and what of it.
struct UnderWay {
    task: Task<(Box<Relighter>, Plan, Vec<trees::Lit>)>,
    asked: HashMap<NodeKey, (u32, What)>,
    /// When it started, and when the first of its edits was made.
    since: std::time::Instant,
    edited: Option<std::time::Instant>,
}

#[derive(Default)]
pub(crate) struct Relight {
    support: Support,
    chunks: HashMap<NodeKey, Chunk>,
    builds: u32,
    /// Edits no plan has taken yet: world boxes `lo..=hi`.
    edited: Vec<(IVec3, IVec3)>,
    /// When the first of them was made.
    edited_at: Option<std::time::Instant>,
    /// Built since the last frame, and the edits each saw.
    fresh: Vec<(NodeKey, u64)>,
    /// To relight whatever the edits change.
    again: HashMap<NodeKey, What>,
    planner: Option<Box<Relighter>>,
    under_way: Option<UnderWay>,
    /// A loaded save's edits are in, and its window isn't.
    loading: bool,
    /// Light from other chunks, and torches'.
    pub(crate) borders: borders::Borders,
    /// For the card, taken every frame.
    pub(crate) out: ToCard,
    /// Chunks relit, and those looked at that needn't be, ever.
    pub(crate) relit: usize,
    pub(crate) skipped: usize,
    /// Trees a plan found new light for, to be put in place; and tree meshes made for it, ever.
    lit: VecDeque<trees::Lit>,
    pub(crate) tree_meshes: usize,
}

impl Relight {
    pub(super) fn edited(&mut self, lo: IVec3, hi: IVec3) {
        if self.support == Support::Card {
            self.borders.edited(lo, hi, &mut self.out.changes);
        }
        if self.support != Support::None {
            self.edited.push((lo, hi));
            self.edited_at.get_or_insert_with(std::time::Instant::now);
        }
    }

    pub(super) fn built(&mut self, key: NodeKey, ground: AssetId<Mesh>, aabb: Aabb, kept: Kept) {
        let Kept::Ground { solid, shape, stamp } = kept else { return };
        if self.support == Support::None {
            return;
        }
        self.builds += 1;
        let bounds = (key.to_world(aabb.min().into()), key.to_world(aabb.max().into()));
        self.chunks.insert(key, Chunk { build: self.builds, bounds, ground, caps: [None; 6], relit: false });
        self.fresh.push((key, stamp));
        if self.support == Support::Card {
            self.borders.built(key, shape, solid, &mut self.out.changes);
        }
    }

    /// The chunk goes, or is built again.
    pub(super) fn gone(&mut self, key: NodeKey) {
        self.again.remove(&key);
        self.chunks.remove(&key);
        if self.support == Support::Card {
            self.borders.gone(key, &mut self.out.changes);
        }
    }

    pub(super) fn cap_made(&mut self, key: NodeKey, face: usize, mesh: AssetId<Mesh>) {
        let Some(chunk) = self.chunks.get_mut(&key) else { return };
        chunk.caps[face] = Some(mesh);
        self.borders.cap_made(key, face);
        if chunk.relit {
            let what = self.again.entry(key).or_insert(What::Caps(0));
            if let What::Caps(faces) = what {
                *faces |= 1 << face;
            }
        }
    }

    pub(super) fn cap_gone(&mut self, key: NodeKey, face: usize) {
        if let Some(chunk) = self.chunks.get_mut(&key) {
            chunk.caps[face] = None;
        }
    }

    /// The edits are another world's from now on: nothing known of them holds.
    pub(super) fn begin_load(&mut self) {
        self.loading = true;
        self.edited.clear();
        self.edited_at = None;
        self.again.clear();
        self.fresh.clear();
        self.planner = None;
        self.under_way = None;
        self.lit.clear();
        self.out.jobs.clear();
        self.out.bricks.clear();
        self.out.forget_edits = true;
    }

    /// Every chunk is built again, and seen then.
    pub(super) fn load_over(&mut self) {
        self.begin_load();
        self.loading = false;
        self.borders.load_over(&mut self.out.changes);
    }

    /// Whether nothing is planned or waits to be.
    #[cfg(test)]
    pub(crate) fn idle(&self) -> bool {
        self.edited.is_empty() && self.fresh.is_empty() && self.again.is_empty() && self.under_way.is_none() && self.lit.is_empty() && self.borders.idle()
    }

    /// The meshes a chunk's light is in, and across which axis a cap lies.
    fn meshes(chunk: &Chunk, what: What) -> impl Iterator<Item = (AssetId<Mesh>, Option<usize>)> + '_ {
        let ground = (what == What::All).then_some((chunk.ground, None));
        let caps = chunk.caps.iter().enumerate().filter(move |(face, _)| match what {
            What::All => true,
            What::Caps(faces) => faces >> face & 1 == 1,
        });
        ground.into_iter().chain(caps.filter_map(|(face, cap)| Some((((*cap)?), Some(face / 2)))))
    }

    /// Takes a finished plan: the chunks to be relit, by its word.
    fn finish(&mut self) -> Vec<NodeKey> {
        if self.under_way.as_ref().is_none_or(|w| !w.task.is_finished()) {
            return Vec::new();
        }
        let UnderWay { task, asked, since, edited } = self.under_way.take().unwrap();
        let (planner, plan, lit) = block_on(task);
        self.lit.extend(lit);
        self.planner = Some(planner);
        self.skipped += asked.len() - plan.relit.len();
        let told = || {
            let ms = |t: std::time::Instant| t.elapsed().as_secs_f64() * 1000.0;
            let after = edited.map_or(String::new(), |t| format!(", {:.1} ms after the edit", ms(t)));
            format!("{} of {} chunks, trees of {}, {} footprints made, {} renewed, {} bricks, planned in {:.2} ms{after}", plan.relit.len(), asked.len(), self.lit.len(), plan.made, plan.renewed, plan.bricks.len(), ms(since))
        };
        crate::dev::record::event("relight", told);
        if crate::dev::exp("relightlog") {
            let (land, bits) = self.planner.as_ref().map_or((0, 0), |p| p.bytes());
            info!("relight: {}; {:.0} us of it work; {} KB of land and {} KB of edits kept", told(), plan.work_ms * 1000.0, land / 1024, bits / 1024);
        }
        self.out.bricks.extend(plan.bricks);
        let mut relit = Vec::new();
        for r in plan.relit {
            let (build, what) = asked[&r.key];
            // Built again meanwhile, or gone: a build sees to its own light.
            let Some(chunk) = self.chunks.get_mut(&r.key).filter(|c| c.build == build) else { continue };
            chunk.relit = true;
            let jobs = Self::meshes(chunk, what).map(|(mesh, across)| Job { key: r.key, mesh, across, land: r.land.clone(), rock: r.rock });
            self.out.jobs.extend(jobs);
            relit.push(r.key);
        }
        self.relit += relit.len();
        relit
    }
}

impl TerrainLod {
    /// Each frame, once the terrain is streamed: hands over what a plan found, and starts the
    /// next.
    fn relight_chunks(&mut self, edits: &EditStore, support: Support) {
        if self.relight.support != support {
            self.relight_by(support);
        }
        let relit = self.relight.finish();
        if support == Support::Rebuild {
            self.relight.out = ToCard::default();
            self.make_stale(relit);
        }
        let started = std::time::Instant::now();
        let relight = &mut self.relight;
        if relight.loading {
            return;
        }
        for (key, stamp) in std::mem::take(&mut relight.fresh) {
            let (lo, hi) = light_box(key);
            if relight.chunks.contains_key(&key) && edits.edited_in_since(lo, hi, stamp) {
                relight.again.insert(key, What::All);
            }
        }
        // (A plan is made of the trees that stand: the last one's have to first.)
        if relight.under_way.is_some() || !relight.lit.is_empty() || relight.edited.is_empty() && relight.again.is_empty() {
            return;
        }
        let changed = merged(std::mem::take(&mut relight.edited));
        let again = std::mem::take(&mut relight.again);
        let meets = |(lo, hi): (IVec3, IVec3)| changed.iter().any(|(a, b)| lo.cmple(*b).all() && hi.cmpgt(*a).all());
        let mut asked = HashMap::default();
        let mut asks = Vec::new();
        for (&key, chunk) in &relight.chunks {
            // Its samples changed: it is built again, from the edits of now or later.
            let lo = key.sample_origin();
            if self.stale.contains(&key) || meets((lo, lo + CHUNK as i32 * key.step())) {
                continue;
            }
            let always = again.get(&key).copied();
            let near = meets(light_box(key));
            if always.is_some() || near {
                asked.insert(key, (chunk.build, always.filter(|_| !near).unwrap_or(What::All)));
                asks.push(Ask { key, bounds: chunk.bounds, always: always.is_some() });
            }
        }
        let trees = trees::asks(&self.trees, &self.stale, &again, meets);
        let (lo, hi) = Work::reach(&changed, &asks, &trees);
        let had: HashMap<NodeKey, Arc<[Plant]>> = trees.iter().map(|TreeAsk { key, trees }| (*key, trees.clone())).collect();
        let work = Work { edits: edits.overlay(lo, hi), changed, asks, trees };
        let mut planner = relight.planner.take().unwrap_or_else(|| Box::new(Relighter::new(self.gen.clone())));
        let task = ComputeTaskPool::get().spawn(async move {
            span!("relight plan");
            let started = std::time::Instant::now();
            let mut plan = planner.plan(work, |f, n| {
                ComputeTaskPool::get().scope(|s| (0..n).for_each(|i| s.spawn(async move { f(i) })));
            });
            plan.work_ms = started.elapsed().as_secs_f64() * 1000.0;
            span!("relit trees");
            let lit = std::mem::take(&mut plan.trees).into_iter().map(|t| trees::Lit::of(&had, t)).collect();
            (planner, plan, lit)
        });
        if crate::dev::exp("relightlog") {
            info!("relight: {:.0} us of the frame to start a plan", started.elapsed().as_secs_f64() * 1e6);
        }
        relight.under_way = Some(UnderWay { task, asked, since: std::time::Instant::now(), edited: relight.edited_at.take() });
    }
}

/// After [`super::stream_terrain`]. Without the plugin of `render/relight` nothing is relit.
pub(crate) fn relight_terrain(mut lod: ResMut<TerrainLod>, edits: Res<EditStore>, support: Option<Res<Support>>, torches: Option<Res<Torches>>) {
    let support = support.map_or(Support::None, |s| *s);
    lod.relight_chunks(&edits, support);
    let near = lod.relight.torches_changed(torches.as_ref().map_or(&[], |t| &t.0));
    let lod = &mut *lod;
    match support {
        Support::Card => lod.relight.light_borders(lod.bounds.ground(), near),
        // The builds give the light, as far as their own samples go.
        Support::Rebuild => lod.make_stale(near),
        Support::None => {}
    }
}
