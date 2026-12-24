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

use atlas_visibility::meta::{bricks::Bricks, fan::back::Back, fine::MEETS, words::Words, Meta};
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
    fn fan<M: Meta + 'static>(name: &'static str, tiers: Option<f32>, walks: Option<(usize, usize, bool)>) -> Make {
        Box::new(move || Box::new(Fanned::<M>::new(name, walks.map_or_else(|| arg("lines").map_or(512, |l| l.parse().expect("lines=count")), |w| w.1), tiers, walks.map(|w| (w.0, w.2)))))
    }
    fn back(name: &'static str, form: Back) -> Make {
        Box::new(move || {
            let mut m = Fanned::<Words>::new(name, 0, None, None);
            m.back = Some(form);
            Box::new(m)
        })
    }
    fn swift(name: &'static str, aimed: usize, form: Back) -> Make {
        Box::new(move || {
            let mut m = Fanned::<Words>::new(name, aimed, None, None);
            m.swift = true;
            m.back = Some(form);
            Box::new(m)
        })
    }
    vec![
        Box::new(|| Box::<method::Lines>::default()),
        fan::<Words>("words", None, None),
        fan::<Words>("cube 64", None, Some((64, 0, false))),
        fan::<Words>("cube 32, face aim", None, Some((32, 64, true))),
        fan::<Words>("cube 64, face aim", None, Some((64, 64, true))),
        back("back nearest", Back::Nearest),
        back("back any", Back::Any),
        back("back turns", Back::Turns),
        swift("swift turns", 0, Back::Turns),
        swift("swift aimed", 64, Back::Turns),
        swift("swift nearest", 0, Back::Nearest),
        fan::<Bricks<10>>("tiers", Some(MEETS), None),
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
