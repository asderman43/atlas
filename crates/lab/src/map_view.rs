//! The map on screen: moved, zoomed, and a line drawn on it for the cut.

use atlas_world::generator::WorldGen;
use bevy_math::Vec2;
use eframe::egui::{self, pos2, vec2, Align2, Color32, FontId, PointerButton, Pos2, Rect, Sense, Stroke, TextureHandle, TextureOptions, Ui};

use crate::{
    map::{self, Cell, MapAsk, MapCells},
    paint::{paint, Style},
    work::Worker,
};

/// Units a point of the screen, at the least and the most.
const SCALES: (f32, f32) = (0.05, 250.0);

/// A picture made and what it was painted by.
struct Shown {
    cells: MapCells,
    style: Style,
    texture: TextureHandle,
}

pub struct MapView {
    pub centre: Vec2,
    /// Units a point.
    pub scale: f32,
    /// A line drawn for the cut; else that goes through the middle, from side to side.
    pub line: Option<[Vec2; 2]>,
    worker: Worker<MapAsk, MapCells>,
    asked: Option<(u64, Vec2, f32, [usize; 2])>,
    /// The newest picture, whichever it is, and the newest that is fine.
    coarse: Option<Shown>,
    fine: Option<Shown>,
    drawing: Option<Vec2>,
    rect: Rect,
}

/// What is drawn over the map.
pub struct Marks<'a> {
    pub places: &'a [Vec2],
    /// The one among them that is looked at.
    pub chosen: Option<Vec2>,
    /// The place under the pointer in the cut.
    pub cut: Option<Vec2>,
}

impl MapView {
    pub fn new(ctx: &egui::Context) -> MapView {
        let ctx = ctx.clone();
        MapView {
            centre: Vec2::splat(122.0),
            scale: 10.0,
            line: None,
            worker: Worker::new(move || ctx.request_repaint(), map::make),
            asked: None,
            coarse: None,
            fine: None,
            drawing: None,
            rect: Rect::NOTHING,
        }
    }

    pub fn busy(&self) -> bool {
        self.worker.busy()
    }

    /// The least corner and the size of what the map shows, once it has been drawn.
    pub fn area(&self) -> Option<[Vec2; 2]> {
        let size = Vec2::new(self.rect.width(), self.rect.height()) * self.scale;
        self.rect.is_positive().then(|| [self.centre - size * 0.5, size])
    }

    /// The line the cut is made along.
    pub fn cut_line(&self) -> [Vec2; 2] {
        self.line.unwrap_or_else(|| {
            let half = Vec2::X * self.rect.width().max(100.0) * 0.5 * self.scale;
            [self.centre - half, self.centre + half]
        })
    }

    fn to_screen(&self, p: Vec2) -> Pos2 {
        let d = (p - self.centre) / self.scale;
        self.rect.center() + vec2(d.x, d.y)
    }

    fn to_world(&self, p: Pos2) -> Vec2 {
        let d = p - self.rect.center();
        self.centre + Vec2::new(d.x, d.y) * self.scale
    }

    /// Draws the map in what room there is; the place under the pointer and what is there.
    pub fn ui(&mut self, ui: &mut Ui, gen: &WorldGen, version: u64, style: &Style, marks: &Marks) -> Option<(Vec2, Cell)> {
        let response = ui.allocate_rect(ui.available_rect_before_wrap(), Sense::click_and_drag());
        self.rect = response.rect;
        self.moved(ui, &response);
        self.ask(gen, version);
        let painter = ui.painter_at(self.rect);
        painter.rect_filled(self.rect, 0.0, Color32::from_gray(24));
        self.pictures(ui, &painter, version, style);

        // The start, as large as its valley.
        let start = gen.window_centre();
        painter.circle_stroke(self.to_screen(start), (110.0 / self.scale).max(4.0), Stroke::new(1.5_f32, Color32::WHITE));
        if self.scale < 40.0 {
            painter.text(self.to_screen(start) + vec2(6.0, -6.0), Align2::LEFT_BOTTOM, "start", FontId::proportional(11.0), Color32::WHITE);
        }
        for p in marks.places {
            painter.circle(self.to_screen(*p), 2.5, Color32::WHITE, Stroke::new(1.0_f32, Color32::BLACK));
        }
        if let Some(p) = marks.chosen {
            painter.circle_stroke(self.to_screen(p), 9.0, Stroke::new(2.0_f32, Color32::from_rgb(255, 60, 160)));
        }
        let [a, b] = self.cut_line().map(|p| self.to_screen(p));
        painter.line_segment([a, b], Stroke::new(3.0_f32, Color32::from_black_alpha(120)));
        painter.line_segment([a, b], Stroke::new(1.2_f32, Color32::from_rgb(255, 90, 90)));
        if let Some(p) = marks.cut {
            painter.circle(self.to_screen(p), 4.0, Color32::from_rgb(255, 90, 90), Stroke::new(1.0_f32, Color32::WHITE));
        }
        self.scale_bar(&painter);
        if self.busy() {
            painter.text(self.rect.right_top() + vec2(-8.0, 8.0), Align2::RIGHT_TOP, "…", FontId::proportional(20.0), Color32::WHITE);
        }
        let p = self.to_world(response.hover_pos()?);
        // (Worked out for the place itself: the picture may be of another moment.)
        map::cells(gen, &[p]).pop().map(|c| (p, c))
    }

    /// Drag to move, wheel to zoom, drag with the right button for a cut, double click for none.
    fn moved(&mut self, ui: &Ui, response: &egui::Response) {
        if response.dragged_by(PointerButton::Primary) || response.dragged_by(PointerButton::Middle) {
            let d = response.drag_delta();
            self.centre -= Vec2::new(d.x, d.y) * self.scale;
        }
        if let Some(pointer) = response.hover_pos() {
            let turned = ui.input(|i| i.smooth_scroll_delta.y * 0.004 + i.zoom_delta().ln());
            if turned != 0.0 {
                let under = self.to_world(pointer);
                self.scale = (self.scale * (-turned).exp()).clamp(SCALES.0, SCALES.1);
                self.centre += under - self.to_world(pointer);
            }
        }
        if let Some(pointer) = response.interact_pointer_pos().map(|p| self.to_world(p)) {
            if response.drag_started_by(PointerButton::Secondary) {
                // (Where it was pressed: a drag is one only after a few points.)
                self.drawing = ui.input(|i| i.pointer.press_origin()).map(|p| self.to_world(p));
            }
            if let Some(from) = self.drawing.filter(|f| f.distance(pointer) > 4.0 * self.scale) {
                self.line = Some([from, pointer]);
            }
        }
        if response.drag_stopped() {
            self.drawing = None;
        }
        if response.double_clicked() {
            self.line = None;
        }
    }

    fn ask(&mut self, gen: &WorldGen, version: u64) {
        let n = [self.rect.width(), self.rect.height()].map(|v| v.ceil().max(0.0) as usize + 1);
        // On whole cells of the world, or the picture would tremble as it moves.
        let corner = ((self.centre - Vec2::new(self.rect.width(), self.rect.height()) * 0.5 * self.scale) / self.scale).floor() * self.scale;
        let asked = (version, corner, self.scale, n);
        if self.rect.is_positive() && self.asked != Some(asked) {
            self.asked = Some(asked);
            self.worker.ask(MapAsk { gen: gen.clone(), version, corner, size: self.scale, n });
        }
    }

    fn pictures(&mut self, ui: &Ui, painter: &egui::Painter, version: u64, style: &Style) {
        for cells in self.worker.answers() {
            let slot = if cells.fine { &mut self.fine } else { &mut self.coarse };
            let image = image(&cells, style);
            // (Its texture is written over, not made anew each time.)
            let texture = match slot.take() {
                Some(mut old) => {
                    old.texture.set(image, TextureOptions::NEAREST);
                    old.texture
                }
                None => ui.ctx().load_texture("map", image, TextureOptions::NEAREST),
            };
            *slot = Some(Shown { cells, style: *style, texture });
        }
        // The fine one on top while it is of this world, though the view has moved since.
        let current = |s: &Option<Shown>| s.as_ref().is_some_and(|s| s.cells.version == version);
        let fine_on_top = current(&self.fine);
        let rects = [&self.coarse, &self.fine].map(|s| s.as_ref().map(|s| self.place(&s.cells)));
        let mut both = [(&mut self.coarse, rects[0]), (&mut self.fine, rects[1])];
        if !fine_on_top {
            both.reverse();
        }
        for (shown, rect) in both {
            if let (Some(shown), Some(rect)) = (shown, rect) {
                if shown.style != *style {
                    shown.texture.set(image(&shown.cells, style), TextureOptions::NEAREST);
                    shown.style = *style;
                }
                painter.image(shown.texture.id(), rect, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
            }
        }
    }

    /// Where a picture lies on the screen.
    fn place(&self, cells: &MapCells) -> Rect {
        let size = Vec2::new(cells.n[0] as f32, cells.n[1] as f32) * cells.size;
        Rect::from_min_max(self.to_screen(cells.corner), self.to_screen(cells.corner + size))
    }

    fn scale_bar(&self, painter: &egui::Painter) {
        let most = 160.0 * self.scale;
        let ten = 10f32.powf(most.log10().floor());
        let units = [5.0, 2.0, 1.0].map(|t| t * ten).into_iter().find(|u| *u <= most).unwrap_or(ten);
        let (at, wide) = (self.rect.left_bottom() + vec2(12.0, -12.0), units / self.scale);
        painter.rect_filled(Rect::from_min_max(at + vec2(-6.0, -20.0), at + vec2(wide + 6.0, 6.0)), 3.0, Color32::from_black_alpha(140));
        painter.line_segment([at, at + vec2(wide, 0.0)], Stroke::new(3.0_f32, Color32::WHITE));
        let text = if units >= 1000.0 { format!("{} km", units / 1000.0) } else { format!("{units} units") };
        painter.text(at + vec2(0.0, -4.0), Align2::LEFT_BOTTOM, text, FontId::proportional(11.0), Color32::WHITE);
    }
}

fn image(cells: &MapCells, style: &Style) -> egui::ColorImage {
    egui::ColorImage::new(cells.n, paint(cells, style))
}
