//! A layer's curve as a widget: presets to begin from, points to drag, add and take out, and
//! behind them how much of the map has each noise value and how steep the layer is there.

use atlas_world::generator::{params::{Layer, Noise}, Curve};
use bevy_math::Vec2;
use eframe::egui::{self, pos2, vec2, Align2, Color32, FontId, PointerButton, Pos2, Rect, RichText, Sense, Shape, Stroke, Ui};

use crate::{
    curve::{range, Histogram},
    paint::{at, rgb, Shows},
};

/// The height of the plot, and of the strip of colours under it, in points.
const HIGH: f32 = 170.0;
const STRIP: f32 = 9.0;
/// How near the pointer a point is taken.
const NEAR: f32 = 9.0;
/// The most points a curve has.
const MOST: usize = 9;

/// A preset's name, what it makes, and its points.
type Preset = (&'static str, &'static str, &'static [(f32, f32)]);

/// The presets, as for hills: noise from -1 to 1, of which most lies between -0.4 and 0.4.
const PRESETS: [Preset; 5] = [
    ("straight", "The noise as it is", &[(-1.0, -1.0), (1.0, 1.0)]),
    ("plateau", "Low ground, one steep wall, a flat top", &[(-1.0, 0.0), (0.0, 0.0), (0.14, 1.0), (1.0, 1.0)]),
    ("terraces", "Flat steps with short walls between", &[(-1.0, 0.0), (-0.24, 0.0), (-0.16, 0.33), (-0.06, 0.33), (0.02, 0.67), (0.12, 0.67), (0.2, 1.0), (1.0, 1.0)]),
    ("cliff + foot", "A slope that gets steeper, then a wall", &[(-1.0, 0.0), (-0.3, 0.02), (-0.08, 0.14), (0.02, 0.32), (0.11, 0.94), (0.2, 1.0), (1.0, 1.0)]),
    ("valley", "A flat floor between two walls, winding", &[(-1.0, 1.0), (-0.2, 0.95), (-0.11, 0.04), (0.11, 0.04), (0.2, 0.95), (1.0, 1.0)]),
];

/// A preset's curve for a kind of noise: over the kind's range.
fn preset(points: &[(f32, f32)], kind: Noise) -> Curve {
    let (lo, hi) = range(kind);
    let along = |x: f32| lo + (x + 1.0) / 2.0 * (hi - lo);
    // (Straight goes from the lowest value to itself, not from -1.)
    let straight = points.len() == 2;
    let points: Vec<Vec2> = points.iter().map(|&(x, y)| Vec2::new(hundredth(along(x)), if straight { along(x) } else { y })).collect();
    Curve::new(&points).expect("the presets will do")
}

fn hundredth(v: f32) -> f32 {
    (v * 100.0).round() / 100.0
}

/// The noise value nearest to `x` in hundredths that is in `lo..=hi` and 0.01 from the
/// neighbours; `None` if they leave no room.
fn room(before: Option<Vec2>, after: Option<Vec2>, x: f32, (lo, hi): (f32, f32)) -> Option<f32> {
    // (In whole hundredths, with a hair for what `f32` can't say.)
    let least = before.map_or(lo * 100.0, |p| (p.x * 100.0 + 1.0).max(lo * 100.0));
    let most = after.map_or(hi * 100.0, |p| (p.x * 100.0 - 1.0).min(hi * 100.0));
    let (least, most) = ((least - 1e-3).ceil(), (most + 1e-3).floor());
    (least <= most).then(|| (x * 100.0).round().clamp(least, most) / 100.0)
}

/// The points with the `i`th moved to `to`, kept between its neighbours and in range.
fn moved(points: &[Vec2], i: usize, to: Vec2, range: (f32, f32)) -> Vec<Vec2> {
    let mut out = points.to_vec();
    let x = room(i.checked_sub(1).map(|j| points[j]), points.get(i + 1).copied(), to.x, range);
    out[i] = Vec2::new(x.unwrap_or(points[i].x), hundredth(to.y.clamp(-1.0, 1.0)));
    out
}

/// The points with one more at `new`, if there is room for it.
fn added(points: &[Vec2], new: Vec2, range: (f32, f32)) -> Option<Vec<Vec2>> {
    let i = points.partition_point(|p| p.x < new.x);
    let x = room(i.checked_sub(1).map(|j| points[j]), points.get(i).copied(), new.x, range)?;
    let mut out = points.to_vec();
    out.insert(i, Vec2::new(x, hundredth(new.y.clamp(-1.0, 1.0))));
    (out.len() <= MOST).then_some(out)
}

/// Where a plot lies, and the noise values across it; the shares up it are -1 to 1.
#[derive(Clone, Copy)]
pub struct Plot {
    pub rect: Rect,
    pub range: (f32, f32),
}

impl Plot {
    pub fn to_screen(self, p: Vec2) -> Pos2 {
        let (lo, hi) = self.range;
        pos2(self.rect.left() + (p.x - lo) / (hi - lo) * self.rect.width(), self.rect.center().y - p.y * self.rect.height() / 2.0)
    }

    fn of_screen(self, p: Pos2) -> Vec2 {
        let (lo, hi) = self.range;
        Vec2::new(lo + (p.x - self.rect.left()) / self.rect.width() * (hi - lo), (self.rect.center().y - p.y) / self.rect.height() * 2.0)
    }
}

/// The plot's name among the window's widgets, of the `i`th layer.
pub fn id(i: usize) -> egui::Id {
    egui::Id::new(("curve", i))
}

/// The presets, and with a curve its plot.
pub fn ui(ui: &mut Ui, i: usize, layer: &mut Layer, made: Option<&Histogram>) {
    ui.horizontal_wrapped(|ui| {
        ui.label("Curve");
        for (name, about, points) in PRESETS {
            if ui.small_button(name).on_hover_text(about).clicked() {
                layer.curve = preset(points, layer.kind);
            }
        }
        if ui.add_enabled(!layer.curve.is_empty(), egui::Button::new("No curve").small()).on_hover_text("The noise as it is, with no curve").clicked() {
            layer.curve = Curve::default();
        }
    });
    if layer.curve.is_empty() {
        return;
    }
    // (A histogram of another kind of noise is not this one's.)
    let made = made.filter(|h| (h.lo, h.hi) == range(layer.kind));
    plot(ui, i, layer, made);
    let steepest = made.map_or("…".into(), |h| format!("{:.1}", h.steepest));
    ui.label(RichText::new(format!("Steepest spots (1 in 100): {steepest} up for 1 across")).small()).on_hover_text("Of this layer alone, at its full height, over the map's area");
    ui.label(RichText::new("Drag a point. Double click: new point. Right click: take it out.").weak().small());
}

fn plot(ui: &mut Ui, i: usize, layer: &mut Layer, made: Option<&Histogram>) {
    let (whole, _) = ui.allocate_exact_size(vec2(ui.available_width(), HIGH + STRIP), Sense::hover());
    let response = ui.interact(whole, id(i), Sense::click_and_drag());
    // (Room at the sides for the points at the ends.)
    let plot = Plot { rect: Rect::from_min_size(whole.min + vec2(6.0, 6.0), vec2(whole.width() - 12.0, HIGH - 12.0)), range: range(layer.kind) };
    edit(ui, &response, plot, layer);
    draw(&ui.painter_at(whole), plot, layer, made);
    if let Some(p) = response.hover_pos() {
        response.on_hover_text_at_pointer(tell(layer, made, plot.of_screen(p).x.clamp(plot.range.0, plot.range.1)));
    }
}

/// What the pointer over the noise value `x` says.
fn tell(layer: &Layer, made: Option<&Histogram>, x: f32) -> String {
    let share = layer.curve.value(x);
    let steep = match made.map(|h| h.at(x)) {
        None => "…".into(),
        Some(bin) if bin.share == 0.0 => "no such place on the map".into(),
        Some(bin) => format!("{:.1} up for 1 across", bin.slope),
    };
    format!("noise {x:.2}\n{:.0}% of the height\n{:.1} units up\nsteepness: {steep}", share * 100.0, share * layer.height)
}

/// Drag, double click and right click.
fn edit(ui: &Ui, response: &egui::Response, plot: Plot, layer: &mut Layer) {
    let points = layer.curve.points().to_vec();
    let nearest = |at: Pos2| {
        let far = |p: &Vec2| plot.to_screen(*p).distance(at);
        (0..points.len()).filter(|&i| far(&points[i]) <= NEAR).min_by(|&a, &b| far(&points[a]).total_cmp(&far(&points[b])))
    };
    // (The point taken, while it is dragged.)
    let held = response.id.with("held");
    if response.drag_started_by(PointerButton::Primary) {
        // (Where it was pressed: a drag is one only after a few points.)
        let taken = ui.input(|i| i.pointer.press_origin()).and_then(nearest);
        ui.data_mut(|d| d.insert_temp(held, taken));
    }
    let at = response.interact_pointer_pos();
    let new = if response.dragged_by(PointerButton::Primary) {
        let taken = ui.data(|d| d.get_temp::<Option<usize>>(held)).flatten().filter(|&i| i < points.len());
        taken.zip(at).map(|(i, at)| moved(&points, i, plot.of_screen(at), plot.range))
    } else if response.double_clicked() {
        at.filter(|at| nearest(*at).is_none()).and_then(|at| added(&points, plot.of_screen(at), plot.range))
    } else if response.secondary_clicked() && points.len() > 2 {
        at.and_then(nearest).map(|i| [&points[..i], &points[i + 1..]].concat())
    } else {
        None
    };
    if let Some(curve) = new.and_then(|p| Curve::new(&p).ok()) {
        layer.curve = curve;
    }
}

fn draw(painter: &egui::Painter, plot: Plot, layer: &Layer, made: Option<&Histogram>) {
    let rect = plot.rect;
    let whole = painter.clip_rect();
    painter.rect_filled(whole, 3.0, Color32::from_gray(18));
    if let Some(h) = made {
        let most = h.bins.iter().map(|b| b.share).fold(1e-6, f32::max);
        let wide = rect.width() / h.bins.len() as f32;
        let ramp = Shows::Slope.ramp().expect("the slope has colours");
        for (i, bin) in h.bins.iter().enumerate() {
            let left = rect.left() + i as f32 * wide;
            // (The bars stand on the bottom, the tallest to two thirds.)
            let up = bin.share / most * rect.height() * 0.66;
            painter.rect_filled(Rect::from_min_max(pos2(left, rect.bottom() - up), pos2(left + wide - 1.0, rect.bottom())), 0.0, Color32::from_gray(62));
            if bin.share > 0.0 {
                let colour = rgb(at(ramp, bin.slope).map(|c| c as u8));
                painter.rect_filled(Rect::from_min_max(pos2(left, whole.bottom() - STRIP), pos2(left + wide, whole.bottom())), 0.0, colour);
            }
        }
    }
    let line = Stroke::new(1.0_f32, Color32::from_gray(80));
    painter.line_segment([pos2(rect.left(), rect.center().y), pos2(rect.right(), rect.center().y)], line);
    for (at, align, text) in [(rect.left_top(), Align2::LEFT_TOP, "full height"), (rect.right_center(), Align2::RIGHT_BOTTOM, "0"), (rect.right_bottom(), Align2::RIGHT_BOTTOM, "full, downwards")] {
        painter.text(at, align, text, FontId::proportional(10.0), Color32::from_gray(150));
    }
    // By the generator's own curve.
    let n = rect.width().max(2.0) as usize;
    let (lo, hi) = plot.range;
    let curve = (0..=n).map(|i| lo + (hi - lo) * i as f32 / n as f32).map(|x| plot.to_screen(Vec2::new(x, layer.curve.value(x))));
    painter.add(Shape::line(curve.collect(), Stroke::new(2.0_f32, Color32::WHITE)));
    for p in layer.curve.points() {
        painter.circle(plot.to_screen(*p), 4.0, Color32::from_rgb(240, 180, 70), Stroke::new(1.0_f32, Color32::BLACK));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KINDS: [Noise; 4] = [Noise::Hills, Noise::Ridges, Noise::Plateaus, Noise::Waves];

    #[test]
    fn every_preset_is_a_curve_over_each_kinds_range() {
        for (kind, (name, _, points)) in KINDS.into_iter().flat_map(|k| PRESETS.map(move |p| (k, p))) {
            let c = preset(points, kind);
            let (lo, hi) = range(kind);
            assert_eq!(c.points().len(), points.len(), "{name}");
            assert_eq!((c.points()[0].x, c.points()[points.len() - 1].x), (lo, hi), "{name} {kind:?}");
        }
        assert_eq!(preset(PRESETS[0].2, Noise::Ridges).value(0.37), 0.37);
    }

    #[test]
    fn a_point_is_kept_between_its_neighbours_and_in_range() {
        let points = [Vec2::new(-1.0, 0.0), Vec2::new(0.2, 0.0), Vec2::new(0.213, 1.0)];
        let range = (-1.0, 1.0);
        for (i, to) in (0..3).flat_map(|i| [-3.0, -0.004, 0.2, 0.2071, 3.0].map(|x| (i, Vec2::new(x, x * 2.0)))) {
            let out = moved(&points, i, to, range);
            assert!(Curve::new(&out).is_ok(), "{i} to {to}: {out:?}");
            assert_eq!(out[i].y, hundredth(out[i].y));
        }
        assert_eq!(moved(&points, 1, Vec2::new(5.0, 0.123), range)[1], Vec2::new(0.2, 0.12));
        assert_eq!(moved(&points, 2, Vec2::new(-5.0, 1.0), range)[2].x, 0.21);
        // Between 0.2 and 0.213 there is no room; elsewhere there is, up to nine points.
        assert_eq!(added(&points, Vec2::new(0.206, 0.5), range), None);
        let mut all = points.to_vec();
        for x in 1..20 {
            all = added(&all, Vec2::new(x as f32 / 20.0 - 1.0, 0.5), range).unwrap_or(all);
        }
        assert!(all.len() == MOST && Curve::new(&all).is_ok(), "{all:?}");
    }
}
