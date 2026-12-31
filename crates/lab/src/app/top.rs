//! The bar at the top: the seed, the file and the game's command.

use std::path::PathBuf;

use atlas_world::generator::Params;
use eframe::egui::{self, Color32, DragValue, RichText, Ui};

use super::{short, Lab};

impl Lab {
    /// The seed, and the file.
    pub(super) fn top(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Seed").strong());
            let seed = &mut self.world.value.world.seed;
            ui.add(DragValue::new(seed).range(0..=4_000_000_000u32).speed(0.05)).on_hover_text("Click to type one, drag for the next");
            if ui.button("🎲 Random").clicked() {
                let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |t| t.as_nanos() as u32);
                *seed = atlas_world::noise::hash(now ^ *seed) % 1_000_000;
            }
            ui.separator();
            let changed = self.world.changed();
            ui.add(egui::TextEdit::singleline(&mut self.file).desired_width(330.0)).on_hover_text("The settings' file. Another name here: Open it, or Save there");
            let path = PathBuf::from(self.file.trim());
            let same = self.file.trim() == short(&self.world.path);
            if ui.button("Open").on_hover_text("Read this file; changes that aren't saved are lost").clicked() {
                self.world.load(&path);
            }
            if ui.add_enabled(changed || !same, egui::Button::new(if same { "Save" } else { "Save as" })).clicked() {
                if same || !path.exists() || self.over {
                    self.world.save(&path);
                    self.over = false;
                } else {
                    self.over = true;
                    self.world.said = vec![format!("{} is there already: Save as again to write over it", path.display())];
                }
            }
            if ui.add_enabled(changed, egui::Button::new("Undo all")).on_hover_text("Back to the values in the file").clicked() {
                self.world.value = self.world.saved.clone();
            }
            ui.toggle_value(&mut self.before, "Before (B)").on_hover_text("Map and cut of the values in the file, at the same place; or hold B");
            if ui.button("All defaults").on_hover_text("The game's built-in values; the file is left as it is").clicked() {
                self.world.value = Params::default();
            }
            if changed {
                ui.colored_label(Color32::from_rgb(240, 180, 70), "not saved");
            }
            ui.separator();
            if ui.button("Copy game command").on_hover_text("For a terminal: opens the game at the middle of the map, in a new world of this file. Save first").clicked() {
                ui.ctx().copy_text(self.command());
            }
        });
        if self.world.clash {
            ui.horizontal(|ui| {
                ui.colored_label(Color32::from_rgb(240, 120, 80), "The file was changed on disk, and there are changes here that aren't saved.");
                if ui.button("Take the file's").clicked() {
                    self.world.reload();
                }
                if ui.button("Keep mine").clicked() {
                    self.world.clash = false;
                }
            });
        }
        for said in &self.world.said {
            ui.label(RichText::new(said).small());
        }
    }

    /// What shows the middle of the map in the game.
    fn command(&self) -> String {
        let p = self.map.centre;
        let h = self.gen.shape(p.x, p.y).height;
        let file = short(&self.world.path);
        format!("cargo run --release -- --fresh --generation \"{file}\" --view \"{:.0},{:.0},{:.0},{:.0},{:.0},{:.0}\"", p.x - 60.0, h + 45.0, p.y - 60.0, p.x, h, p.y)
    }
}
