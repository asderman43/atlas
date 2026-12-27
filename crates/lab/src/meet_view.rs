//! Which biomes meet: by the rules and in the world, as two tables, and the places where a pair
//! does, one after another.

use atlas_world::generator::WorldGen;
use bevy_math::Vec2;
use eframe::egui::{self, vec2, Align2, Color32, FontId, Rect, RichText, Sense, Stroke, StrokeKind, Ui};

use crate::{
    census::{across, Census},
    kinds::{Kind, KINDS},
    paint::rgb,
    rules::{Rules, Touch},
};

/// How far a cut over a border goes to each side.
const BESIDE: f32 = 500.0;

pub struct Meetings {
    pub pair: (Kind, Kind),
    /// Which of its places is looked at.
    pub place: Option<usize>,
}

/// Where to look: the map's middle and the cut's line.
pub struct Go {
    pub centre: Vec2,
    pub line: [Vec2; 2],
}

impl Meetings {
    /// The places of the pair chosen.
    pub fn places<'a>(&self, census: Option<&'a Census>) -> &'a [Vec2] {
        census.map_or(&[], |c| &c.border(self.pair.0, self.pair.1).places)
    }

    /// The place looked at, the `i`th.
    pub fn go(&mut self, gen: &WorldGen, census: &Census, i: usize) -> Option<Go> {
        let centre = *self.places(Some(census)).get(i)?;
        self.place = Some(i);
        let way = across(gen, centre, self.pair.0, self.pair.1) * BESIDE;
        Some(Go { centre, line: [centre - way, centre + way] })
    }

    pub fn ui(&mut self, ui: &mut Ui, gen: &WorldGen, rules: Option<&Rules>, census: Option<&Census>) -> Option<Go> {
        let mut go = None;
        ui.label(RichText::new("Can they meet?").strong());
        ui.label(RichText::new("By the rules alone: biomes whose ranges of heat and moisture touch.").weak().small());
        let chosen = self.table(ui, "rules", |a, b| {
            let touch = rules.map_or(Touch::Never, |r| r.touch[a as usize][b as usize]);
            match touch {
                Touch::Never => (0.0, String::new(), "never: other climates lie between them".into()),
                Touch::Corner => (0.12, "·".into(), "at a point here and there: their ranges share a corner only".into()),
                Touch::Edge(l) => (0.35 + 0.65 * (l * 2.0).min(1.0), "yes".into(), format!("yes: their ranges share an edge, {l:.2} long in the square of heat and moisture")),
            }
        });
        let mut picked = chosen;
        ui.add_space(6.0);
        ui.label(RichText::new("Do they meet?").strong());
        let side = census.map_or(0.0, |c| c.side / 1000.0);
        ui.label(RichText::new(format!("Share of all borders in {side:.0} × {side:.0} km round the start, in percent.")).weak().small());
        let all = census.map_or(1.0, |c| c.length().max(1.0));
        let most = census.map_or(1.0, |c| c.borders.iter().flatten().map(|b| b.length).fold(1.0, f32::max));
        let chosen = self.table(ui, "world", |a, b| {
            let length = census.map_or(0.0, |c| c.border(a, b).length);
            if length == 0.0 {
                return (0.0, String::new(), "not found here".into());
            }
            let share = length / all * 100.0;
            (0.15 + 0.85 * (length / most).sqrt(), if share < 0.1 { "<.1".into() } else { format!("{share:.1}") }, format!("{:.1} km of border, {share:.2}% of all", length / 1000.0))
        });
        picked = picked.or(chosen);
        if let (Some(pair), Some(census)) = (picked, census) {
            (self.pair, self.place) = (pair, None);
            go = self.go(gen, census, 0);
        }
        ui.separator();
        let (a, b) = self.pair;
        ui.horizontal(|ui| {
            for (i, kind) in [a, b].into_iter().enumerate() {
                if i > 0 {
                    ui.label("and");
                }
                swatch(ui, kind.colour());
                ui.label(RichText::new(kind.name()).strong()).on_hover_text(kind.about());
            }
        });
        let places = self.places(census).len();
        if places == 0 {
            ui.label("No place in the area sampled. A larger area, or another seed, may have one.");
            return go;
        }
        ui.horizontal(|ui| {
            let at = self.place.unwrap_or(0);
            let mut to = None;
            if ui.button("◀").clicked() {
                to = Some((at + places - 1) % places);
            }
            ui.label(format!("place {} of {places}", at + 1));
            if ui.button("▶").clicked() {
                to = Some((at + 1) % places);
            }
            if ui.button("Go there").clicked() {
                to = Some(at);
            }
            if let (Some(i), Some(census)) = (to, census) {
                go = self.go(gen, census, i);
            }
        });
        ui.label(RichText::new("The nearest to the start first. The cut goes straight over the border, the first biome on its left.").weak().small());
        go
    }

    /// A table of all pairs, `cell` saying how strong a colour, what is written, and what is told.
    /// The pair clicked.
    fn table(&self, ui: &mut Ui, id: &str, cell: impl Fn(Kind, Kind) -> (f32, String, String)) -> Option<(Kind, Kind)> {
        const NAMES: f32 = 66.0;
        let wide = ((ui.available_width() - NAMES) / KINDS as f32).clamp(24.0, 46.0);
        let size = vec2(wide, 20.0);
        let (all, _) = ui.allocate_exact_size(vec2(NAMES + wide * KINDS as f32, size.y * (KINDS + 1) as f32), Sense::hover());
        let (painter, text) = (ui.painter().clone(), ui.visuals().text_color());
        let mut picked = None;
        for (i, a) in Kind::ALL.into_iter().enumerate() {
            let head = all.min + vec2(NAMES + wide * i as f32, 0.0);
            painter.text(head + size * 0.5, Align2::CENTER_CENTER, &a.name()[..4], FontId::proportional(10.0), text);
            let y = size.y * (i + 1) as f32;
            painter.rect_filled(Rect::from_min_size(all.min + vec2(0.0, y + 5.0), vec2(10.0, 10.0)), 2.0, rgb(a.colour()));
            painter.text(all.min + vec2(14.0, y + size.y * 0.5), Align2::LEFT_CENTER, a.name(), FontId::proportional(11.0), text);
            for (j, b) in Kind::ALL.into_iter().enumerate() {
                let rect = Rect::from_min_size(all.min + vec2(NAMES + wide * j as f32, y), size).shrink(1.0);
                if i == j {
                    painter.rect_filled(rect, 2.0, Color32::from_gray(60));
                    continue;
                }
                let (strong, says, tells) = cell(a, b);
                let dark = Color32::from_gray(36);
                painter.rect_filled(rect, 2.0, dark.lerp_to_gamma(Color32::from_rgb(70, 170, 150), strong));
                painter.text(rect.center(), Align2::CENTER_CENTER, says, FontId::proportional(10.0), Color32::WHITE);
                let response = ui.interact(rect, ui.id().with((id, i, j)), Sense::click()).on_hover_text(format!("{} and {}: {tells}", a.name(), b.name()));
                if response.hovered() || self.pair == (a, b) || self.pair == (b, a) {
                    painter.rect_stroke(rect, 2.0, Stroke::new(1.5_f32, Color32::from_rgb(255, 60, 160)), StrokeKind::Inside);
                }
                if response.clicked() {
                    picked = Some((a, b));
                }
            }
        }
        picked
    }
}

pub fn swatch(ui: &mut Ui, colour: [u8; 3]) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
    ui.painter().rect(rect, 2.0, rgb(colour), Stroke::new(1.0_f32, Color32::from_gray(90)), StrokeKind::Inside);
    response
}
