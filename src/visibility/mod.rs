//! What the camera can see of the terrain (`docs/culling.md`).
//!
//! Each frame a few lines are drawn from the eye to the chunks
//! ([`atlas_visibility::seen`]); a chunk none gets to is hidden whole, by moving
//! its parts to [`CULLED_LAYER`]. The stream hands each chunk it builds over
//! ([`Culling::node_built`], [`Culling::node_gone`]) and asks which to build at
//! all: far ones over the horizon ([`Culling::wants`]), buried caves looked into
//! ([`Culling::is_warm`]).

pub(crate) mod probe;
pub(crate) mod sight;

use bevy::{
    platform::collections::{HashMap, HashSet},
    prelude::*,
    render::view::RenderLayers,
    tasks::{block_on, AsyncComputeTaskPool, Task},
};

use atlas_visibility::{
    far::{FarSight, Heights, OVER},
    seen::Seen,
    solids::{Chunk, Solids},
};
use atlas_world::{generator::WorldGen, lod::NodeKey};

use crate::{dev::span, render::MainCamera, terrain::stream::TerrainLod};

/// The render layer hidden chunks go to: the sun's shadows see it, the camera
/// doesn't, so a ridge out of sight still shadows the valley in sight.
pub const CULLED_LAYER: usize = 1;

/// What the last frame's culling did.
#[derive(Clone, Copy, Debug, Default)]
pub struct CullStats {
    /// Chunks hidden, and triangles: drawn and hidden, and hidden.
    pub hidden: usize,
    pub triangles: usize,
    pub hidden_triangles: usize,
    /// Lines of sight drawn, and the time it all took.
    pub lines: usize,
    pub micros: u128,
    /// While the fan runs: bytes of its metadata, and the time of its last pass, in the
    /// background.
    pub meta: usize,
    pub pass: u128,
}

#[derive(Resource)]
pub struct Culling {
    /// Culling on (C toggles it).
    pub on: bool,
    /// Per built chunk, what lines pass through it.
    chunks: HashMap<NodeKey, Chunk>,
    seen: Seen,
    /// The chunks near the eye by place, until they change or it has moved on.
    solids: Option<Solids>,
    /// The chunks hidden now.
    hidden: HashSet<NodeKey>,
    motion: Option<EyeMotion>,
    /// The eye it stays at, whatever the camera does (F4, `probe.rs`).
    frozen: Option<Vec3>,
    pub stats: CullStats,
    /// Chunks hidden or shown since the recorder last took it.
    pub changes: u32,
    /// Buried chunks looked into: built from then on.
    warm: HashSet<NodeKey>,
    /// Which far chunks to have.
    far: Far,
    /// The fan of lines, if it runs instead of all this ([`sight::way`]).
    sight: Option<sight::Sight>,
    /// When chunks were built, while the fan runs: one just built is drawn until it
    /// has been looked at.
    fresh: HashMap<NodeKey, f32>,
    now: f32,
}

impl Default for Culling {
    fn default() -> Self {
        Culling {
            on: true,
            chunks: HashMap::default(),
            seen: Seen::default(),
            solids: None,
            hidden: HashSet::default(),
            motion: None,
            frozen: None,
            stats: CullStats::default(),
            changes: 0,
            warm: HashSet::default(),
            far: Far { sight: FarSight::default(), heights: Heights::default(), eye: None, task: None, all: crate::dev::config::config().all_far },
            sight: sight::way().map(|_| sight::Sight::default()),
            fresh: HashMap::default(),
            now: 0.0,
        }
    }
}

impl Culling {
    /// Holds the culling at an eye, and with it what is streamed and the
    /// window; or lets it follow the camera again.
    pub(crate) fn freeze(&mut self, eye: Option<Vec3>) {
        self.frozen = eye;
    }

    pub(crate) fn frozen(&self) -> Option<Vec3> {
        self.frozen
    }

    /// Where the world is seen from: the camera, unless frozen elsewhere.
    pub(crate) fn eye_for(&self, camera: Vec3) -> Vec3 {
        self.frozen.unwrap_or(camera)
    }

    /// A chunk was built, or built again: its parts are new, and drawn.
    pub(crate) fn node_built(&mut self, key: NodeKey, chunk: Chunk, learned: Option<sight::Learned>) {
        if let (Some(sight), Some(learned)) = (&mut self.sight, learned) {
            sight.learned(key, learned);
            self.fresh.insert(key, self.now);
        }
        if self.chunks.insert(key, chunk).is_some() {
            self.seen.doubt(key);
        }
        self.hidden.remove(&key);
        self.solids = None;
    }

    /// A chunk was retired, with its parts.
    pub(crate) fn node_gone(&mut self, key: NodeKey) {
        self.chunks.remove(&key);
        self.hidden.remove(&key);
        self.seen.forget(key);
        self.solids = None;
        self.unlearn(key);
        self.fresh.remove(&key);
    }

    /// A chunk's samples changed, and nothing was built of it.
    pub(crate) fn unlearn(&mut self, key: NodeKey) {
        if let Some(sight) = &mut self.sight {
            sight.forget(key);
        }
    }

    /// Whether lines have waited a while for the samples of a chunk that is built: it isn't
    /// only that the last build isn't in the last answer yet.
    pub(crate) fn lacks_samples(&self, key: NodeKey) -> bool {
        self.sight.as_ref().is_some_and(|s| s.lacks_samples(key)) && self.fresh.get(&key).is_none_or(|t| self.now - t > 0.5)
    }

    pub(crate) fn sight(&self) -> Option<&sight::Sight> {
        self.sight.as_ref()
    }

    /// Whether all in sight at the start has been asked for.
    pub(crate) fn settled(&self) -> bool {
        self.sight.as_ref().is_none_or(|s| s.settled())
    }

    /// Works out at once which far chunks to have round `eye` (at start-up,
    /// before anything is built).
    pub(crate) fn look_far(&mut self, gen: &WorldGen, eye: Vec3) {
        if !self.far.all && self.sight.is_none() {
            self.far.sight = FarSight::new(gen, &self.far.heights, &[eye], OVER);
            self.far.eye = Some([eye; 2]);
        }
    }

    /// Whether to have a chunk, by the horizon walk: near ones always.
    pub(crate) fn wants(&self, key: NodeKey) -> bool {
        self.sight.is_some() || self.far.all || self.far.sight.touches(key)
    }

    /// Whether a chunk is hidden now.
    pub(crate) fn hides(&self, key: NodeKey) -> bool {
        self.hidden.contains(&key)
    }

    /// Hides a chunk (for tests of what reads it).
    #[cfg(test)]
    pub(crate) fn hide(&mut self, key: NodeKey) {
        self.hidden.insert(key);
    }

    /// Whether a buried chunk was looked into: built, not a stand-in.
    pub(crate) fn is_warm(&self, key: NodeKey) -> bool {
        self.warm.contains(&key)
    }

    /// Buried chunks looked into this session.
    pub fn warm_count(&self) -> usize {
        self.warm.len()
    }
}

/// The far chunks a line over the ground touches ([`FarSight`]): worked out
/// again off the frame when the eye has moved [`Far::STEP`], or goes elsewhere
/// than it was going.
struct Far {
    sight: FarSight,
    heights: Heights,
    /// The eye it was last asked for, and where that was going.
    eye: Option<[Vec3; 2]>,
    task: Option<Task<FarSight>>,
    /// Keep them all (`ATLAS_ALL_FAR`).
    all: bool,
}

impl Far {
    /// How far the eye moves between two walks, along the ground and up.
    const STEP: Vec3 = Vec3::new(16.0, 4.0, 16.0);

    /// The walk is for the eye now and where it will be this many seconds on,
    /// at most [`Far::AHEAD`] units: what comes into view is built by then.
    const SECS: f32 = 2.0;
    const AHEAD: f32 = 300.0;

    fn follow(&mut self, gen: &WorldGen, motion: EyeMotion) {
        if let Some(task) = self.task.take_if(|t| t.is_finished()) {
            self.sight = block_on(task);
        }
        let ahead = (motion.velocity * Self::SECS).clamp_length_max(Self::AHEAD);
        let to = motion.eye + ahead;
        let moved = self.eye.is_none_or(|[e, t]| (e - motion.eye).abs().cmpgt(Self::STEP).any() || (t - to).abs().cmpgt(2.0 * Self::STEP).any());
        if self.all || self.task.is_some() || !moved {
            return;
        }
        self.eye = Some([motion.eye, to]);
        let (gen, heights) = (gen.clone(), self.heights.clone());
        self.task = Some(AsyncComputeTaskPool::get().spawn(async move {
            span!("horizon walk");
            let eyes = [motion.eye, motion.eye + ahead * 0.5, to];
            FarSight::new(&gen, &heights, if ahead.length() > 1.0 { &eyes } else { &eyes[..1] }, OVER)
        }));
    }
}

/// The eye as of a frame, and how it moves.
#[derive(Clone, Copy, Debug)]
struct EyeMotion {
    eye: Vec3,
    /// Units per second, over the last frame.
    velocity: Vec3,
    /// This frame's time step.
    dt: f32,
}

impl EyeMotion {
    fn at_rest(eye: Vec3, dt: f32) -> Self {
        EyeMotion { eye, velocity: Vec3::ZERO, dt }
    }

    /// A frame on. The culling reads the camera's `GlobalTransform`, which
    /// Bevy works out at the end of a frame: the eye it sees is the last
    /// frame's, moved by *that* frame's time step. Over this frame's, a long
    /// frame before a short one read as a burst of speed.
    fn next(self, eye: Vec3, dt: f32) -> Self {
        EyeMotion { eye, velocity: ((eye - self.eye) / self.dt).clamp_length_max(2000.0), dt }
    }
}

/// How far ahead chunks are looked at from, in seconds, and at most in units.
const SOON: (f32, f32) = (0.4, 60.0);

/// Lines a frame to each buried chunk not built.
const PEEKS: usize = 4;

/// After streaming: looks at the chunks once more, and hides those out of sight.
pub fn cull_terrain(mut commands: Commands, mut culling: ResMut<Culling>, lod: Res<TerrainLod>, camera: Query<&GlobalTransform, MainCamera>, time: Res<Time>, mut turn: Local<u32>) {
    let Ok(camera) = camera.single() else { return };
    span!("culling");
    let started = std::time::Instant::now();
    let culling = &mut *culling;
    let eye = culling.eye_for(camera.translation());
    let dt = time.delta_secs().max(1e-4);
    let motion = culling.motion.map_or(EyeMotion::at_rest(eye, dt), |m| m.next(eye, dt));
    culling.motion = Some(motion);
    culling.now = time.elapsed_secs();
    if let Some(mut sight) = culling.sight.take() {
        // One built and waiting for others before it shows is fresh when it does.
        let now = culling.now;
        culling.fresh.iter_mut().filter(|f| lod.waits(*f.0)).for_each(|f| *f.1 = now);
        // Frozen, it looks all round.
        let facing = culling.frozen.is_none().then(|| *camera.forward());
        sight.turn(eye, motion.velocity, facing, culling.now, |sight| lod.looked_through(sight));
        let home = NodeKey::holding(eye.floor().as_ivec3(), 0);
        let hide = |c: &Culling, key: NodeKey| c.on && !sight.draws(key) && lod.wanted().contains(&key) && !key.contains(home) && c.fresh.get(&key).is_none_or(|t| c.now - t > FRESH);
        let (bytes, lines, pass) = sight.stats();
        let stats = CullStats { lines, ..default() };
        culling.show(&mut commands, &lod, hide, stats, started);
        culling.stats.meta = bytes;
        culling.stats.pass = pass;
        culling.sight = Some(sight);
        return;
    }
    culling.far.follow(&lod.gen, motion);

    let solids = match culling.solids.take().filter(|s| s.covers(eye)) {
        Some(s) => s,
        None => Solids::new(&culling.chunks, eye),
    };
    // From inside rock its back faces aren't drawn, and all beyond shows.
    let in_rock = solids.in_rock(eye);
    let ahead = (motion.velocity * SOON.0).clamp_length_max(SOON.1);
    let eyes = [eye, eye + ahead];
    let eyes = if ahead.length() > 1.0 { &eyes[..] } else { &eyes[..1] };
    if !in_rock {
        culling.seen.look(&solids, eyes, culling.chunks.iter().map(|(k, c)| (*k, c)));
        // Buried caves not built: in sight where a line gets to a face of one.
        for key in lod.stand_ins() {
            for _ in 0..PEEKS {
                *turn = turn.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let (face, u, v) = (*turn >> 29, (*turn >> 8 & 1023) as f32 / 1024.0, (*turn >> 18 & 1023) as f32 / 1024.0);
                let axis = (face % 3) as usize;
                let mut at = Vec3::ZERO;
                at[axis] = if face < 4 { -0.01 } else { 1.01 };
                (at[(axis + 1) % 3], at[(axis + 2) % 3]) = (u, v);
                let at = key.min().as_vec3() + at * key.size() as f32;
                if solids.holds(at) && solids.clear(eye, at, 0.0) {
                    culling.warm.insert(key);
                    break;
                }
            }
        }
    }
    culling.solids = Some(solids);

    let stats = CullStats { lines: culling.seen.lines, ..default() };
    let home = NodeKey::holding(eye.floor().as_ivec3(), 0);
    // Not one being replaced, nor the one the eye is in.
    culling.show(&mut commands, &lod, |c, key| c.on && !in_rock && !c.seen.sees(key) && lod.wanted().contains(&key) && !key.contains(home), stats, started);
}

/// How long a chunk just built is drawn though no line has met it yet, while the fan runs.
const FRESH: f32 = 1.0;

impl Culling {
    /// Hides and shows what changed.
    fn show(&mut self, commands: &mut Commands, lod: &TerrainLod, hides: impl Fn(&Culling, NodeKey) -> bool, mut stats: CullStats, started: std::time::Instant) {
        for (key, parts) in lod.shown_parts() {
            let triangles: usize = parts.iter().map(|p| p.triangles).sum();
            stats.triangles += triangles;
            let hide = hides(self, key);
            if hide {
                stats.hidden += 1;
                stats.hidden_triangles += triangles;
            }
            if hide == self.hidden.contains(&key) {
                continue;
            }
            self.changes += 1;
            // Its trees stay: they may stand over what hides the ground.
            for part in parts.iter().filter(|p| !p.tree) {
                if hide {
                    commands.entity(part.entity).try_insert(RenderLayers::layer(CULLED_LAYER));
                } else {
                    commands.entity(part.entity).try_remove::<RenderLayers>();
                }
            }
            if hide {
                self.hidden.insert(key);
            } else {
                self.hidden.remove(&key);
            }
        }
        stats.micros = started.elapsed().as_micros();
        self.stats = stats;
    }
}

#[cfg(test)]
mod sight_tests;
#[cfg(test)]
mod world_tests;

#[cfg(test)]
mod tests {
    use super::*;

    /// The culling sees the eye a frame late: at frame `i` it has moved by
    /// frame `i - 1`'s step. Uneven frames at a steady speed are that speed.
    #[test]
    fn uneven_frames_read_as_the_true_speed() {
        let steps = [0.006, 0.035, 0.006, 0.012, 0.050, 0.004, 0.016, 0.008];
        let mut eye = Vec3::ZERO;
        let mut motion = EyeMotion::at_rest(eye, steps[0]);
        for pair in steps.windows(2) {
            eye.x += 20.0 * pair[0];
            motion = motion.next(eye, pair[1]);
            assert!((motion.velocity - Vec3::X * 20.0).length() < 0.1, "{} at a step of {} after {}", motion.velocity, pair[1], pair[0]);
        }
    }
}
