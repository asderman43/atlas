//! The sight walk (`docs/occluder/sight-walk.md`): the graph walk
//! ([`crate::graph`]) carrying, per space it enters, the directions from the
//! eye that can pass every opening on the way there.
//!
//! - **Directions** are kept as three arcs ([`Cone`]), one per coordinate
//!   plane (xy, yz, zx): the line's direction projected onto that plane lies
//!   in the arc. Angles are pseudo-angles ([`diamond`]), quantized to
//!   `u16` steps round the circle, every arc under half a circle unless
//!   full.
//! - **Crossing a face**, a line from an eye in the eye box E passes where
//!   the two spaces' face masks meet, so inside the link's [`Portal`] P: its
//!   direction lies in the arcs of the box P − E. The cone carried across is
//!   the space's cone intersected with those.
//! - **Several routes** into a space keep the hull of their cones, plane by
//!   plane; a space whose cone (or whose set of exits, the directions taken
//!   ANDed) loosens is walked again.
//! - **A target box** B (a node's mesh) in a space is in sight only if the
//!   space was entered and its cone meets the arcs of B − E in all three
//!   planes.
//!
//! - **Which way it goes.** A line runs one way along each axis, so a space
//!   entered across a face isn't left against it; unless eyes lie on both
//!   sides of that face, when some may look back.
//! - **Inside a node** that keeps its samples ([`crate::inside`]: one dug
//!   into), a line that came in by some squares leaves only by those it can
//!   reach without turning: the links' portals are cut down to them.
//!
//! Every answer holds only for eyes in open space, as the walk's do.

use bevy_math::{prelude::*, DVec3};
use bevy_platform::collections::HashMap;

use atlas_world::lod::NodeKey;

use crate::{
    graph::{has, insert, GraphReach, Portal, Rows, SpaceGraph, DEAD, T},
    inside::EVERY_WAY,
    occlusion::{opposite, CullData, Face, Space, CELLS, FACES, NO_SPACE},
    packed::tiles,
    pieces::{piece_bit, piece_box, pieces_in, PieceSet},
    regions::SampleSpaces,
};

/// A monotone stand-in for the angle of `(x, y)`, on `[0, 4)`: 0 along +x,
/// 1 along +y, 2 along −x, 3 along −y. Opposite directions differ by 2.
pub fn diamond(x: f32, y: f32) -> f32 {
    if y >= 0.0 {
        if x >= 0.0 {
            y / (x + y)
        } else {
            1.0 - x / (-x + y)
        }
    } else if x < 0.0 {
        2.0 - y / (-x - y)
    } else {
        3.0 + x / (x - y)
    }
}

/// Steps round the circle.
pub const STEPS: u32 = 1 << 16;
const HALF: u32 = STEPS / 2;
/// Steps per unit of [`diamond`].
const PER_UNIT: f32 = (STEPS / 4) as f32;

/// A rule broken on purpose, to show a test catches it (tests only).
#[cfg(test)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Break {
    #[default]
    None,
    /// Routes into a space intersected instead of hulled.
    Intersect,
    /// Arcs rounded inward instead of outward.
    RoundInward,
    /// A space whose cone loosens isn't walked again.
    NoRequeue,
    /// Portals from one side's face mask instead of the AND.
    OneSide,
    /// Directions taken across a face that eyes lie on both sides of.
    BothSides,
    /// A space entered again by other squares isn't walked again.
    FirstEntry,
}

/// An arc of directions in one plane: `lo` to `lo + len` steps
/// ([`STEPS`] round, wrapping), both ends in; `len == u16::MAX` is every
/// direction. Any other arc is under half a circle.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Arc {
    pub lo: u16,
    pub len: u16,
}

impl Arc {
    pub const FULL: Arc = Arc { lo: 0, len: u16::MAX };

    pub fn is_full(self) -> bool {
        self.len == u16::MAX
    }

    /// The directions of the points of the box `lo..hi` from the origin:
    /// full if it holds the origin, else between its corners' angles,
    /// rounded outward.
    pub fn of_box(lo: Vec2, hi: Vec2) -> Arc {
        Self::of_box_rounded(lo, hi, 1)
    }

    /// With `pad` steps added at each end (negative: rounded inward).
    fn of_box_rounded(lo: Vec2, hi: Vec2, pad: i32) -> Arc {
        if lo.x <= 0.0 && hi.x >= 0.0 && lo.y <= 0.0 && hi.y >= 0.0 {
            return Arc::FULL;
        }
        // The box lies in an open half plane: its corners' angles span less
        // than half a circle, so each is within 2 of the first.
        let a0 = diamond(lo.x, lo.y);
        let (mut min, mut max) = (0.0f32, 0.0f32);
        for (x, y) in [(hi.x, lo.y), (lo.x, hi.y), (hi.x, hi.y)] {
            let mut d = diamond(x, y) - a0;
            if d > 2.0 {
                d -= 4.0;
            } else if d < -2.0 {
                d += 4.0;
            }
            min = min.min(d);
            max = max.max(d);
        }
        // Nearly half a circle (where rounding could fold it the wrong
        // way): all of it.
        if max - min > 1.99 {
            return Arc::FULL;
        }
        let lo = ((a0 + min) * PER_UNIT).floor() as i64 - pad as i64;
        let hi = ((a0 + max) * PER_UNIT).ceil() as i64 + pad as i64;
        let len = (hi - lo).max(0);
        if len >= HALF as i64 {
            return Arc::FULL;
        }
        Arc { lo: lo.rem_euclid(STEPS as i64) as u16, len: len as u16 }
    }

    /// The directions in both, if any.
    pub fn meet(self, o: Arc) -> Option<Arc> {
        if self.is_full() {
            return Some(o);
        }
        if o.is_full() {
            return Some(self);
        }
        let d = o.lo.wrapping_sub(self.lo) as u32;
        if d <= self.len as u32 {
            return Some(Arc { lo: o.lo, len: (self.len as u32 - d).min(o.len as u32) as u16 });
        }
        let e = self.lo.wrapping_sub(o.lo) as u32;
        if e <= o.len as u32 {
            return Some(Arc { lo: self.lo, len: (o.len as u32 - e).min(self.len as u32) as u16 });
        }
        None
    }

    /// The smallest arc holding both; full from half a circle on.
    pub fn hull(self, o: Arc) -> Arc {
        if self.is_full() || o.is_full() {
            return Arc::FULL;
        }
        let from_self = (o.lo.wrapping_sub(self.lo) as u32 + o.len as u32).max(self.len as u32);
        let from_o = (self.lo.wrapping_sub(o.lo) as u32 + self.len as u32).max(o.len as u32);
        let (lo, len) = if from_self <= from_o { (self.lo, from_self) } else { (o.lo, from_o) };
        if len >= HALF {
            Arc::FULL
        } else {
            Arc { lo, len: len as u16 }
        }
    }

    /// Whether every direction of `o` is in it.
    pub fn covers(self, o: Arc) -> bool {
        if self.is_full() {
            return true;
        }
        if o.is_full() {
            return false;
        }
        let d = o.lo.wrapping_sub(self.lo) as u32;
        d <= self.len as u32 && d + o.len as u32 <= self.len as u32
    }

    /// Whether step `q` is in it.
    pub fn contains(self, q: u16) -> bool {
        self.is_full() || q.wrapping_sub(self.lo) as u32 <= self.len as u32
    }
}

/// The step of a direction `(x, y)` (not zero), rounded down.
pub fn step_of(x: f32, y: f32) -> u16 {
    ((diamond(x, y) * PER_UNIT).floor() as i64).rem_euclid(STEPS as i64) as u16
}

/// Directions as three arcs: projected onto the xy, yz and zx planes.
pub type Cone = [Arc; 3];

pub const FULL_CONE: Cone = [Arc::FULL; 3];

/// The planes' coordinates: (first, second) per plane.
const PLANES: [(usize, usize); 3] = [(0, 1), (1, 2), (2, 0)];

/// The directions of the points of the box `lo..hi` from the origin.
pub fn cone_of_box(lo: Vec3, hi: Vec3) -> Cone {
    cone_rounded(lo, hi, 1)
}

fn cone_rounded(lo: Vec3, hi: Vec3, pad: i32) -> Cone {
    PLANES.map(|(a, b)| Arc::of_box_rounded(Vec2::new(lo[a], lo[b]), Vec2::new(hi[a], hi[b]), pad))
}

/// The directions in both, if any plane-wise.
pub fn meet(a: &Cone, b: &Cone) -> Option<Cone> {
    Some([a[0].meet(b[0])?, a[1].meet(b[1])?, a[2].meet(b[2])?])
}

pub fn hull(a: &Cone, b: &Cone) -> Cone {
    [a[0].hull(b[0]), a[1].hull(b[1]), a[2].hull(b[2])]
}

pub fn covers(a: &Cone, b: &Cone) -> bool {
    (0..3).all(|i| a[i].covers(b[i]))
}

/// Whether the direction `d` (not zero) fits the cone: in each plane where
/// its projection isn't zero, its step is in the arc.
pub fn holds(c: &Cone, d: Vec3) -> bool {
    PLANES.iter().zip(c).all(|(&(a, b), arc)| (d[a] == 0.0 && d[b] == 0.0) || arc.contains(step_of(d[a], d[b])))
}

/// The eyes an answer must hold for: a box round the eye, and the way it goes,
/// in `f64` so that differences from far-off boxes keep their sign.
#[derive(Clone, Copy, Debug)]
pub struct EyeBox {
    pub lo: DVec3,
    pub hi: DVec3,
}

impl EyeBox {
    pub fn new(eye: Vec3, slack: f32) -> EyeBox {
        let (e, s) = (eye.as_dvec3(), slack as f64);
        EyeBox { lo: e - s, hi: e + s }
    }

    /// The eyes on the way from `eye` along `travel`, and `slack` round it.
    pub fn swept(eye: Vec3, travel: Vec3, slack: f32) -> EyeBox {
        let (a, b, s) = (eye.as_dvec3(), eye.as_dvec3() + travel.as_dvec3(), slack as f64);
        EyeBox { lo: a.min(b) - s, hi: a.max(b) + s }
    }

    /// Whether `eye` is one of them.
    pub fn holds(&self, eye: Vec3) -> bool {
        let e = eye.as_dvec3();
        e.cmpge(self.lo).all() && e.cmple(self.hi).all()
    }

    /// The unit cells they lie in, first and last.
    pub fn cells(&self) -> (IVec3, IVec3) {
        (self.lo.floor().as_ivec3(), self.hi.floor().as_ivec3())
    }

    /// Whether eyes lie on both sides of (or on) the plane `at` of `axis`.
    fn straddles(&self, axis: usize, at: i32) -> bool {
        self.lo[axis] <= at as f64 && self.hi[axis] >= at as f64
    }

    /// Whether any lie in or on the box `lo..hi`.
    fn meets(&self, lo: IVec3, hi: IVec3) -> bool {
        self.lo.cmple(hi.as_dvec3()).all() && self.hi.cmpge(lo.as_dvec3()).all()
    }

    /// The box `lo..hi` less every eye: `lo − E.hi .. hi − E.lo`.
    fn minus(&self, lo: DVec3, hi: DVec3) -> (Vec3, Vec3) {
        ((lo - self.hi).as_vec3(), (hi - self.lo).as_vec3())
    }

    /// The directions from any eye to any point of the box `lo..hi`.
    pub fn toward(&self, lo: Vec3, hi: Vec3) -> Cone {
        let (a, b) = self.minus(lo.as_dvec3(), hi.as_dvec3());
        cone_of_box(a, b)
    }

    fn toward_portal(&self, p: &Portal, f: usize, pad: i32) -> Cone {
        let (lo, hi) = p.to_box(f);
        let (a, b) = self.minus(lo.as_dvec3(), hi.as_dvec3());
        cone_rounded(a, b, pad)
    }
}

/// What a sight walk did.
#[derive(Clone, Copy, Debug, Default)]
pub struct SightStats {
    /// Links tried, and those a direction got through.
    pub followed: usize,
    pub passed: usize,
    /// Spaces taken from the queue, and of those, taken again (their cone
    /// or exits loosened after they were walked).
    pub popped: usize,
    pub requeued: usize,
    pub entered: usize,
    /// Times lines were followed inside a node ([`crate::inside`]).
    pub inside: usize,
}

/// Times a walk follows lines inside nodes at most: past it (a land dug
/// full of holes) a space is left by every square again, which only hides
/// less. Tens of microseconds each.
const MAX_INSIDE: usize = if cfg!(test) { usize::MAX } else { 60 };

/// The leaves whose insides a walk follows, and the squares each of their
/// spaces was entered by.
struct Insides<'a> {
    leaves: Vec<(std::ops::Range<u32>, NodeKey, &'a SampleSpaces)>,
    entries: HashMap<u32, Box<[Face; FACES]>>,
}

impl Insides<'_> {
    /// The leaf of space `s`, if it is one of them.
    fn of(&self, s: u32) -> Option<&(std::ops::Range<u32>, NodeKey, &SampleSpaces)> {
        let i = self.leaves.partition_point(|(ids, ..)| ids.end <= s);
        self.leaves.get(i).filter(|(ids, ..)| ids.contains(&s))
    }

    /// Notes that lines enter space `s` by `p`, going across `f`; whether by
    /// new squares.
    fn enter(&mut self, s: u32, p: &Portal, f: usize) -> bool {
        let Some(&(_, key, _)) = self.of(s) else { return false };
        let (bits, rows) = p.squares(key, f);
        let face = &mut self.entries.entry(s).or_insert_with(|| Box::new([[0; CELLS]; FACES]))[opposite(f)];
        rows.fold(false, |new, r| {
            let more = bits & !face[r] != 0;
            face[r] |= bits;
            new | more
        })
    }

    /// The squares space `s` can be left by, on lines with directions in
    /// `cone`: `None` when it isn't followed.
    fn exits(&self, s: u32, cone: &Cone) -> Option<(NodeKey, [Face; FACES])> {
        let (ids, key, samples) = self.of(s)?;
        Some((*key, samples.exits((s - ids.start) as u16, self.entries.get(&s)?, ways(cone))))
    }
}

/// The ways along the axes (bit `s`: up along x, y, z where `s` has bits 0,
/// 1, 2) that some direction of a cone goes.
fn ways(cone: &Cone) -> u8 {
    if *cone == FULL_CONE {
        return EVERY_WAY;
    }
    (0..8u8).filter(|s| {
        let up = |a: usize| s >> a & 1 != 0;
        let quarter = PLANES.map(|(a, b)| {
            let q = match (up(a), up(b)) {
                (true, true) => 0,
                (false, true) => 1,
                (false, false) => 2,
                (true, false) => 3,
            };
            Arc { lo: q * (STEPS / 4) as u16, len: (STEPS / 4) as u16 }
        });
        meet(cone, &quarter).is_some()
    }).fold(0, |out, s| out | 1 << s)
}

/// A sight walk's working state.
struct Walk {
    entered: Vec<u64>,
    queued: Vec<u64>,
    cones: Vec<Cone>,
    /// Per space, the directions taken on the way (ANDed over routes).
    exits: Vec<u8>,
    queue: Vec<u32>,
    stats: SightStats,
    #[cfg(test)]
    brk: Break,
}

impl Walk {
    /// Enters the space of link `t` with `cone`, having taken `dirs`: new,
    /// it is queued (unless a dead end); entered before, its cone is the
    /// hull of both and its exits the AND, and if either loosened, or it was
    /// entered by new squares (`more`), it is walked again.
    #[inline]
    fn visit(&mut self, t: u32, cone: Cone, dirs: u8, more: bool) {
        let s = t & !DEAD;
        let dead = t & DEAD != 0;
        if insert(&mut self.entered, s) {
            self.cones[s as usize] = cone;
            self.exits[s as usize] = dirs;
            self.stats.entered += 1;
            if !dead {
                insert(&mut self.queued, s);
                self.queue.push(s);
            }
            return;
        }
        let old = self.cones[s as usize];
        #[cfg(test)]
        let merged = if self.brk == Break::Intersect { meet(&old, &cone).unwrap_or(old) } else { hull(&old, &cone) };
        #[cfg(not(test))]
        let merged = hull(&old, &cone);
        let d = self.exits[s as usize] & dirs;
        #[cfg(test)]
        let more = more && self.brk != Break::FirstEntry;
        if merged == old && d == self.exits[s as usize] && !more {
            return;
        }
        self.cones[s as usize] = merged;
        self.exits[s as usize] = d;
        #[cfg(test)]
        if self.brk == Break::NoRequeue {
            return;
        }
        if !dead && insert(&mut self.queued, s) {
            self.queue.push(s);
            self.stats.requeued += 1;
        }
    }
}

/// What a sight walk entered, and each entered space's cone.
pub struct SightReach {
    pub reach: GraphReach,
    cones: Vec<Cone>,
    pub eyes: EyeBox,
    pub stats: SightStats,
}

impl SpaceGraph {
    /// The sight walk: [`SpaceGraph::cave_walk`] carrying cones from the
    /// eye box `eyes` (which must hold `eye`), from `start` (the eye's
    /// space; every face without). `None` if the eye is in no leaf.
    pub fn sight_walk(&self, eye: Vec3, eyes: EyeBox, start: Option<Space>) -> Option<SightReach> {
        self.sight_walk_out(eye, eyes, start, None)
    }

    /// The same, leaving the eye's space only by the squares of `exits`
    /// ([`SampleSpaces::exits_from`], for the same eyes).
    pub fn sight_walk_out(&self, eye: Vec3, eyes: EyeBox, start: Option<Space>, exits: Option<&Space>) -> Option<SightReach> {
        #[cfg(test)]
        let brk = self.brk;
        let pad = {
            #[cfg(test)]
            {
                if brk == Break::RoundInward { -2 } else { 1 }
            }
            #[cfg(not(test))]
            {
                1
            }
        };
        let first = self.leaf_at(eye.floor().as_ivec3())?;
        let n = self.recs.len();
        let mut w = Walk {
            entered: vec![0u64; n.div_ceil(64)],
            queued: vec![0u64; n.div_ceil(64)],
            cones: vec![[Arc::default(); 3]; n],
            exits: vec![0u8; n],
            queue: Vec::with_capacity(self.space_count()),
            stats: SightStats::default(),
            #[cfg(test)]
            brk,
        };
        let start = start.unwrap_or(Space::ALL);
        // The eye's space, entered with every direction, as the walk does.
        let (home_first, home_count) = (self.slot_first(first), self.slot_count(first));
        let mut seeded = false;
        for s in 0..home_count {
            if self.is(first, s, &start) {
                insert(&mut w.entered, home_first + s);
                w.cones[(home_first + s) as usize] = FULL_CONE;
                seeded = true;
            }
        }
        if !seeded {
            for s in home_first..home_first + home_count {
                insert(&mut w.entered, s);
                w.cones[s as usize] = FULL_CONE;
            }
        }
        // Dug nodes, but for those eyes lie in: a line may begin there.
        let mut insides = Insides { leaves: self.insides(), entries: HashMap::default() };
        insides.leaves.retain(|(_, k, _)| !eyes.meets(k.min(), k.max()));
        // The direction taken by crossing `p`: none if eyes lie on both
        // sides, as those beyond may look back.
        let taken = |p: &Portal, f: usize| {
            #[cfg(test)]
            if brk == Break::BothSides {
                return 1u8 << f;
            }
            (!eyes.straddles(f / 2, p.plane) as u8) << f
        };
        // The eye's space's links, exactly (with their portals).
        let mut scratch = [0u64; CELLS];
        let (mut links, mut portals) = (Vec::new(), Vec::new());
        for f in 0..FACES {
            let face = &exits.unwrap_or(&start).faces[f];
            if face.iter().all(|&r| r == 0) {
                continue;
            }
            links.clear();
            portals.clear();
            self.meeting(first, f, (tiles(face, T), Rows { r0: 0, rows: face }), &mut scratch, &mut links, &mut portals);
            for (&t, p) in links.iter().zip(&portals) {
                w.stats.followed += 1;
                w.stats.passed += 1;
                let more = insides.enter(t & !DEAD, p, f);
                w.visit(t, eyes.toward_portal(p, f, pad), taken(p, f), more);
            }
        }
        let mut head = 0;
        while let Some(&s) = w.queue.get(head) {
            head += 1;
            w.stats.popped += 1;
            w.queued[s as usize / 64] &= !(1 << (s % 64));
            let (cone, dirs) = (w.cones[s as usize], w.exits[s as usize]);
            let rec = self.recs[s as usize];
            let out = if w.stats.inside < MAX_INSIDE { insides.exits(s, &cone) } else { None };
            w.stats.inside += out.is_some() as usize;
            let mut lo = rec.start as usize;
            for f in 0..FACES {
                let hi = rec.start as usize + rec.end[f] as usize;
                if dirs & 1 << opposite(f) == 0 {
                    for j in lo..hi {
                        w.stats.followed += 1;
                        let mut p = self.portals[j];
                        if let Some((k, exits)) = &out {
                            let Some(cut) = p.within(*k, f, &exits[f]) else { continue };
                            p = cut;
                        }
                        let Some(c) = meet(&cone, &eyes.toward_portal(&p, f, pad)) else { continue };
                        w.stats.passed += 1;
                        let more = insides.enter(self.links[j] & !DEAD, &p, f);
                        w.visit(self.links[j], c, dirs | taken(&p, f), more);
                    }
                }
                lo = hi;
            }
        }
        let Walk { entered, cones, stats, .. } = w;
        Some(SightReach { reach: GraphReach { first: Some(first), entered }, cones, eyes, stats })
    }
}

impl SightReach {
    /// The cone of space `s` of leaf `key`, if the walk entered it.
    pub fn cone(&self, graph: &SpaceGraph, key: NodeKey, s: u16) -> Option<Cone> {
        let &i = graph.index.get(&key)?;
        let id = graph.slot_first(i) + s as u32;
        (s != NO_SPACE && (s as u32) < graph.slot_count(i) && has(&self.reach.entered, id)).then(|| self.cones[id as usize])
    }

    /// Whether a line from an eye can reach the box `lo..hi` in space `s`
    /// of `key`.
    pub fn sees_box(&self, graph: &SpaceGraph, key: NodeKey, s: u16, lo: Vec3, hi: Vec3) -> bool {
        self.cone(graph, key, s).is_some_and(|c| meet(&c, &self.eyes.toward(lo, hi)).is_some())
    }

    /// Whether triangles of `key` in any of `spaces` (its space indices,
    /// [`NO_SPACE`] for none), all inside `bounds`, may be seen. Triangles
    /// in no space are seen if the leaf was reached, as in the walk.
    pub fn sees(&self, graph: &SpaceGraph, key: NodeKey, spaces: &[u16], bounds: Option<(Vec3, Vec3)>) -> bool {
        let Some(&i) = graph.index.get(&key) else { return false };
        let target = bounds.map(|(lo, hi)| self.eyes.toward(lo, hi));
        spaces.iter().any(|&s| {
            if s == NO_SPACE {
                return graph.reached(&self.reach, i);
            }
            let Some(c) = self.cone(graph, key, s) else { return false };
            target.is_none_or(|t| meet(&c, &t).is_some())
        })
    }

    /// The pieces of `key` that a space the walk entered holds and that a
    /// line from an eye can reach there ([`crate::pieces`]), of `of`.
    pub fn pieces_seen(&self, graph: &SpaceGraph, key: NodeKey, of: PieceSet) -> PieceSet {
        let Some(&i) = graph.index.get(&key) else { return 0 };
        let spaces = graph.slot_spaces(i);
        let mut out = 0;
        for s in 0..spaces.len() {
            let Some(c) = self.cone(graph, key, s as u16) else { continue };
            for p in pieces_in(spaces.pieces(s) & of & !out) {
                let (lo, hi) = piece_box(key, p);
                if meet(&c, &self.eyes.toward(lo, hi)).is_some() {
                    out |= piece_bit(p);
                }
            }
        }
        out
    }

    /// Spaces entered.
    pub fn entered_count(&self) -> usize {
        self.reach.entered.iter().map(|w| w.count_ones() as usize).sum()
    }
}

/// [`crate::pieces::unseen`] by sight: per built leaf, its pieces left out
/// of its mesh that an entered space holds where a line from an eye can
/// reach (`sight`: `None` when the walk reaches everywhere).
pub fn unseen_in_sight(leaves: impl IntoIterator<Item = NodeKey>, data: &HashMap<NodeKey, CullData>, graph: &SpaceGraph, sight: Option<&SightReach>) -> Vec<(NodeKey, PieceSet)> {
    let mut out = Vec::new();
    for key in leaves {
        let Some(d) = data.get(&key).filter(|d| d.unmeshed != 0) else { continue };
        let set = match sight {
            Some(r) => r.pieces_seen(graph, key, d.unmeshed),
            None => d.unmeshed & (0..d.occlusion.spaces.len()).fold(0, |a, s| a | d.occlusion.spaces.pieces(s)),
        };
        if set != 0 {
            out.push((key, set));
        }
    }
    out
}

#[cfg(test)]
mod tests;
