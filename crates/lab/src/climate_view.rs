//! The square of heat and moisture: each biome's region, and where the world's places fall in it.

use atlas_world::generator::{Climate, Params, WorldGen};
use bevy_math::Vec2;
use eframe::egui::{self, pos2, vec2, Align2, Color32, ColorImage, FontId, Rect, RichText, Sense, Stroke, StrokeKind, TextureHandle, TextureOptions, Ui};

use crate::{
    census::{climate_cell, Census, CLIMATES},
    controls,
    kinds::{Kind, KINDS},
    meet_view::swatch,
    paint::rgb,
    rules::{Rules, SIDE},
};

pub struct ClimateView {
    /// Show the world's places on it.
    pub places: bool,
    texture: Option<TextureHandle>,
}

/// The settings that move the regions.
const RULES: [&str; 12] = [
    "biomes.heat", "biomes.moisture", "biomes.contrast", "biomes.desert_heat", "biomes.desert_moisture", "biomes.savanna_heat", "biomes.tundra_heat", "biomes.lush_moisture", "biomes.plains_moisture", "biomes.autumn_heat", "biomes.heat_size", "biomes.moisture_size",
];

impl ClimateView {
    pub fn new() -> ClimateView {
        ClimateView { places: true, texture: None }
    }

    /// Something it is painted from has changed.
    pub fn stale(&mut self) {
        self.texture = None;
    }

    /// The place to look at, if a climate was clicked. `here`: the climate under the pointer on
    /// the map.
    #[allow(clippy::too_many_arguments)]
    pub fn ui(&mut self, ui: &mut Ui, gen: &WorldGen, params: &mut Params, saved: &Params, rules: Option<&Rules>, census: Option<&Census>, here: Option<Climate>) -> Option<Vec2> {
        let mut go = None;
        ui.horizontal(|ui| {
            ui.label(RichText::new("Heat and moisture").strong());
            if ui.checkbox(&mut self.places, "places").on_hover_text("Darker where more of the world has that climate").changed() {
                self.stale();
            }
        });
        let Some(rules) = rules else { return None };
        let side = (ui.available_width() - 22.0).clamp(120.0, 340.0);
        let (all, _) = ui.allocate_exact_size(vec2(side + 20.0, side + 18.0), Sense::hover());
        let rect = Rect::from_min_size(all.min + vec2(18.0, 0.0), vec2(side, side));
        let texture = self.texture.get_or_insert_with(|| ui.ctx().load_texture("climate", image(rules, census.filter(|_| self.places)), TextureOptions::LINEAR));
        let painter = ui.painter().clone();
        painter.image(texture.id(), rect, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        painter.rect_stroke(rect, 0.0, Stroke::new(1.0_f32, Color32::GRAY), StrokeKind::Outside);
        let at = |heat: f32, moist: f32| pos2(rect.left() + heat * side, rect.bottom() - moist * side);
        for (kind, (heat, moist)) in Kind::ALL.into_iter().zip(middles(rules)).filter(|(k, _)| rules.shares[*k as usize] > 0.01) {
            let galley = painter.layout_no_wrap(kind.name().into(), FontId::proportional(12.0), Color32::WHITE);
            let place = Rect::from_center_size(at(heat, moist), galley.size() + vec2(8.0, 2.0));
            painter.rect_filled(place, 4.0, Color32::from_black_alpha(150));
            painter.galley(place.min + vec2(4.0, 1.0), galley, Color32::WHITE);
        }
        let grey = ui.visuals().text_color();
        painter.text(rect.center_bottom() + vec2(0.0, 3.0), Align2::CENTER_TOP, "cold     heat     hot", FontId::proportional(11.0), grey);
        let turned = painter.layout_no_wrap("dry     moisture     wet".into(), FontId::proportional(11.0), grey);
        let start = pos2(all.left(), rect.center().y + turned.size().x * 0.5);
        painter.add(egui::epaint::TextShape::new(start, turned, grey).with_angle(-std::f32::consts::FRAC_PI_2));
        if let Some(c) = here {
            painter.circle(at(c.heat, c.moist), 4.5, Color32::from_rgb(255, 60, 160), Stroke::new(1.5_f32, Color32::WHITE));
        }
        let response = ui.interact(rect, ui.id().with("climate"), Sense::click());
        if let Some(p) = response.hover_pos() {
            let c = Climate { heat: (p.x - rect.left()) / side, moist: (rect.bottom() - p.y) / side };
            let cell = climate_cell(c.heat) + CLIMATES * climate_cell(c.moist);
            let there = census.filter(|c| c.climates[cell] > 0);
            let tell = if there.is_some() { "click to go to such a place" } else { "no place sampled has this" };
            let kind = Kind::of(&gen.biome(c));
            if response.on_hover_text_at_pointer(format!("{}: heat {:.2}, moisture {:.2}\n{tell}", kind.name(), c.heat, c.moist)).clicked() {
                go = there.map(|c| c.example[cell]);
            }
        }
        ui.add_space(4.0);
        egui::Grid::new("shares").num_columns(4).spacing([10.0, 2.0]).show(ui, |ui| {
            for title in ["", "", "of the square", "of the world"] {
                ui.label(RichText::new(title).weak().small());
            }
            ui.end_row();
            for kind in Kind::ALL {
                swatch(ui, kind.colour());
                ui.label(kind.name()).on_hover_text(kind.about());
                ui.label(format!("{:.1}%", rules.shares[kind as usize] * 100.0));
                ui.label(census.map_or(String::new(), |c| format!("{:.1}%", c.kinds[kind as usize] * 100.0)));
                ui.end_row();
            }
        });
        ui.separator();
        controls::some(ui, &RULES, params, saved);
        go
    }
}

/// The middle of each biome's region, heat and moisture.
fn middles(rules: &Rules) -> [(f32, f32); KINDS] {
    let mut sums = [(0.0, 0.0, 0.0f32); KINDS];
    for (i, kind) in rules.kinds.iter().enumerate() {
        let (sum, at) = (&mut sums[*kind as usize], |i: usize| i as f32 / SIDE as f32);
        *sum = (sum.0 + at(i % SIDE), sum.1 + at(i / SIDE), sum.2 + 1.0);
    }
    sums.map(|(heat, moist, n)| (heat / n.max(1.0), moist / n.max(1.0)))
}

fn image(rules: &Rules, census: Option<&Census>) -> ColorImage {
    let most = census.map_or(1, |c| c.climates.iter().copied().max().unwrap_or(1)).max(1) as f32;
    let mut out = Vec::with_capacity(SIDE * SIDE);
    // (The picture's first row is its top: the wettest.)
    for moist in (0..SIDE).rev() {
        for heat in 0..SIDE {
            let v = [heat, moist].map(|i| (i as f32 + 0.5) / SIDE as f32);
            let had = (rules.heat[0]..=rules.heat[1]).contains(&v[0]) && (rules.moist[0]..=rules.moist[1]).contains(&v[1]);
            let many = census.map_or(0.0, |c| (c.climates[climate_cell(v[0]) + CLIMATES * climate_cell(v[1])] as f32 / most).sqrt());
            let by = if had { 1.0 - 0.75 * many } else { 0.25 };
            out.push(rgb(rules.kinds[heat + SIDE * moist].colour().map(|c| (c as f32 * by) as u8)));
        }
    }
    ColorImage::new([SIDE, SIDE], out)
}
