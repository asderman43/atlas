//! The culling's test (`docs/research/culling-metadata.md`): methods held to scenes,
//! against a truth that shares no code with them.
//!
//! ```bash
//! cargo run --release --example isosurface_bench -- culling [scene=hills] [method=words] [side=1024]
//! ```
//!
//! `scene=` and `method=` take part of a name, or several with commas. A new method is an
//! [`method::Method`] in [`methods`]; what those before it measured is in the record.

mod fanned;
mod method;
mod replay;
mod scenes;
mod score;
mod truth;
mod world;

use fanned::Fanned;
use method::Method;
pub use replay::run as replay;

fn arg(name: &str) -> Option<String> {
    std::env::args().find_map(|a| a.strip_prefix(&format!("{name}=")).map(str::to_string))
}

/// Whether `name` is asked for by `arg` (all are, without one).
fn asked(of: &Option<String>, name: &str) -> bool {
    of.as_ref().is_none_or(|o| o.split(',').any(|o| name.contains(o)))
}

type Make = Box<dyn Fn() -> Box<dyn Method>>;

fn methods() -> Vec<Make> {
    let lines = || arg("lines").map_or(512, |l| l.parse().expect("lines=count"));
    vec![Box::new(move || Box::new(Fanned::new("words", lines())))]
}

pub fn run() {
    let side = arg("side").map_or(1024, |s| s.parse().expect("side=pixels"));
    let (only, which) = (arg("scene"), arg("method"));
    println!("-- culling: truth by {side} pixels a side of the cube, a quarter of it moving --");
    for name in scenes::NAMES.into_iter().filter(|n| asked(&only, n)) {
        let mut scene = scenes::scene(name);
        let middle = scene.to.map_or(scene.eye, |(to, _)| scene.eye.midpoint(to));
        let leaves = scene.world.leaves(middle);
        let truths = score::truths(&scene, &leaves, side);
        println!("\n{name}, {:.0}: {} chunks, {} in sight", scene.eye, leaves.len(), truths.last().unwrap().len());
        score::head();
        for make in methods() {
            let mut m = make();
            if asked(&which, &m.name()) {
                score::run(&scene, &leaves, &truths, side, &mut *m).print();
            }
        }
    }
}
