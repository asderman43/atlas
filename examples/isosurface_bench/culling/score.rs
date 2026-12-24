//! Runs a method on a scene and scores it against the truth.

use std::time::{Duration, Instant};

use bevy::{math::Vec3, platform::collections::HashMap};
use atlas_world::lod::NodeKey;

use super::{method::{Look, Method}, scenes::Scene, truth::{self, InSight}};

/// Frames a scene stands still before it moves: loading isn't what is measured.
const LOAD: usize = 300;

/// Frames a second, and builds at once (the game's async threads here).
const RATE: f32 = 60.0;
const WORKERS: usize = 4;

/// What a method did in a scene.
#[derive(Clone, Debug, Default)]
pub struct Score {
    pub method: String,
    /// All metadata, tables.
    pub meta: usize,
    pub shared: usize,
    /// Held though out of sight: chunks and their meshes' bytes, underground and not.
    pub under: (usize, usize),
    pub behind: (usize, usize),
    /// All meshes held.
    pub held: (usize, usize),
    /// Triangles drawn, and in sight.
    pub drawn: usize,
    pub truth: usize,
    /// In sight and not drawn: chunks, and pixels in a million of the whole sphere.
    pub missed: (usize, f32),
    /// A frame's work, on it and off it (ms): the middle one and the worst.
    pub frame: (f32, f32),
    pub off: (f32, f32),
    pub lines: usize,
    /// Metadata a chunk (µs), against building the chunk.
    pub made: (f32, f32),
    /// Frames until a chunk come into view is drawn: middle and worst; how many came.
    pub late: (f32, f32, usize),
}

/// The builds under way, on a clock of the scene's own.
struct Builders {
    free: Vec<f32>,
    going: HashMap<NodeKey, f32>,
}

impl Builders {
    fn turn(&mut self, method: &mut dyn Method, look: &Look, made: &mut Vec<Duration>) {
        let done: Vec<NodeKey> = self.going.iter().filter(|g| *g.1 <= look.now).map(|g| *g.0).collect();
        for k in done {
            self.going.remove(&k);
            made.push(method.built(k, &look.world.nodes[&k]));
        }
        if self.going.len() >= method.at_once() {
            return;
        }
        for k in method.wants(look) {
            if self.going.len() >= method.at_once() {
                break;
            }
            if self.going.contains_key(&k) {
                continue;
            }
            let took = look.world.nodes[&k].as_ref().map_or(2e-4, |n| n.took.as_secs_f32());
            let worker = self.free.iter_mut().min_by(|a, b| a.total_cmp(b)).unwrap();
            *worker = worker.max(look.now) + took;
            self.going.insert(k, *worker);
        }
    }
}

fn spread(mut v: Vec<f32>) -> (f32, f32) {
    v.sort_by(f32::total_cmp);
    (v.get(v.len() / 2).copied().unwrap_or(0.0), v.last().copied().unwrap_or(0.0))
}

/// The truth of a scene, kept in `target/culling-truth` under a name that changes with
/// the sources that make it and with the scene's triangles.
pub fn truths(scene: &Scene, leaves: &[NodeKey], side: usize) -> Vec<InSight> {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut h = DefaultHasher::new();
    (include_str!("scenes.rs"), include_str!("truth.rs"), include_str!("world.rs"), include_str!("score.rs").split("fn place").nth(1).map(|s| s.split("pub fn run").next())).hash(&mut h);
    (side, leaves.len(), EVERY, LOAD).hash(&mut h);
    for k in leaves {
        (k.level, k.index.to_array(), scene.world.nodes[k].as_ref().map_or(0, |n| n.triangles)).hash(&mut h);
    }
    let path = std::path::PathBuf::from("target/culling-truth").join(format!("{}-{:016x}", scene.name.replace(' ', "-"), h.finish()));
    let ids: HashMap<NodeKey, usize> = leaves.iter().enumerate().map(|(i, k)| (*k, i)).collect();
    if let Ok(text) = std::fs::read_to_string(&path) {
        let pair = |w: &str| w.split_once(':').map(|(i, n)| (leaves[i.parse::<usize>().unwrap()], n.parse().unwrap())).unwrap();
        return text.lines().map(|l| l.split_whitespace().map(pair).collect()).collect();
    }
    let out = work_out(scene, leaves, side);
    let text: Vec<String> = out.iter().map(|s| s.iter().map(|(k, n)| format!("{}:{n}", ids[k])).collect::<Vec<_>>().join(" ") + "\n").collect();
    std::fs::create_dir_all("target/culling-truth").and_then(|_| std::fs::write(&path, text.concat())).expect("keeping the truth");
    out
}

/// At its eye, or every so many frames along its way.
fn work_out(scene: &Scene, leaves: &[NodeKey], side: usize) -> Vec<InSight> {
    match scene.to {
        None => vec![truth::in_sight(&scene.world, leaves, scene.eye, side)],
        Some(_) => (LOAD - EVERY..frames(scene)).step_by(EVERY).map(|f| truth::in_sight(&scene.world, leaves, place(scene, f), side / 4)).collect(),
    }
}

const EVERY: usize = 6;

fn frames(scene: &Scene) -> usize {
    scene.to.map_or(600, |(to, speed)| LOAD + (scene.eye.distance(to) / speed * RATE) as usize)
}

/// The eye at a frame: at rest while loading, then on its way.
fn place(scene: &Scene, frame: usize) -> Vec3 {
    let Some((to, speed)) = scene.to else { return scene.eye };
    let gone = frame.saturating_sub(LOAD) as f32 / RATE * speed;
    scene.eye + (to - scene.eye).clamp_length_max(gone)
}

pub fn run(scene: &Scene, leaves: &[NodeKey], truths: &[InSight], side: usize, method: &mut dyn Method) -> Score {
    let world = &scene.world;
    let look = |frame: usize| {
        let eye = place(scene, frame);
        let velocity = if frame == 0 { Vec3::ZERO } else { (eye - place(scene, frame - 1)) * RATE };
        Look { world, leaves, eye, velocity, now: frame as f32 / RATE }
    };
    let mut builders = Builders { free: vec![0.0; WORKERS], going: HashMap::default() };
    let (mut on, mut off, mut made) = (Vec::new(), Vec::new(), Vec::new());
    let mut waiting: HashMap<NodeKey, usize> = HashMap::default();
    let mut late = Vec::new();
    let mut missed = (0, 0.0f32);
    method.start(&look(0));
    let last = frames(scene) - 1;
    for frame in 0..=last {
        let l = look(frame);
        builders.turn(method, &l, &mut made);
        let started = Instant::now();
        let away = method.frame(&l);
        let took = started.elapsed();
        if frame >= if scene.to.is_some() { LOAD } else { 60 } {
            on.push((took - away).as_secs_f32() * 1e3);
            off.push(away.as_secs_f32() * 1e3);
        }
        waiting.retain(|k, since| {
            let wait = !method.draws(*k);
            if !wait {
                late.push((frame - *since) as f32);
            }
            wait
        });
        if scene.to.is_some() && frame % EVERY == 0 && frame >= LOAD {
            let (now, before) = (&truths[(frame - LOAD) / EVERY + 1], &truths[(frame - LOAD) / EVERY]);
            for k in now.keys().filter(|k| !before.contains_key(*k)) {
                waiting.entry(*k).or_insert(frame);
            }
            let m = misses(now, method, side / 4);
            if super::arg("why").is_some() {
                for (k, px) in now.iter().filter(|s| !method.draws(*s.0)) {
                    println!("  frame {frame}: L{} {} {px} px, new {}, held {}: {}", k.level, k.index, !before.contains_key(k), method.holds(*k), method.why(*k));
                }
            }
            missed = (missed.0.max(m.0), missed.1.max(m.1));
        }
    }
    late.extend(waiting.values().map(|s| (last - s) as f32));
    let sight = truths.last().unwrap();
    if scene.to.is_none() {
        missed = misses(sight, method, side);
        if super::arg("why").is_some() {
            for (k, px) in sight.iter().filter(|s| !method.draws(*s.0)) {
                let n = world.nodes[k].as_ref().unwrap();
                println!("  L{} {} {px} px, {} triangles, {:.0}..{:.0}: {}", k.level, k.index, n.triangles, n.bounds.0, n.bounds.1, method.why(*k));
            }
        }
    }
    let nodes: Vec<_> = leaves.iter().filter_map(|k| world.nodes[k].as_ref().ok().map(|n| (*k, n.clone()))).collect();
    let held: Vec<_> = nodes.iter().filter(|n| method.holds(n.0)).collect();
    let sum = |of: &dyn Fn(NodeKey) -> bool| held.iter().filter(|n| of(n.0)).fold((0, 0), |s, n| (s.0 + 1, s.1 + n.1.bytes));
    let builds: Duration = nodes.iter().map(|n| n.1.took).sum();
    let count = late.len();
    let late = spread(late);
    let (meta, shared) = method.bytes();
    made.retain(|d| !d.is_zero());
    Score {
        method: method.name(),
        meta,
        shared,
        under: sum(&|k| !sight.contains_key(&k) && world.underground(k)),
        behind: sum(&|k| !sight.contains_key(&k) && !world.underground(k)),
        held: sum(&|_| true),
        drawn: nodes.iter().filter(|n| method.draws(n.0)).map(|n| n.1.triangles).sum(),
        truth: nodes.iter().filter(|n| sight.contains_key(&n.0)).map(|n| n.1.triangles).sum(),
        missed,
        frame: spread(on),
        off: spread(off),
        lines: method.lines(),
        made: (made.iter().sum::<Duration>().as_secs_f32() * 1e6 / made.len().max(1) as f32, builds.as_secs_f32() * 1e6 / nodes.len().max(1) as f32),
        late: (late.0, late.1, count),
    }
}

fn misses(sight: &InSight, method: &dyn Method, side: usize) -> (usize, f32) {
    sight.iter().filter(|s| !method.draws(*s.0)).fold((0, 0.0), |m, s| (m.0 + 1, m.1 + *s.1 as f32 * 1e6 / (6 * side * side) as f32))
}

pub fn head() {
    println!("{:<18} {:>8} {:>7} {:>7} {:>13} {:>13} {:>8} {:>8} {:>6} {:>5} {:>7} {:>13} {:>13} {:>6} {:>6} {:>14}", "method", "meta KB", "tables", "mesh MB", "hidden, under", "hidden, land", "drawn k", "truth k", "over", "miss", "ppm", "frame ms", "off ms", "lines", "made µs", "late frames");
}

impl Score {
    pub fn print(&self) {
        let mb = |b: usize| b as f32 / 1e6;
        println!(
            "{:<18} {:>8.1} {:>7.0} {:>7.1} {:>4} {:>5.1} MB {:>4} {:>5.1} MB {:>8} {:>8} {:>5.0}% {:>5} {:>7.1} {:>6.3} {:>6.3} {:>6.3} {:>6.3} {:>6} {:>7.0} {:>4.0} {:>4.0} of {:>2}  build {:.0} µs",
            self.method, self.meta as f32 / 1024.0, self.shared as f32 / 1024.0, mb(self.held.1), self.under.0, mb(self.under.1), self.behind.0, mb(self.behind.1), self.drawn / 1000, self.truth / 1000,
            (self.drawn as f32 / self.truth.max(1) as f32 - 1.0) * 100.0, self.missed.0, self.missed.1, self.frame.0, self.frame.1, self.off.0, self.off.1, self.lines, self.made.0, self.late.0, self.late.1, self.late.2, self.made.1
        );
    }
}
