//! The culling's test (`docs/research/culling-metadata.md`): methods held to scenes,
//! against a truth that shares no code with them.
//!
//! ```bash
//! cargo run --release --example isosurface_bench -- culling [scene=hills] [method=baseline] [side=1024]
//! ```
//!
//! `scene=` and `method=` take part of a name, or several with commas.

mod fanned;
mod method;
mod scenes;
mod score;
mod truth;
mod world;

use atlas_visibility::meta::{bricks::{Bricks, STOP, TOUCH}, faces::{Cards, Shafts}, slabs::Slabs, slices::Slices, words::Words, Meta};
use fanned::Fanned;
use method::Method;

fn arg(name: &str) -> Option<String> {
    std::env::args().find_map(|a| a.strip_prefix(&format!("{name}=")).map(str::to_string))
}

/// Whether `name` is asked for by `arg` (all are, without one).
fn asked(of: &Option<String>, name: &str) -> bool {
    of.as_ref().is_none_or(|o| o.split(',').any(|o| name.contains(o)))
}

type Make = Box<dyn Fn() -> Box<dyn Method>>;

fn methods() -> Vec<Make> {
    fn fan<M: Meta + 'static>(name: &'static str, tiers: Option<f32>) -> Make {
        Box::new(move || Box::new(Fanned::<M>::new(name, arg("lines").map_or(512, |l| l.parse().expect("lines=count")), tiers)))
    }
    vec![
        Box::new(|| Box::<method::Lines>::default()),
        fan::<Bricks<4, TOUCH>>("bricks 4", None),
        fan::<Bricks<10, TOUCH>>("bricks 10", None),
        fan::<Bricks<15, TOUCH>>("bricks 15", None),
        fan::<Bricks<30, TOUCH>>("bricks 30", None),
        fan::<Bricks<10, STOP>>("stop 10", None),
        fan::<Bricks<20, STOP>>("stop 20", None),
        fan::<Slices<10>>("slices 10", None),
        fan::<Slices<15>>("slices 15", None),
        fan::<Slabs<10>>("slabs 10", None),
        fan::<Slabs<20>>("slabs 20", None),
        fan::<Shafts<1>>("shafts 1", None),
        fan::<Shafts<2>>("shafts 2", None),
        fan::<Shafts<3>>("shafts 3", None),
        fan::<Cards<10>>("cards 10", None),
        fan::<Words>("words", None),
        fan::<Bricks<4, TOUCH>>("tiers 4", Some(0.35)),
        fan::<Bricks<10, TOUCH>>("tiers 10", Some(0.35)),
        fan::<Bricks<15, TOUCH>>("tiers 15", Some(0.35)),
        fan::<Bricks<10, TOUCH>>("tiers 10 any", Some(0.01)),
        fan::<Bricks<10, TOUCH>>("tiers 10 half", Some(0.5)),
    ]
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
