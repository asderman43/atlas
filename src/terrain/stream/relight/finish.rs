//! The plan under way, and what is done once it is made: its chunks' jobs for the graphics card.

use atlas_world::{land::relight::{Plan, Relighter}, lod::NodeKey};
use bevy::{platform::collections::HashMap, prelude::*, tasks::{block_on, Task}};

use super::{trees, Relight, What};
use crate::render::relight::Job;

/// The plan under way: for which build of each chunk, and what of it.
pub(super) struct UnderWay {
    pub(super) task: Task<(Box<Relighter>, Plan, Vec<trees::Lit>)>,
    pub(super) asked: HashMap<NodeKey, (u32, What)>,
    /// When it started, and when the first of its edits was made.
    pub(super) since: std::time::Instant,
    pub(super) edited: Option<std::time::Instant>,
}

impl Relight {
    /// Takes a finished plan: the chunks to be relit, by its word.
    pub(super) fn finish(&mut self) -> Vec<NodeKey> {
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
            let beyond = self.suns.planned(r.key, &r.land);
            let jobs = Self::meshes(chunk, what).map(|(mesh, across)| Job { key: r.key, mesh, across, land: r.land.clone(), rock: r.rock, beyond: beyond.clone(), lowers: false, first: false });
            self.out.jobs.extend(jobs);
            relit.push(r.key);
        }
        self.relit += relit.len();
        relit
    }
}
