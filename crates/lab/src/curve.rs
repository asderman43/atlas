//! The curves' data: what goes into each curve over the map's area, and how steep the layer is
//! there, worked out beside the window.

use atlas_world::generator::{params::{Layer, Noise, Where}, LayerPlace, Params, WorldGen};
use bevy_math::Vec2;
use eframe::egui;

use crate::work::{Turn, Worker};

/// Places looked at, about: few enough that a drag stays live.
const PLACES: f32 = 30_000.0;
/// Places of one job.
const JOB: usize = 1024;
/// The parts the noise's range is cut in.
pub const BINS: usize = 50;

/// The noise values a kind gives.
pub fn range(kind: Noise) -> (f32, f32) {
    (if kind == Noise::Hills { -1.0 } else { 0.0 }, 1.0)
}

/// What the places of one part of the range have.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Bin {
    /// The share of all places that are here.
    pub share: f32,
    /// Their mean slope.
    pub slope: f32,
}

/// One layer over the map's area.
#[derive(Clone, Debug, PartialEq)]
pub struct Histogram {
    pub lo: f32,
    pub hi: f32,
    pub bins: [Bin; BINS],
    /// One place in a hundred is steeper.
    pub steepest: f32,
}

impl Histogram {
    fn of(kind: Noise, places: &[LayerPlace]) -> Histogram {
        let (lo, hi) = range(kind);
        let mut bins = [Bin::default(); BINS];
        for p in places {
            let bin = &mut bins[Self::index(lo, hi, p.input)];
            bin.share += 1.0;
            bin.slope += p.slope;
        }
        for bin in bins.iter_mut().filter(|b| b.share > 0.0) {
            bin.slope /= bin.share;
            bin.share /= places.len() as f32;
        }
        let mut slopes: Vec<f32> = places.iter().map(|p| p.slope).collect();
        let at = slopes.len().saturating_sub(1) * 99 / 100;
        let steepest = if slopes.is_empty() { 0.0 } else { *slopes.select_nth_unstable_by(at, f32::total_cmp).1 };
        Histogram { lo, hi, bins, steepest }
    }

    /// (A wobble can push the input past the range: those count at its ends.)
    fn index(lo: f32, hi: f32, x: f32) -> usize {
        (((x - lo) / (hi - lo) * BINS as f32).max(0.0) as usize).min(BINS - 1)
    }

    /// The part the noise value `x` is in.
    pub fn at(&self, x: f32) -> Bin {
        self.bins[Self::index(self.lo, self.hi, x)]
    }
}

/// What the histograms are of: another one, other histograms.
#[derive(Clone, PartialEq)]
struct Of {
    /// Without its layers.
    world: Params,
    corner: Vec2,
    size: Vec2,
    /// Each layer with a curve, with only what shapes it: by its place in the list.
    layers: Vec<(usize, Layer)>,
}

struct Ask {
    gen: WorldGen,
    of: Of,
}

type Answer = Vec<(usize, Histogram)>;

fn make(ask: &Ask, turn: &Turn<Answer>) {
    let Of { corner, size, layers, .. } = &ask.of;
    let across = (PLACES * size.x / size.y).sqrt().ceil().max(1.0) as usize;
    let down = (PLACES / across as f32).ceil() as usize;
    let cell = *size / Vec2::new(across as f32, down as f32);
    let at: Vec<Vec2> = (0..across * down).map(|i| *corner + (Vec2::new((i % across) as f32, (i / across) as f32) + 0.5) * cell).collect();
    let jobs = at.len().div_ceil(JOB);
    let Some(parts) = turn.share(layers.len() * jobs, |i| ask.gen.layer_at(&layers[i / jobs].1, &at[i % jobs * JOB..at.len().min((i % jobs + 1) * JOB)])) else { return };
    turn.give(layers.iter().zip(parts.chunks(jobs)).map(|((i, layer), p)| (*i, Histogram::of(layer.kind, &p.concat()))).collect());
}

/// The histograms of the layers that have a curve.
pub struct Curves {
    worker: Worker<Ask, Answer>,
    asked: Option<Of>,
    /// The last that came, which may be of a moment ago.
    made: Answer,
}

impl Curves {
    pub fn new(ctx: &egui::Context) -> Curves {
        let ctx = ctx.clone();
        Curves { worker: Worker::new(move || ctx.request_repaint(), make), asked: None, made: Vec::new() }
    }

    pub fn busy(&self) -> bool {
        self.worker.busy()
    }

    /// The histogram of the `i`th layer.
    pub fn of(&self, i: usize) -> Option<&Histogram> {
        self.made.iter().find(|(j, _)| *j == i).map(|(_, h)| h)
    }

    pub fn answers(&mut self) {
        if let Some(made) = self.worker.answers().last() {
            self.made = made;
        }
    }

    /// Asks again if what the histograms are of has changed: the world of `gen` as `params` say,
    /// over `area` (its least corner and its size).
    pub fn ask(&mut self, gen: &WorldGen, params: &Params, area: [Vec2; 2]) {
        let shape = |l: &Layer| Layer { name: String::new(), place: Where::Everywhere, rock: 0.0, active: true, ..l.clone() };
        let layers: Vec<(usize, Layer)> = params.layers.iter().enumerate().filter(|(_, l)| !l.curve.is_empty()).map(|(i, l)| (i, shape(l))).collect();
        if layers.is_empty() {
            (self.asked, self.made) = (None, Vec::new());
            return;
        }
        let of = Of { world: Params { layers: Vec::new(), ..params.clone() }, corner: area[0], size: area[1], layers };
        if self.asked.as_ref() != Some(&of) {
            self.asked = Some(of.clone());
            self.worker.ask(Ask { gen: gen.clone(), of });
        }
    }
}

#[cfg(test)]
mod tests {
    use atlas_world::generator::Curve;

    use super::*;
    use crate::work::last;

    #[test]
    fn a_histogram_counts_every_place_and_is_asked_again_only_for_another_shape() {
        let mut params = Params::default();
        let curve = Curve::new(&[Vec2::new(-1.0, 0.0), Vec2::new(1.0, 1.0)]).unwrap();
        params.layers = vec![Layer::new("flat"), Layer { curve, height: 50.0, ..Layer::new("cliffs") }];
        let gen = WorldGen::new(params.clone());
        let mut curves = Curves::new(&egui::Context::default());
        let area = [Vec2::splat(4000.0), Vec2::new(900.0, 500.0)];
        curves.ask(&gen, &params, area);
        let made = last(&curves.worker);
        assert_eq!(made.len(), 1, "only the layer with a curve");
        let (i, h) = &made[0];
        let all: f32 = h.bins.iter().map(|b| b.share).sum();
        assert!(*i == 1 && (all - 1.0).abs() < 1e-3 && h.steepest > 0.0, "{i} {all} {h:?}");
        // Its name, where it is and its rock shape nothing.
        params.layers[1].name = "other".into();
        (params.layers[1].rock, params.layers[1].place) = (1.0, Where::Desert);
        curves.ask(&gen, &params, area);
        assert!(!curves.busy());
        params.layers[1].height = 60.0;
        curves.ask(&gen, &params, area);
        assert!(last(&curves.worker)[0].1.steepest > h.steepest);
    }
}
