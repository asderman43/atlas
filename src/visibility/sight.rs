//! What is in sight, by a fan of lines through what each chunk keeps of its samples
//! (`atlas_visibility`, `docs/memory/culling.md`), in the background.
//!
//! The fan lives in a task: a pass goes out, and when it comes back what it says is
//! put in place and the next one goes, with what was built and dropped meanwhile. The
//! frame never waits for it.
//!
//! What no line meets isn't there: the stream keeps a stand-in for it ([`Sight::wants`]).
//! Far chunks are left to another rule (`far`): the fan takes them for open air.
//! `ATLAS_EXP=sightlog` logs each pass, and what is wanted and not built yet.

use bevy::{
    platform::collections::{HashMap, HashSet},
    prelude::*,
    tasks::{block_on, ComputeTaskPool, Task},
};

use atlas_mesh::Masks;
use atlas_visibility::{fan::{Eyes, Fan, Known, HOLD}};
use atlas_voxel::size::PER_UNIT;
use atlas_world::lod::{ancestor, NodeKey};

use super::far::is_far;
use crate::dev::{exp, span};

/// What a build found out about its chunk, for the fan.
pub(crate) struct Learned {
    /// `None`: a far chunk's surface, which nobody asks about.
    known: Option<Known>,
}

impl Learned {
    /// (In the build's task.)
    pub(crate) fn of(masks: Result<&Masks, bool>) -> Learned {
        Learned { known: Some(Known::of(masks)) }
    }

    /// Of a far chunk with a surface: neither air nor rock, and nothing is made of its samples.
    pub(crate) fn far_surface() -> Learned {
        Learned { known: None }
    }
}

enum Event {
    Learned(NodeKey, Box<Known>),
    Forget(NodeKey),
    Chunks(Vec<NodeKey>),
}

/// What a pass says.
#[derive(Default)]
struct Answer {
    draws: HashSet<NodeKey>,
    /// Worth a mesh, and chunks not known that a line got to.
    keeps: HashSet<NodeKey>,
    asked: HashSet<NodeKey>,
    /// The eighths of the chunks met that lines got to.
    parts: HashMap<NodeKey, u8>,
    /// The chunks lines from the eye went through ([`Fan::seen_through`]).
    through: HashMap<NodeKey, f32>,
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
    fan: Option<Box<Fan>>,
    task: Option<Task<(Box<Fan>, Answer)>>,
    events: Vec<Event>,
    known: HashSet<NodeKey>,
    /// Those known to be all air, and all rock.
    air: HashSet<NodeKey>,
    rock: HashSet<NodeKey>,
    chunks: Vec<NodeKey>,
    /// The eye of the last pass, and where it looked.
    view: (Vec3, Option<Vec3>),
    answer: Answer,
    quiet: u32,
}

impl Default for Sight {
    fn default() -> Self {
        Sight { fan: Some(Box::default()), task: None, events: Vec::new(), known: HashSet::default(), air: HashSet::default(), rock: HashSet::default(), chunks: Vec::new(), view: (Vec3::ZERO, None), answer: Answer::default(), quiet: 0 }
    }
}

impl Sight {
    pub(crate) fn learned(&mut self, key: NodeKey, learned: Learned) {
        self.known.insert(key);
        self.air.remove(&key);
        self.rock.remove(&key);
        match learned.known {
            Some(Known::Air) => self.air.insert(key),
            Some(Known::Rock) => self.rock.insert(key),
            Some(Known::Surface(..)) | None => false,
        };
        // A far one is open air to the fan, whatever it is (`far`).
        if let Some(known) = learned.known.filter(|_| !is_far(key)) {
            self.events.push(Event::Learned(key, Box::new(known)));
        }
    }

    /// A chunk is gone, or its samples changed while nothing was built of it.
    pub(crate) fn forget(&mut self, key: NodeKey) {
        if self.known.remove(&key) {
            self.air.remove(&key);
            self.rock.remove(&key);
            if !is_far(key) {
                self.events.push(Event::Forget(key));
            }
        }
    }

    pub(crate) fn knows(&self, key: NodeKey) -> bool {
        self.known.contains(&key)
    }

    /// Whether a chunk is known to be open air.
    pub(crate) fn is_air(&self, key: NodeKey) -> bool {
        self.air.contains(&key)
    }

    /// Whether a chunk is known to have no ground for anything to stand on.
    pub(crate) fn is_bare(&self, key: NodeKey) -> bool {
        self.air.contains(&key) || self.rock.contains(&key)
    }

    /// How high the lowest line from the eye through a chunk was, over its lower side.
    pub(crate) fn lowest_line(&self, key: NodeKey) -> Option<f32> {
        self.answer.through.get(&key).copied()
    }

    /// Whether to have a chunk's mesh, or build it to know it.
    pub(crate) fn wants(&self, key: NodeKey) -> bool {
        self.answer.keeps.contains(&key) || self.answer.asked.contains(&key)
    }

    /// Whether some of a chunk's box may be where the camera looks (a wide cone).
    pub(crate) fn in_view(&self, key: NodeKey) -> bool {
        let (eye, Some(ahead)) = self.view else { return true };
        let half = key.width() * 0.5;
        let to = key.low() + half - eye;
        // Its ball against a cone of 50 degrees to each side.
        to.dot(ahead) > to.length() * 0.64 - half * 1.74
    }

    /// Which to build first, by what is lacking on the screen. `instead`: another level of it
    /// is drawn until it is there. First what lines before the camera get to and nothing is
    /// there; then what is there but coarser or finer than it should be; then the same out of
    /// view, and last what may be in sight soon. No line says anything of a far one (`far`): in
    /// view it comes after the first of these, drawn or not.
    pub(crate) fn rank(&self, key: NodeKey, instead: bool) -> u8 {
        if is_far(key) && self.in_view(key) {
            return 1;
        }
        let met = self.answer.draws.contains(&key) || self.answer.asked.contains(&key);
        match (self.in_view(key), met && !instead, instead) {
            (true, true, _) => 0,
            (true, _, true) => 1,
            (false, true, _) => 2,
            (false, _, true) => 3,
            _ => 4,
        }
    }

    /// Whether a line got to the part of `old` that finer `key` is to take the place of; `None`
    /// if none got to `old` at all, or it hasn't been looked at.
    pub(crate) fn gets_to(&self, old: NodeKey, key: NodeKey) -> Option<bool> {
        let part = ancestor(key, old.level - 1).index - old.index * 2;
        self.answer.parts.get(&old).map(|p| p >> (part.x + 2 * part.y + 4 * part.z) & 1 != 0)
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
    pub(crate) fn turn(&mut self, eye: Vec3, velocity: Vec3, facing: Option<Vec3>, now: f32, chunks: impl FnOnce(&Sight) -> Vec<NodeKey>) -> bool {
        let mut came = false;
        self.view = (eye, facing);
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
        let mut chunks = chunks(self);
        chunks.sort_unstable_by_key(order);
        if chunks != self.chunks {
            // Far ones are open air to the fan for as long as they are in its list: before it
            // has them, so that no line finds one unknown.
            let air = |key| Event::Learned(key, Box::new(Known::Air));
            self.events.extend(far_only_in(&chunks, &self.chunks).map(air));
            self.events.extend(far_only_in(&self.chunks, &chunks).map(Event::Forget));
            self.events.push(Event::Chunks(chunks.clone()));
            self.chunks = chunks;
        }
        let events = std::mem::take(&mut self.events);
        // The fan counts in samples.
        let (eye, velocity) = (eye * PER_UNIT, velocity * PER_UNIT);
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
                        if known != Some(&*learned) {
                            if known.is_some() {
                                fan.changed(now);
                            }
                            fan.learned(key, *learned);
                        }
                        fan.asked.remove(&key);
                    }
                    Event::Forget(key) => fan.forget(key),
                    Event::Chunks(keys) => fan.set_chunks(keys, eye),
                }
            }
            fan.look(Eyes { now: eye, velocity, facing: facing.map(|f| (f, WIDE)) }, now, LINES);
            let answer = Answer {
                draws: fan.met.keys().filter(|k| fan.draws(**k, now)).copied().collect(),
                keeps: fan.met.keys().filter(|k| fan.near_within(**k, now, KEEP)).copied().collect(),
                asked: fan.asked.iter().filter(|a| now - *a.1 <= 0.5).map(|a| *a.0).collect(),
                parts: fan.parts(now, KEEP),
                through: fan.seen_through(now, HOLD).collect(),
                bytes: fan.bytes(),
                lines: fan.lines,
                micros: started.elapsed().as_micros(),
            };
            (fan, answer)
        }));
        came
    }
}

/// The order [`Sight`] keeps its chunks in.
fn order(k: &NodeKey) -> (u8, [i32; 3]) {
    (k.level, k.index.to_array())
}

/// The far chunks of `of` that aren't in `without` (in [`order`]).
fn far_only_in<'a>(of: &'a [NodeKey], without: &'a [NodeKey]) -> impl Iterator<Item = NodeKey> + 'a {
    of.iter().copied().filter(|k| is_far(*k) && without.binary_search_by_key(&order(k), order).is_err())
}

#[cfg(test)]
mod tests {
    use super::{super::far::FROM_LEVEL, *};

    const OLD: NodeKey = NodeKey { level: 2, index: IVec3::new(-3, 0, 4) };

    #[test]
    fn what_the_screen_lacks_is_built_first() {
        let key = |z| NodeKey { level: 0, index: IVec3::new(0, 0, z) };
        let (ahead, behind) = (key(20), key(-20));
        let mut sight = Sight { view: (Vec3::ZERO, Some(Vec3::Z)), ..default() };
        // Not met: before the camera or not, unless another level of it is drawn.
        assert_eq!([sight.rank(ahead, true), sight.rank(behind, true), sight.rank(ahead, false), sight.rank(behind, false)], [1, 3, 4, 4]);
        sight.answer.draws.extend([ahead, behind]);
        assert_eq!([sight.rank(ahead, false), sight.rank(ahead, true), sight.rank(behind, false), sight.rank(behind, true)], [0, 1, 2, 3]);
        sight.answer.draws.clear();
        sight.answer.asked.insert(ahead);
        assert_eq!(sight.rank(ahead, false), 0);
        // Looking nowhere in particular, all is in view.
        sight.view.1 = None;
        assert_eq!(sight.rank(behind, true), 1);
    }

    #[test]
    fn a_far_chunk_in_view_is_built_after_the_near_ones_in_sight() {
        let (ahead, behind) = (NodeKey { level: FROM_LEVEL, index: IVec3::new(0, 0, 2) }, NodeKey { level: FROM_LEVEL, index: IVec3::new(0, 0, -2) });
        let sight = Sight { view: (Vec3::ZERO, Some(Vec3::Z)), ..default() };
        assert_eq!([sight.rank(ahead, false), sight.rank(ahead, true), sight.rank(behind, false), sight.rank(behind, true)], [1, 1, 4, 3]);
    }

    /// Sends passes over `chunks`, and waits for the last to come back.
    fn passes(sight: &mut Sight, chunks: &[NodeKey], now: &mut f32) {
        ComputeTaskPool::get_or_init(Default::default);
        for _ in 0..20 {
            *now += 0.02;
            sight.turn(NodeKey { level: FROM_LEVEL, index: IVec3::ZERO }.width() * Vec3::new(0.5, 0.25, 0.1), Vec3::ZERO, Some(Vec3::Z), *now, |_| chunks.to_vec());
            while !sight.task.as_ref().unwrap().is_finished() {
                std::thread::yield_now();
            }
        }
        let (fan, answer) = block_on(sight.task.take().unwrap());
        (sight.fan, sight.answer) = (Some(fan), answer);
    }

    /// Lines go through far chunks, built or not, to what is behind them.
    #[test]
    fn no_line_meets_or_asks_for_a_far_chunk() {
        let far = [0, 1].map(|z| NodeKey { level: FROM_LEVEL, index: IVec3::new(0, 0, z) });
        let behind: Vec<NodeKey> = (0..4).map(|i| NodeKey { level: FROM_LEVEL - 1, index: IVec3::new(i % 2, i / 2, 4) }).collect();
        let chunks: Vec<NodeKey> = far.iter().chain(&behind).copied().collect();
        let (mut sight, mut now) = (Sight::default(), 0.0);
        // One built already, all rock; the other not yet.
        sight.learned(far[0], Learned::of(Err(true)));
        passes(&mut sight, &chunks, &mut now);
        let answer = &sight.answer;
        let said: Vec<&NodeKey> = answer.asked.iter().chain(&answer.draws).chain(&answer.keeps).chain(answer.parts.keys()).filter(|k| is_far(**k)).collect();
        assert!(said.is_empty(), "the fan said something of far chunks: {said:?}");
        assert!(behind.iter().any(|k| answer.asked.contains(k)), "no line got through: asked {:?}", answer.asked);
        assert!(sight.knows(far[0]) && sight.is_bare(far[0]) && !sight.is_air(far[0]) && !sight.knows(far[1]));
        let known = |sight: &Sight| far.map(|k| sight.fan.as_ref().unwrap().known.get(&k) == Some(&Known::Air));
        assert_eq!(known(&sight), [true, true]);
        sight.forget(far[0]);
        passes(&mut sight, &chunks, &mut now);
        assert_eq!(known(&sight), [true, true], "still in the list: still open air");
        passes(&mut sight, &behind, &mut now);
        assert_eq!(known(&sight), [false, false]);
    }

    #[test]
    fn a_part_is_got_to_by_its_eighth() {
        let mut sight = Sight::default();
        let kids = OLD.children();
        assert!(kids.iter().all(|k| sight.gets_to(OLD, *k).is_none()));
        for (i, _) in kids.iter().enumerate() {
            let place = |k: &NodeKey| k.index - OLD.index * 2;
            let bit = place(&kids[i]).dot(IVec3::new(1, 2, 4));
            sight.answer.parts.insert(OLD, 1 << bit);
            for (j, k) in kids.iter().enumerate() {
                assert_eq!(sight.gets_to(OLD, *k), Some(i == j));
                // And what is finer still, by the eighth it lies in.
                assert!(k.children().iter().all(|g| sight.gets_to(OLD, *g) == Some(i == j)));
            }
        }
    }
}
