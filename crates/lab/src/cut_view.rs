//! The cut on screen: the section, and under it how much of each biome is there and how many
//! trees, so that a border can be judged along the way over it.

use atlas_voxel::Material;
use atlas_world::generator::WorldGen;
use bevy_math::Vec2;
use eframe::egui::{self, pos2, vec2, Align2, Color32, ColorImage, FontId, Rect, Sense, Stroke, TextureHandle, TextureOptions, Ui};

use crate::{
    cut::{self, Cut, CutAsk},
    kinds::Kind,
    map::Cell,
    paint::rgb,
    textures::{name, Palette},
    work::Worker,
};

/// Heights of the strips under the section: biomes, then trees.
const STRIPS: [f32; 2] = [26.0, 26.0];
const LEFT: f32 = 44.0;

pub struct CutView {
    pub deep: bool,
    worker: Worker<CutAsk, Cut>,
    asked: Option<(u64, [Vec2; 2], usize, usize, bool)>,
    cut: Option<Cut>,
    /// The section and the biomes' strip, and the colours they were painted in.
    textures: Option<([TextureHandle; 2], Palette)>,
}

impl CutView {
    pub fn new(ctx: &egui::Context) -> CutView {
        let ctx = ctx.clone();
        CutView { deep: true, worker: Worker::new(move || ctx.request_repaint(), cut::make), asked: None, cut: None, textures: None }
    }

    pub fn busy(&self) -> bool {
        self.worker.busy()
    }

    /// Draws the cut along `line`; the place under the pointer, for the map.
    pub fn ui(&mut self, ui: &mut Ui, gen: &WorldGen, version: u64, line: [Vec2; 2], palette: &Palette) -> Option<Vec2> {
        let response = ui.allocate_rect(ui.available_rect_before_wrap(), Sense::hover());
        let all = response.rect;
        let rect = Rect::from_min_max(all.min + vec2(LEFT, 4.0), all.max - vec2(4.0, STRIPS[0] + STRIPS[1] + 10.0));
        if rect.width() < 20.0 || rect.height() < 20.0 {
            return None;
        }
        let asked = (version, line, rect.width() as usize, rect.height() as usize, self.deep);
        if self.asked != Some(asked) {
            self.asked = Some(asked);
            self.worker.ask(CutAsk { gen: gen.clone(), from: line[0], to: line[1], across: asked.2, down: asked.3, deep: self.deep });
        }
        if let Some(cut) = self.worker.answers().last() {
            (self.cut, self.textures) = (Some(cut), None);
        }
        let cut = self.cut.as_ref()?;
        if self.textures.as_ref().is_none_or(|(_, p)| p != palette) {
            let [section, biomes] = images(cut, palette);
            let load = |name: &str, image| ui.ctx().load_texture(name, image, TextureOptions::NEAREST);
            self.textures = Some(([load("cut", section), load("cut biomes", biomes)], *palette));
        }
        let ([section, biomes], _) = self.textures.as_ref()?;
        let painter = ui.painter_at(all);
        let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        painter.image(section.id(), rect, whole, Color32::WHITE);
        heights(&painter, rect, cut);
        let strip = Rect::from_min_size(rect.left_bottom() + vec2(0.0, 4.0), vec2(rect.width(), STRIPS[0]));
        painter.image(biomes.id(), strip, whole, Color32::WHITE);
        let trees = Rect::from_min_size(strip.left_bottom() + vec2(0.0, 3.0), vec2(rect.width(), STRIPS[1]));
        bars(&painter, trees, cut);
        for (strip, title) in [(strip, "biomes"), (trees, "trees")] {
            painter.text(strip.left_center() - vec2(5.0, 0.0), Align2::RIGHT_CENTER, title, FontId::proportional(10.0), ui.visuals().text_color());
        }
        let pointer = response.hover_pos().filter(|p| p.x >= rect.left() && p.x < rect.right())?;
        let i = ((pointer.x - rect.left()) / rect.width() * cut.across as f32) as usize;
        painter.vline(pointer.x, rect.top()..=trees.bottom(), Stroke::new(1.0_f32, Color32::from_white_alpha(110)));
        let row = (((pointer.y - rect.top()) / rect.height() * cut.down as f32).max(0.0) as usize).min(cut.down - 1);
        let ground = &cut.ground[i.min(cut.across - 1)];
        let at = if rect.contains(pointer) { format!("{:.0} up: {}\n", cut.height(row), said(cut, i, row, ground)) } else { String::new() };
        let tell = format!("{at}ground at {:.0}, {} on top, slope {:.2}\n{}\ntrees on {:.0}% of places", ground.height, name(ground.top), ground.slope, shares(ground), ground.trees * 100.0);
        response.on_hover_text_at_pointer(tell);
        Some(cut.place(i))
    }
}

fn said(cut: &Cut, i: usize, row: usize, ground: &Cell) -> &'static str {
    match cut.rock[i + cut.across * row] {
        Material::Air if cut.height(row) < ground.height - 1.0 => "cave",
        m => name(m),
    }
}

/// What a place is of, the most first.
pub fn shares(cell: &Cell) -> String {
    let mut shares: Vec<(Kind, f32)> = Kind::ALL.into_iter().zip(Kind::shares(&cell.biome)).filter(|(_, s)| *s >= 0.005).collect();
    shares.sort_by(|a, b| b.1.total_cmp(&a.1));
    shares.iter().map(|(k, s)| format!("{} {:.0}%", k.name(), s * 100.0)).collect::<Vec<_>>().join(", ")
}

/// The section, and the strip of biomes: each column cut up by their shares.
fn images(cut: &Cut, palette: &Palette) -> [ColorImage; 2] {
    let mut section = Vec::with_capacity(cut.rock.len());
    for (i, m) in cut.rock.iter().enumerate() {
        let (x, row) = (i % cut.across, i / cut.across);
        section.push(match m {
            Material::Air if cut.height(row) < cut.ground[x].height - 1.0 => Color32::from_rgb(18, 16, 24),
            Material::Air => Color32::from_rgb(150, 184, 214),
            m => rgb(palette.of(*m)),
        });
    }
    let down = STRIPS[0] as usize;
    let mut strip = vec![Color32::BLACK; cut.across * down];
    for (x, cell) in cut.ground.iter().enumerate() {
        let (shares, mut from) = (Kind::shares(&cell.biome), 0.0);
        for (kind, share) in Kind::ALL.iter().zip(shares) {
            let to = from + share * down as f32;
            (from.round() as usize..(to.round() as usize).min(down)).for_each(|row| strip[x + cut.across * row] = rgb(kind.colour()));
            from = to;
        }
    }
    [ColorImage::new([cut.across, cut.down], section), ColorImage::new([cut.across, down], strip)]
}

/// Lines at round heights, with their numbers.
fn heights(painter: &egui::Painter, rect: Rect, cut: &Cut) {
    let span = cut.high - cut.low;
    let step = [5.0, 10.0, 25.0, 50.0, 100.0, 200.0].into_iter().find(|s| span / s <= rect.height() / 22.0).unwrap_or(400.0);
    let mut y = (cut.low / step).ceil() * step;
    while y <= cut.high {
        let at = rect.bottom() - (y - cut.low) / span * rect.height();
        painter.hline(rect.x_range(), at, Stroke::new(0.5_f32, Color32::from_white_alpha(40)));
        painter.text(pos2(rect.left() - 5.0, at), Align2::RIGHT_CENTER, format!("{y:.0}"), FontId::proportional(10.0), Color32::GRAY);
        y += step;
    }
    let units = cut.from.distance(cut.to);
    let taller = (rect.height() / span) / (rect.width() / units);
    let text = format!("{units:.0} units across, heights drawn ×{taller:.1}");
    let at = rect.right_top() + vec2(-6.0, 5.0);
    painter.text(at + vec2(1.0, 1.0), Align2::RIGHT_TOP, &text, FontId::proportional(11.0), Color32::WHITE);
    painter.text(at, Align2::RIGHT_TOP, text, FontId::proportional(11.0), Color32::from_gray(30));
}

fn bars(painter: &egui::Painter, rect: Rect, cut: &Cut) {
    painter.rect_filled(rect, 0.0, Color32::from_gray(40));
    let wide = rect.width() / cut.across as f32;
    for (i, cell) in cut.ground.iter().enumerate().filter(|(_, c)| c.trees > 0.0) {
        let x = rect.left() + (i as f32 + 0.5) * wide;
        painter.vline(x, rect.bottom() - cell.trees * rect.height()..=rect.bottom(), Stroke::new(wide, Color32::from_rgb(84, 150, 74)));
    }
}
