//! The pictures of one world on the map: asked for as the view moves, and drawn where they lie.

use atlas_world::generator::WorldGen;
use bevy_math::Vec2;
use eframe::egui::{self, pos2, Color32, Rect, TextureHandle, TextureOptions};

use crate::{
    map::{self, MapAsk, MapCells},
    paint::{paint, Style},
    work::Worker,
};

/// A picture made and what it was painted by.
struct Shown {
    cells: MapCells,
    style: Style,
    texture: TextureHandle,
}

/// What to picture: the world's version, the least corner, units a cell and cells.
pub type View = (u64, Vec2, f32, [usize; 2]);

pub struct Pictures {
    worker: Worker<MapAsk, MapCells>,
    asked: Option<View>,
    /// The newest picture, whichever it is, and the newest that is fine.
    coarse: Option<Shown>,
    fine: Option<Shown>,
}

impl Pictures {
    pub fn new(ctx: &egui::Context) -> Pictures {
        let ctx = ctx.clone();
        Pictures { worker: Worker::new(move || ctx.request_repaint(), map::make), asked: None, coarse: None, fine: None }
    }

    pub fn busy(&self) -> bool {
        self.worker.busy()
    }

    /// Asks for `view` of `gen`, unless that is what was asked last.
    pub fn ask(&mut self, gen: &WorldGen, view: View) {
        if self.asked != Some(view) {
            self.asked = Some(view);
            let (version, corner, size, n) = view;
            self.worker.ask(MapAsk { gen: gen.clone(), version, corner, size, n });
        }
    }

    /// Draws what there is of the world `version`, or of the one before it, `place` saying where.
    pub fn draw(&mut self, painter: &egui::Painter, version: u64, style: &Style, place: impl Fn(&MapCells) -> Rect) {
        for cells in self.worker.answers() {
            let slot = if cells.fine { &mut self.fine } else { &mut self.coarse };
            let image = image(&cells, style);
            // (Its texture is written over, not made anew each time.)
            let texture = match slot.take() {
                Some(mut old) => {
                    old.texture.set(image, TextureOptions::NEAREST);
                    old.texture
                }
                None => painter.ctx().load_texture("map", image, TextureOptions::NEAREST),
            };
            *slot = Some(Shown { cells, style: *style, texture });
        }
        // The fine one on top while it is of this world, though the view has moved since.
        let fine_on_top = self.fine.as_ref().is_some_and(|s| s.cells.version == version);
        let rects = [&self.coarse, &self.fine].map(|s| s.as_ref().map(|s| place(&s.cells)));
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
}

fn image(cells: &MapCells, style: &Style) -> egui::ColorImage {
    egui::ColorImage::new(cells.n, paint(cells, style))
}
