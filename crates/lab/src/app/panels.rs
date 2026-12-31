//! The pages at the right, the cut below, and the map with what stands over it.

use bevy_math::Vec2;
use eframe::egui::{self, Color32, RichText, Ui};

use super::{Lab, Page};
use crate::{
    cut_view::shares,
    kinds::Kind,
    map::Cell,
    map_view::Marks,
    meet_view::{swatch, Go},
    paint::{Shows, Style},
    textures::name,
};

impl Lab {
    pub(super) fn pages(&mut self, ui: &mut Ui) -> Option<Go> {
        ui.horizontal(|ui| Page::ALL.into_iter().for_each(|p| _ = ui.selectable_value(&mut self.page, p, format!("{p:?}"))));
        ui.horizontal(|ui| {
            ui.label(RichText::new("Counted round the start:").weak().small());
            egui::ComboBox::from_id_salt("side").selected_text(format!("{:.0} km", self.side / 1000.0)).width(70.0).show_ui(ui, |ui| {
                for side in [10_000.0, 20_000.0, 40_000.0, 80_000.0, 160_000.0] {
                    ui.selectable_value(&mut self.side, side, format!("{:.0} km", side / 1000.0));
                }
            });
            if self.counted != Some((self.version, self.side)) || self.census_worker.busy() {
                ui.spinner();
            }
        });
        ui.separator();
        let mut go = None;
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| match self.page {
            Page::Meetings => go = self.meetings.ui(ui, &self.gen, self.rules.as_ref(), self.census.as_ref()),
            Page::Climate => {
                let here = self.on_map.map(|(_, c)| c.climate);
                let place = self.climate.ui(ui, &self.gen, &mut self.world.value, &self.world.saved, self.rules.as_ref(), self.census.as_ref(), here);
                go = place.map(|p| Go { centre: p, line: [p - Vec2::X * 500.0, p + Vec2::X * 500.0] });
            }
            Page::Materials => self.material_page(ui),
        });
        go
    }

    fn material_page(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.label(RichText::new("materials.yaml").strong());
            let changed = self.looks.changed();
            if ui.add_enabled(changed, egui::Button::new("Save")).on_hover_text(self.looks.path.display().to_string()).clicked() {
                let path = self.looks.path.clone();
                self.looks.save(&path);
            }
            if ui.add_enabled(changed || self.looks.clash, egui::Button::new("Undo all")).on_hover_text("Back to what the file says").clicked() {
                self.looks.reload();
            }
            if changed {
                ui.colored_label(Color32::from_rgb(240, 180, 70), "not saved");
            }
        });
        if self.looks.clash {
            ui.colored_label(Color32::from_rgb(240, 120, 80), "The file was changed on disk: Undo all takes its values, Save writes over it.");
        }
        self.looks.said.iter().for_each(|s| _ = ui.label(RichText::new(s).small()));
        let palette = self.textures.palette(&self.looks.value);
        self.materials.ui(ui, &mut self.looks.value, &mut self.world.value, &self.world.saved, &self.textures, &palette, self.census.as_ref());
    }

    pub(super) fn section(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Cut").strong());
            ui.add_enabled(!self.cut.true_scale, egui::Checkbox::new(&mut self.cut.deep, "down to the caves"));
            ui.checkbox(&mut self.cut.true_scale, "true scale").on_hover_text("A unit up as long as one across");
            if self.map.line.is_some() && ui.button("Along the map's middle").on_hover_text("Instead of the line drawn").clicked() {
                self.map.line = None;
            }
            ui.label(RichText::new("Drag with the right button on the map for another line.").weak().small());
            if self.cut.busy() {
                ui.spinner();
            }
        });
        let palette = self.textures.palette(&self.looks.value);
        let note = self.note();
        let view = &self.views[self.showing];
        self.on_cut = self.cut.ui(ui, self.showing, &view.gen, view.version, self.map.cut_line(), &palette, note.as_deref());
    }

    pub(super) fn middle(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            for shows in Shows::ALL {
                ui.selectable_value(&mut self.shows, shows, shows.name());
            }
            ui.separator();
            ui.checkbox(&mut self.shade, "shade");
            ui.add_enabled(self.shows == Shows::Biomes, egui::Checkbox::new(&mut self.soft, "blend")).on_hover_text("Colours run into each other as the biomes do");
            if ui.button("To the start").clicked() {
                (self.map.centre, self.map.line) = (self.gen.window_centre(), None);
            }
        });
        self.legend(ui);
        let tell = self.on_map.map_or("Drag to move, wheel to zoom. The pointer tells what is there.".to_string(), |(p, c)| {
            let Cell { height, slope, top, climate, trees, .. } = c;
            format!("{:.0}, {:.0}   {height:.0} up, slope {slope:.2}, {}   heat {:.2}, moisture {:.2}   trees {:.0}%   {}", p.x, p.y, name(top), climate.heat, climate.moist, trees * 100.0, shares(&c))
        });
        ui.label(RichText::new(tell).small());
        let palette = self.textures.palette(&self.looks.value);
        let style = Style { shows: self.shows, shade: self.shade, soft: self.soft, palette };
        let on = self.page == Page::Meetings;
        let places = if on { self.meetings.places(self.census.as_ref()) } else { &[] };
        let note = self.note();
        let marks = Marks { places, chosen: self.meetings.place.and_then(|i| places.get(i).copied()), cut: self.on_cut, note: note.as_deref() };
        let view = &self.views[self.showing];
        self.on_map = self.map.ui(ui, self.showing, &view.gen, view.version, &style, &marks);
    }

    fn legend(&self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            let mut entry = |colour, text: String| {
                swatch(ui, colour);
                ui.label(RichText::new(text).small());
            };
            match self.shows {
                Shows::Biomes => Kind::ALL.iter().for_each(|k| entry(k.colour(), k.name().into())),
                Shows::Materials => {
                    let palette = self.textures.palette(&self.looks.value);
                    use atlas_voxel::Material::*;
                    [Grass, Dirt, Sand, Stone, Snow].into_iter().for_each(|m| entry(palette.of(m), name(m).into()));
                }
                shows => shows.ramp().into_iter().flatten().for_each(|(v, c)| entry(*c, v.to_string())),
            }
        });
    }
}
