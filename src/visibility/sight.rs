//! What is in sight, by a fan of lines through one small metadata a chunk
//! (`atlas_visibility::meta`, `docs/memory/culling.md`), in the background.
//!
//! The fan lives in a task: a pass goes out, and when it comes back what it says is
//! put in place and the next one goes, with what was built and dropped meanwhile. The
//! frame never waits for it.
//!
//! `ATLAS_EXP=words` or `ATLAS_EXP=tiers` runs it, in place of the lines of sight
//! through every chunk's samples and of the horizon walk. What no line meets isn't
//! there: the stream keeps a stand-in for it ([`Sight::wants`]).

use std::sync::Arc;

use bevy::{
    platform::collections::HashSet,
    prelude::*,
    tasks::{block_on, ComputeTaskPool, Task},
};

use atlas_mesh::Masks;
use atlas_visibility::meta::{bricks::{Bricks, TOUCH}, canopy::Canopy, fan::{Eyes, Fan, Known, HOLD}, words::Words, Meta, Pass};
use atlas_world::lod::NodeKey;

use crate::dev::{exp, span};

/// Which metadata chunks keep.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Way {
    /// Every chunk's solid samples where rock and air mix, about 3 KB.
    Words,
    /// 250 bytes a chunk, and all the samples of those lines pass close to.
    Tiers,
}

/// The way asked for by `ATLAS_EXP`, if one is.
pub(crate) fn way() -> Option<Way> {
    static WAY: std::sync::LazyLock<Option<Way>> = std::sync::LazyLock::new(|| if exp("words") { Some(Way::Words) } else { exp("tiers").then_some(Way::Tiers) });
    *WAY
}

#[derive(PartialEq, Eq)]
pub(crate) enum Kept {
    Words(Words),
    Bricks(Bricks<10, TOUCH>),
}

impl Meta for Kept {
    fn of(masks: &Masks) -> Self {
        match way() {
            Some(Way::Tiers) => Kept::Bricks(Bricks::of(masks)),
            _ => Kept::Words(Words::of(masks)),
        }
    }

    fn bytes(&self) -> usize {
        match self {
            Kept::Words(m) => m.bytes(),
            Kept::Bricks(m) => m.bytes(),
        }
    }

    fn pass(&self, a: Vec3, d: Vec3, length: f32, inside: bool) -> Pass {
        match self {
            Kept::Words(m) => m.pass(a, d, length, inside),
            Kept::Bricks(m) => m.pass(a, d, length, inside),
        }
    }

    fn solid_by(&self, p: Vec3, masks: Option<&Masks>) -> bool {
        match self {
            Kept::Words(m) => m.solid_by(p, masks),
            Kept::Bricks(m) => m.solid_by(p, masks),
        }
    }

    fn cut_by(&self, p: Vec3, masks: Option<&Masks>) -> Option<bool> {
        match self {
            Kept::Words(m) => m.cut_by(p, masks),
            Kept::Bricks(m) => m.cut_by(p, masks),
        }
    }

    fn pick(&self, random: [f32; 4]) -> Option<Vec3> {
        match self {
            Kept::Words(m) => m.pick(random),
            Kept::Bricks(m) => m.pick(random),
        }
    }

    fn pass_fine(&self, masks: &Masks, a: Vec3, d: Vec3, length: f32, inside: bool, meets: f32) -> (Pass, bool) {
        match self {
            Kept::Words(m) => m.pass_fine(masks, a, d, length, inside, meets),
            Kept::Bricks(m) => m.pass_fine(masks, a, d, length, inside, meets),
        }
    }
}

/// What a build found out about its chunk, for the fan.
pub(crate) struct Learned {
    known: Known<Kept>,
    masks: Option<Arc<Masks>>,
    canopy: Option<Canopy>,
}

impl Learned {
    /// (In the build's task.)
    pub(crate) fn of(masks: Result<&Arc<Masks>, bool>) -> Learned {
        Learned { known: Known::of(masks.map(|m| &**m)), masks: masks.ok().filter(|_| way() == Some(Way::Tiers)).cloned(), canopy: None }
    }

    /// With what stands on its ground: boxes in buffer cells.
    pub(crate) fn under(mut self, boxes: &[(Vec3, Vec3)], key: NodeKey) -> Learned {
        let a = atlas_voxel::APRON as f32;
        self.canopy = Canopy::of(boxes.iter().map(|b| (b.0 - a, b.1 - a)), key.step() as f32);
        self
    }
}

enum Event {
    Learned(NodeKey, Box<Learned>),
    Forget(NodeKey),
    Chunks(Vec<NodeKey>),
}

/// What a pass says.
#[derive(Default)]
struct Answer {
    draws: HashSet<NodeKey>,
    /// Met from the eye itself.
    seen: HashSet<NodeKey>,
    /// Worth a mesh, and chunks not known that a line got to.
    keeps: HashSet<NodeKey>,
    asked: HashSet<NodeKey>,
    bytes: usize,
    lines: usize,
    micros: u128,
}

/// How long a mesh is kept after a line last met its chunk, in seconds.
const KEEP: f32 = 3.0;
/// How far to each side of where the camera looks half the lines go (a tangent): the
/// corners of a wide screen.
const WIDE: f32 = 0.9;
/// Lines a pass.
const LINES: usize = 512;
/// Passes in a row that ask for nothing before the world counts as loaded.
const SETTLED: u32 = 60;

pub(crate) struct Sight {
    fan: Option<Box<Fan<Kept>>>,
    task: Option<Task<(Box<Fan<Kept>>, Answer)>>,
    events: Vec<Event>,
    known: HashSet<NodeKey>,
    chunks: Vec<NodeKey>,
    answer: Answer,
    quiet: u32,
}

impl Default for Sight {
    fn default() -> Self {
        let mut fan = Fan::default();
        fan.tiers = way() == Some(Way::Tiers);
        // The sun's way, and how far its shadows go (`loading.rs`).
        // (`ATLAS_EXP=nosun`: hidden ground shades nothing, to compare.)
        fan.sun = (!exp("nosun")).then_some((crate::app::SUN.normalize(), 450.0, crate::terrain::stream::SHADOW_LEVELS));
        Sight { fan: Some(Box::new(fan)), task: None, events: Vec::new(), known: HashSet::default(), chunks: Vec::new(), answer: Answer::default(), quiet: 0 }
    }
}

impl Sight {
    pub(crate) fn learned(&mut self, key: NodeKey, learned: Learned) {
        self.known.insert(key);
        self.events.push(Event::Learned(key, Box::new(learned)));
    }

    /// A chunk is gone, or its samples changed while nothing was built of it.
    pub(crate) fn forget(&mut self, key: NodeKey) {
        if self.known.remove(&key) {
            self.events.push(Event::Forget(key));
        }
    }

    pub(crate) fn knows(&self, key: NodeKey) -> bool {
        self.known.contains(&key)
    }

    /// Whether to have a chunk's mesh, or build it to know it.
    pub(crate) fn wants(&self, key: NodeKey) -> bool {
        self.answer.keeps.contains(&key) || self.answer.asked.contains(&key)
    }

    /// Which to build first: what is in sight, then what lines wait for, then the rest.
    pub(crate) fn rank(&self, key: NodeKey) -> u8 {
        if self.answer.seen.contains(&key) {
            0
        } else if self.answer.asked.contains(&key) {
            1
        } else {
            2
        }
    }

    pub(crate) fn draws(&self, key: NodeKey) -> bool {
        self.answer.draws.contains(&key)
    }

    /// Whether the last passes asked for nothing.
    pub(crate) fn settled(&self) -> bool {
        self.quiet >= SETTLED
    }

    /// Bytes of metadata, lines of the last pass, and its time.
    pub(crate) fn stats(&self) -> (usize, usize, u128) {
        (self.answer.bytes, self.answer.lines, self.answer.micros)
    }


    /// Takes a finished pass and sends the next, over `chunks` (all that are drawn or
    /// to be, old ones being replaced too). Whether an answer came.
    pub(crate) fn turn(&mut self, eye: Vec3, velocity: Vec3, facing: Option<Vec3>, now: f32, chunks: impl Iterator<Item = NodeKey>) -> bool {
        let mut came = false;
        if let Some(task) = self.task.take_if(|t| t.is_finished()) {
            let (fan, answer) = block_on(task);
            self.fan = Some(fan);
            self.quiet = if answer.asked.is_empty() { self.quiet + 1 } else { 0 };
            if exp("sightlog") {
                info!("sight: {} known, asked {:?}, keeps {}, draws {}, quiet {}, {} us", self.known.len(), answer.asked.iter().take(3).collect::<Vec<_>>(), answer.keeps.len(), answer.draws.len(), self.quiet, answer.micros);
            }
            self.answer = answer;
            came = true;
        }
        let Some(mut fan) = self.fan.take() else { return came };
        let mut chunks: Vec<NodeKey> = chunks.collect();
        chunks.sort_unstable_by_key(|k| (k.level, k.index.to_array()));
        if chunks != self.chunks {
            self.chunks = chunks.clone();
            self.events.push(Event::Chunks(chunks));
        }
        let events = std::mem::take(&mut self.events);
        // Not on the async pool: there it waits behind every build under way, and what it
        // says is a quarter of a second old.
        self.task = Some(ComputeTaskPool::get().spawn(async move {
            span!("sight pass");
            let started = std::time::Instant::now();
            for event in events {
                match event {
                    Event::Learned(key, learned) => {
                        // Built again as it was: nothing is new but its samples.
                        let known = fan.known.get(&key);
                        if known != Some(&learned.known) {
                            if known.is_some() {
                                fan.changed(now);
                            }
                            fan.learned(key, learned.known);
                        }
                        fan.asked.remove(&key);
                        fan.grown(key, learned.canopy);
                        if let Some(m) = learned.masks {
                            fan.lend(key, m, now);
                        }
                    }
                    Event::Forget(key) => fan.forget(key),
                    Event::Chunks(keys) => fan.set_chunks(keys, eye),
                }
            }
            fan.look(Eyes { now: eye, velocity, facing: facing.map(|f| (f, WIDE)) }, now, LINES);
            fan.drop_fine(now, KEEP);
            let answer = Answer {
                seen: fan.met.keys().filter(|k| fan.met_within(**k, now, HOLD)).copied().collect(),
                draws: fan.met.keys().filter(|k| fan.draws(**k, now)).copied().collect(),
                keeps: fan.met.keys().filter(|k| fan.keeps(**k, now, KEEP)).copied().collect(),
                asked: fan.asked.iter().filter(|a| now - *a.1 <= 0.5).map(|a| *a.0).collect(),
                bytes: fan.bytes(),
                lines: fan.lines,
                micros: started.elapsed().as_micros(),
            };
            (fan, answer)
        }));
        came
    }
}
