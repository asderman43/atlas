//! What the camera can see of the terrain (`docs/memory/culling.md`).
//!
//! Lines go out from the eye in the background ([`sight`]); a chunk none meets (but a [`far`]
//! one) is hidden whole, by moving its parts to [`CULLED_LAYER`], and after a while isn't there at all. The
//! stream hands each chunk it builds over ([`Culling::node_built`], [`Culling::node_gone`])
//! and asks what to build ([`Culling::sight`]). Trees go by a rule of their own ([`objects`]).

pub(crate) mod far;
pub(crate) mod objects;
pub(crate) mod probe;
pub(crate) mod sight;

use bevy::{
    camera::visibility::RenderLayers,
    platform::collections::{HashMap, HashSet},
    prelude::*,
};

use atlas_visibility::objects::lists::{over_line, EVERYTHING};
use atlas_world::lod::NodeKey;

use crate::{dev::span, render::MainCamera, terrain::stream::TerrainLod};

/// The render layer hidden chunks go to: the camera doesn't see it.
pub const CULLED_LAYER: usize = 1;

/// What the last frame's culling did.
#[derive(Clone, Copy, Debug, Default)]
pub struct CullStats {
    /// Chunks hidden, and triangles of the ground: drawn and hidden, and hidden.
    pub hidden: usize,
    pub triangles: usize,
    pub hidden_triangles: usize,
    /// Lines of sight drawn, and the time it all took.
    pub lines: usize,
    pub micros: u128,
    /// Bytes of what is kept of the chunks, and the time of the last pass, in the background.
    pub meta: usize,
    pub pass: u128,
}

#[derive(Resource)]
pub struct Culling {
    /// Culling on (C toggles it).
    pub on: bool,
    /// Per built chunk, its mesh's world box, if it has one.
    bounds: HashMap<NodeKey, Option<(Vec3, Vec3)>>,
    /// The chunks hidden now.
    hidden: HashSet<NodeKey>,
    motion: Option<EyeMotion>,
    /// The eye it stays at, whatever the camera does (F4, `probe.rs`).
    frozen: Option<Vec3>,
    pub stats: CullStats,
    /// Chunks hidden or shown since the recorder last took it.
    pub changes: u32,
    sight: sight::Sight,
    /// Trees, by a rule of their own.
    pub(crate) objects: objects::Objects,
    /// When chunks were built: one just built is drawn until it has been looked at.
    fresh: HashMap<NodeKey, f32>,
    now: f32,
}

impl Default for Culling {
    fn default() -> Self {
        Culling {
            on: true,
            bounds: HashMap::default(),
            hidden: HashSet::default(),
            motion: None,
            frozen: None,
            stats: CullStats::default(),
            changes: 0,
            sight: sight::Sight::default(),
            objects: Default::default(),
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

    /// A chunk was built, or built again: its parts are new, and drawn. `learned` is what
    /// lines find there; `None` for a stand-in, which says nothing of its chunk.
    pub(crate) fn node_built(&mut self, key: NodeKey, bounds: Option<(Vec3, Vec3)>, learned: Option<sight::Learned>) {
        if let Some(learned) = learned {
            self.sight.learned(key, learned);
            self.fresh.insert(key, self.now);
        }
        self.bounds.insert(key, bounds);
        self.hidden.remove(&key);
    }

    /// A chunk was retired, with its parts.
    pub(crate) fn node_gone(&mut self, key: NodeKey) {
        self.bounds.remove(&key);
        self.hidden.remove(&key);
        self.fresh.remove(&key);
        self.unlearn(key);
    }

    /// A chunk's samples changed, and nothing was built of it.
    pub(crate) fn unlearn(&mut self, key: NodeKey) {
        self.sight.forget(key);
    }

    /// The time of the last frame's culling.
    pub(crate) fn now(&self) -> f32 {
        self.now
    }

    /// What lines say of the chunks.
    pub(crate) fn sight(&self) -> &sight::Sight {
        &self.sight
    }

    /// Whether a line got to the part of `old` that finer `key` is to take the place of. One
    /// built just now may not have been looked at: until it has, any part may be in sight. So may
    /// any of a far one: no line says anything of it ([`far`]).
    pub(crate) fn gets_to(&self, old: NodeKey, key: NodeKey) -> bool {
        far::is_far(old) || self.sight.gets_to(old, key).unwrap_or_else(|| self.is_fresh(old, self.now))
    }

    fn is_fresh(&self, key: NodeKey, now: f32) -> bool {
        self.fresh.get(&key).is_some_and(|t| now - t <= FRESH)
    }

    /// For a test: hides the chunk `hidden`, and has all things in sight that touch `counts`.
    #[cfg(test)]
    pub(crate) fn stage(&mut self, commands: &mut Commands, hidden: NodeKey, counts: NodeKey) {
        self.hidden.insert(hidden);
        self.objects.see(commands, HashMap::from_iter([(counts, EVERYTHING)]));
    }

    /// Whether a chunk is hidden now.
    pub(crate) fn hides(&self, key: NodeKey) -> bool {
        self.hidden.contains(&key)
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

/// How long a chunk just built is drawn though no line has met it yet.
const FRESH: f32 = 1.0;

/// After streaming: puts in place what the last pass of lines says, and sends the next.
pub fn cull_terrain(mut commands: Commands, mut culling: ResMut<Culling>, lod: Res<TerrainLod>, camera: Query<&GlobalTransform, MainCamera>, time: Res<Time>) {
    let Ok(camera) = camera.single() else { return };
    span!("culling");
    let started = std::time::Instant::now();
    let culling = &mut *culling;
    let eye = culling.eye_for(camera.translation());
    let dt = time.delta_secs().max(1e-4);
    let motion = culling.motion.map_or(EyeMotion::at_rest(eye, dt), |m| m.next(eye, dt));
    culling.motion = Some(motion);
    let now = time.elapsed_secs();
    culling.now = now;
    // One built and waiting for others before it shows is fresh when it does.
    culling.fresh.iter_mut().filter(|f| lod.waits(*f.0)).for_each(|f| *f.1 = now);
    // Frozen, it looks all round.
    let facing = culling.frozen.is_none().then(|| *camera.forward());
    culling.sight.turn(eye, motion.velocity, facing, now, |sight| lod.looked_through(sight));

    let (meta, lines, pass) = culling.sight.stats();
    let mut stats = CullStats { lines, meta, pass, ..default() };
    let home = NodeKey::holding(eye.floor().as_ivec3(), 0);
    for (key, parts) in lod.shown_parts() {
        let triangles: usize = parts.iter().filter(|p| !p.tree).map(|p| p.triangles).sum();
        stats.triangles += triangles;
        // Not one being replaced, nor the one the eye is in, nor one not looked at yet, nor
        // a far one.
        let new = culling.is_fresh(key, now);
        let hide = culling.on && !culling.sight.draws(key) && lod.wanted().contains(&key) && !key.contains(home) && !new && !far::is_far(key);
        if hide {
            stats.hidden += 1;
            stats.hidden_triangles += triangles;
        }
        if hide == culling.hidden.contains(&key) {
            continue;
        }
        culling.changes += 1;
        // Its trees go by their own rule: they may stand over what hides the ground.
        for part in parts.iter().filter(|p| !p.tree) {
            if hide {
                commands.entity(part.entity).try_insert(RenderLayers::layer(CULLED_LAYER));
            } else {
                commands.entity(part.entity).try_remove::<RenderLayers>();
            }
        }
        if hide {
            culling.hidden.insert(key);
        } else {
            culling.hidden.remove(&key);
        }
    }
    // From what height on things are in sight, chunk by chunk.
    let sight = &culling.sight;
    let from = |(key, ground): (NodeKey, bool)| {
        if ground && !culling.hidden.contains(&key) || key.contains(home) || sight.is_air(key) {
            return Some((key, EVERYTHING));
        }
        Some((key, over_line(key, sight.lowest_line(key)?)))
    };
    let from: HashMap<NodeKey, f32> = lod.shown_nodes().filter_map(from).collect();
    culling.changes += culling.objects.see(&mut commands, from);
    stats.micros = started.elapsed().as_micros();
    culling.stats = stats;
}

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
