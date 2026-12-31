//! The world lab: a window for making and checking worlds and biomes
//! (`docs/plans/world-lab.md`). It runs the game's own generator, and is no part of the game.
//!
//! ```text
//! cargo run --release -p atlas-lab                    the game's settings
//! cargo run --release -p atlas-lab -- FILE            another file
//! ```

mod app;
mod census;
mod climate_view;
mod controls;
mod curve;
mod curve_view;
mod cut;
mod cut_view;
mod doc;
mod kinds;
mod layers_view;
mod map;
mod map_pictures;
mod map_view;
mod materials_view;
mod meet_view;
mod paint;
mod presets;
mod rules;
mod shot;
mod textures;
#[cfg(test)]
mod window_tests;
mod work;

use eframe::egui;

struct Window {
    lab: app::Lab,
    shot: shot::Shot,
}

impl eframe::App for Window {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        self.lab.ui(ctx);
        self.shot.after(ctx, &mut self.lab);
    }
}

fn main() -> eframe::Result {
    if std::env::args().any(|a| a == "--help" || a == "-h") {
        println!("{}", shot::HELP);
        return Ok(());
    }
    let shot = match shot::Shot::parse(std::env::args().skip(1)) {
        Ok(shot) => shot,
        Err(e) => {
            eprintln!("{e}\n\n{}", shot::HELP);
            std::process::exit(2);
        }
    };
    let options = eframe::NativeOptions { viewport: egui::ViewportBuilder::default().with_title("atlas world lab").with_app_id("atlas-lab").with_inner_size(shot.size), ..Default::default() };
    eframe::run_native(
        "atlas-lab",
        options,
        Box::new(move |c| {
            app::dress(&c.egui_ctx);
            let assets = app::assets();
            let file = shot.file.clone().unwrap_or_else(|| assets.join("world/generation.yaml"));
            let mut lab = app::Lab::new(&c.egui_ctx, &file, &assets.join("textures/terrain/materials.yaml"));
            shot.before(&mut lab);
            Ok(Box::new(Window { lab, shot }))
        }),
    )
}
