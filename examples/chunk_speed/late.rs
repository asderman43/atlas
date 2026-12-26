//! How late chunks came in a flight, and what they waited for: the game's log
//! (`ATLAS_CHUNK_LOG`) against what is really in sight, by a line a pixel through the chunks'
//! own triangles (the culling harness's `truth.rs`).

use std::sync::atomic::{AtomicUsize, Ordering};

use atlas_world::{edits::EditStore, lod::NodeKey};
use bevy::{math::{IVec3, Vec3}, platform::collections::{HashMap, HashSet}};

#[allow(dead_code)]
mod harness {
    #[path = "../../../isosurface_bench/culling/truth.rs"]
    pub mod truth;
    #[path = "../../../isosurface_bench/culling/world.rs"]
    pub mod world;
}
use harness::{truth::first, world::{Known, Source, World}};

/// Lines a frame, across and down; the camera is 45 degrees high.
const WIDE: usize = 192;
const HIGH: usize = 108;

struct Frame {
    t: f64,
    eye: Vec3,
    ahead: Vec3,
    ms: f64,
    changes: Vec<(char, NodeKey)>,
}

fn read(path: &str) -> Vec<Frame> {
    let mut out: Vec<Frame> = Vec::new();
    for line in std::fs::read_to_string(path).expect("the chunk log").lines() {
        let mut w = line.split_whitespace();
        let kind = w.next().unwrap().chars().next().unwrap();
        if kind == 'F' {
            let n: Vec<f64> = w.map(|v| v.parse().unwrap()).collect();
            let v = |i: usize| Vec3::new(n[i] as f32, n[i + 1] as f32, n[i + 2] as f32);
            out.push(Frame { t: n[0], eye: v(1), ahead: v(4), ms: n[7], changes: Vec::new() });
        } else {
            let n: Vec<i32> = w.map(|v| v.parse().unwrap()).collect();
            out.last_mut().unwrap().changes.push((kind, NodeKey { level: n[0] as u8, index: IVec3::new(n[1], n[2], n[3]) }));
        }
    }
    out
}

/// A chunk in sight and not drawn yet: when it came into sight, and since when each step of
/// its way is done.
#[derive(Clone, Copy)]
struct Wait {
    since: f64,
    asked: Option<f64>,
    began: Option<f64>,
    done: Option<f64>,
    /// The share of the picture it lacked at the most, and whether nothing was there instead.
    share: f32,
    hole: bool,
}

pub fn report(path: &str, every: usize) {
    let frames = read(path);
    let start = frames[0].t;
    let mut world = World::new(Source::Generated(EditStore::default()));
    let mut now: HashMap<char, HashMap<NodeKey, f64>> = "WABDIV".chars().map(|c| (c, HashMap::default())).collect();
    let mut waits: HashMap<NodeKey, Wait> = HashMap::default();
    let mut seen: HashSet<NodeKey> = HashSet::default();
    let mut over: Vec<(NodeKey, Wait, f64)> = Vec::new();
    // Picture-seconds with nothing there, and with something coarser or finer.
    let (mut hole, mut blur, mut worst_hole) = (0.0, 0.0, 0.0f64);
    let mut last_look = start;
    let mut needed = 0;
    // Every build: whether a line had asked for it, or it goes in the place of one there.
    let mut builds: Vec<(NodeKey, &str)> = Vec::new();
    let mut shown: HashSet<NodeKey> = HashSet::default();
    for (i, f) in frames.iter().enumerate() {
        for (kind, key) in &f.changes {
            if *kind == 'B' {
                let asked = now[&'A'].contains_key(key) || f.changes.contains(&('A', *key));
                let instead = now[&'I'].keys().any(|k| k != key && k.overlaps(*key));
                builds.push((*key, if asked { "a line got to it" } else if instead { "in the place of one there" } else { "other" }));
            }
            if *kind == 'V' {
                shown.insert(*key);
            }
            let set = now.get_mut(&kind.to_ascii_uppercase()).unwrap();
            if kind.is_ascii_uppercase() {
                set.insert(*key, f.t);
            } else {
                set.remove(key);
            }
            if let Some(w) = waits.get_mut(key) {
                match kind {
                    'A' => w.asked = w.asked.or(Some(f.t)),
                    'B' => (w.began, w.done) = (Some(f.t), None),
                    'D' => w.done = Some(f.t),
                    // Finished and put in place within a frame.
                    'I' => w.done = w.done.or(Some(f.t)),
                    'V' => over.push((*key, waits.remove(key).unwrap(), f.t)),
                    _ => {}
                }
            }
        }
        if i % every != 0 {
            continue;
        }
        let keys: Vec<NodeKey> = now[&'W'].keys().copied().collect();
        world.nodes.retain(|k, _| now[&'W'].contains_key(k));
        world.build(&keys);
        let chunks: HashMap<NodeKey, (u32, &Known)> = keys.iter().enumerate().map(|(i, k)| (*k, (i as u32, &world.nodes[k]))).collect();
        let right = f.ahead.cross(Vec3::Y).normalize();
        let up = right.cross(f.ahead);
        let tan = (std::f32::consts::FRAC_PI_4 * 0.5).tan();
        let row = AtomicUsize::new(0);
        let work = || {
            let mut counts: HashMap<u32, u32> = HashMap::default();
            loop {
                let y = row.fetch_add(1, Ordering::Relaxed);
                if y >= HIGH {
                    return counts;
                }
                for x in 0..WIDE {
                    let (u, v) = (2.0 * (x as f32 + 0.5) / WIDE as f32 - 1.0, 1.0 - 2.0 * (y as f32 + 0.5) / HIGH as f32);
                    let d = (f.ahead + right * u * tan * WIDE as f32 / HIGH as f32 + up * v * tan).normalize();
                    if let Some(id) = first(&chunks, f.eye, d) {
                        *counts.entry(id).or_default() += 1;
                    }
                }
            }
        };
        let mut counts: HashMap<NodeKey, u32> = HashMap::default();
        for part in std::thread::scope(|s| (0..6).map(|_| s.spawn(work)).collect::<Vec<_>>().into_iter().map(|h| h.join().unwrap()).collect::<Vec<_>>()) {
            part.into_iter().for_each(|(id, n)| *counts.entry(keys[id as usize]).or_default() += n);
        }
        let drawn = &now[&'V'];
        let dt = f.t - last_look;
        let (mut lack, mut coarse) = (0.0f64, 0.0f64);
        for (key, n) in &counts {
            needed += seen.insert(*key) as usize;
            if drawn.contains_key(key) {
                continue;
            }
            let share = *n as f32 / (WIDE * HIGH) as f32;
            let nothing = !drawn.keys().any(|d| d.overlaps(*key));
            *if nothing { &mut lack } else { &mut coarse } += share as f64;
            // In sight at the look before: since then; else since it is wanted, or now.
            let w = waits.entry(*key).or_insert_with(|| Wait {
                since: now[&'W'][key].max(last_look),
                asked: now[&'A'].get(key).copied(),
                began: now[&'B'].get(key).copied(),
                done: now[&'D'].get(key).or(now[&'I'].get(key)).copied(),
                share: 0.0,
                hole: false,
            });
            w.share = w.share.max(share);
            w.hole |= nothing;
        }
        // Gone out of sight, or no longer wanted, before it came.
        waits.retain(|k, _| counts.contains_key(k));
        (hole, blur, worst_hole) = (hole + lack * dt, blur + coarse * dt, worst_hole.max(lack));
        last_look = f.t;
    }
    let ms = |v: &mut Vec<f64>| {
        v.sort_by(f64::total_cmp);
        let at = |q: f64| v.get(((v.len() as f64 - 1.0) * q).round().max(0.0) as usize).copied().unwrap_or(0.0) * 1000.0;
        format!("middle {:.0}, 90% {:.0}, worst {:.0} ms", at(0.5), at(0.9), at(1.0))
    };
    println!("{path}: {} frames in {:.1} s; {needed} chunks came into sight, {} of them late, {} never came", frames.len(), last_look - start, over.len(), waits.len());
    println!("  picture lacking: nothing there {:.4} picture-seconds (worst moment {:.2}%), another level there {:.3}", hole, worst_hole * 100.0, blur);
    for (name, holes) in [("nothing there", true), ("another level there", false)] {
        let of: Vec<_> = over.iter().filter(|o| o.1.hole == holes).collect();
        println!("  {name}: {} late; from needed to drawn {}", of.len(), ms(&mut of.iter().map(|o| o.2 - o.1.since).collect()));
        // Its steps, each from the end of the one before, none before it was needed. One in the
        // place of a chunk that is drawn is built whether a line asks for it or not.
        let mut steps = [const { Vec::new() }; 4];
        for (_, w, drawn) in &of {
            let asked = [w.asked, w.began, w.done, Some(*drawn)].into_iter().flatten().fold(f64::INFINITY, f64::min).max(w.since);
            let began = w.began.unwrap_or(asked).max(asked);
            let done = w.done.unwrap_or(began).max(began);
            for (s, d) in steps.iter_mut().zip([asked - w.since, began - asked, done - began, drawn - done]) {
                s.push(d.max(0.0));
            }
        }
        for (step, s) in ["found by a line", "waiting to be built", "building", "built, not shown"].iter().zip(&mut steps) {
            println!("    {step:<20} {:>5.1}% of it; {}", 100.0 * s.iter().sum::<f64>() / of.iter().map(|o| o.2 - o.1.since).sum::<f64>().max(1e-9), ms(s));
        }
    }
    // Under the ground, and in sight at no look (nor, for the game, drawn for good reason).
    let buried: Vec<bool> = builds.iter().map(|b| world.underground(b.0) && !seen.contains(&b.0)).collect();
    println!("  {} builds, {} of them under the ground and never in sight:", builds.len(), buried.iter().filter(|b| **b).count());
    for why in ["a line got to it", "in the place of one there", "other"] {
        let of = |b: bool| builds.iter().zip(&buried).filter(|x| x.0 .1 == why && *x.1 == b).count();
        println!("    {why:<26} {:>4} such, {:>4} not", of(true), of(false));
    }
    let mut times: Vec<f64> = frames.iter().skip(1).map(|f| f.ms).collect();
    times.sort_by(f64::total_cmp);
    let at = |q: f64| times[((times.len() - 1) as f64 * q) as usize];
    println!("  frame ms: middle {:.2}, 99% {:.2}, worst {:.2}", at(0.5), at(0.99), at(1.0));
}
