//! What the map can show, and the colours it does that in.

use eframe::egui::{self, vec2, Align2, Color32, FontId, Painter, Pos2};

use crate::{
    kinds::Kind,
    map::{Cell, MapCells},
    textures::Palette,
};

/// What the map shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shows {
    Biomes,
    Materials,
    Height,
    Slope,
    Heat,
    Moisture,
    Trees,
}

/// How the map is painted: another one, another picture of the same cells.
#[derive(Clone, Copy, PartialEq)]
pub struct Style {
    pub shows: Shows,
    /// Light and shade on the land.
    pub shade: bool,
    /// Biomes run into each other as their weights do, else each has its own colour.
    pub soft: bool,
    pub palette: Palette,
}

/// Colours at values, for what is a number.
type Ramp = &'static [(f32, [u8; 3])];

const HEIGHT: Ramp = &[(-60.0, [38, 70, 83]), (0.0, [64, 121, 108]), (17.0, [104, 160, 98]), (60.0, [186, 196, 120]), (150.0, [198, 160, 98]), (300.0, [150, 108, 82]), (450.0, [168, 160, 160]), (690.0, [255, 255, 255])];
const SLOPE: Ramp = &[(0.0, [20, 28, 48]), (0.3, [44, 104, 130]), (0.75, [120, 190, 130]), (1.25, [246, 208, 96]), (3.0, [214, 64, 48])];
const HEAT: Ramp = &[(0.0, [49, 84, 166]), (0.25, [138, 178, 218]), (0.5, [240, 236, 220]), (0.75, [232, 150, 96]), (1.0, [168, 36, 40])];
const MOISTURE: Ramp = &[(0.0, [150, 100, 44]), (0.25, [214, 180, 120]), (0.5, [238, 238, 226]), (0.75, [110, 184, 176]), (1.0, [12, 92, 96])];
const TREES: Ramp = &[(0.0, [236, 232, 214]), (0.05, [206, 214, 160]), (0.3, [120, 172, 92]), (0.9, [16, 78, 40])];

impl Shows {
    pub const ALL: [Shows; 7] = [Shows::Biomes, Shows::Materials, Shows::Height, Shows::Slope, Shows::Heat, Shows::Moisture, Shows::Trees];

    pub fn name(self) -> &'static str {
        match self {
            Shows::Biomes => "Biomes",
            Shows::Materials => "Materials",
            Shows::Height => "Height",
            Shows::Slope => "Slope",
            Shows::Heat => "Heat",
            Shows::Moisture => "Moisture",
            Shows::Trees => "Trees",
        }
    }

    /// The colours of what is a number, for a legend.
    pub fn ramp(self) -> Option<Ramp> {
        match self {
            Shows::Biomes | Shows::Materials => None,
            Shows::Height => Some(HEIGHT),
            Shows::Slope => Some(SLOPE),
            Shows::Heat => Some(HEAT),
            Shows::Moisture => Some(MOISTURE),
            Shows::Trees => Some(TREES),
        }
    }

    fn value(self, c: &Cell) -> f32 {
        match self {
            Shows::Height => c.height,
            Shows::Slope => c.slope,
            Shows::Heat => c.climate.heat,
            Shows::Moisture => c.climate.moist,
            _ => c.trees,
        }
    }
}

/// The ramp's colour at `v`.
pub fn at(ramp: Ramp, v: f32) -> [f32; 3] {
    let up = ramp.partition_point(|(t, _)| *t < v).clamp(1, ramp.len() - 1);
    let ((a, from), (b, to)) = (ramp[up - 1], ramp[up]);
    let t = ((v - a) / (b - a)).clamp(0.0, 1.0);
    std::array::from_fn(|c| from[c] as f32 + (to[c] as f32 - from[c] as f32) * t)
}

/// A place's colour in the light.
pub fn colour(c: &Cell, style: &Style) -> [f32; 3] {
    match style.shows {
        Shows::Biomes if style.soft => {
            let shares = Kind::shares(&c.biome);
            std::array::from_fn(|i| Kind::ALL.iter().zip(shares).map(|(k, s)| k.colour()[i] as f32 * s).sum())
        }
        Shows::Biomes => c.kind.colour().map(f32::from),
        Shows::Materials => style.palette.of(c.top).map(f32::from),
        shows => at(shows.ramp().expect("the rest have one"), shows.value(c)),
    }
}

pub fn rgb(c: [u8; 3]) -> Color32 {
    Color32::from_rgb(c[0], c[1], c[2])
}

/// A line of text on a dark ground of its own, to be read over any picture.
pub fn note(painter: &Painter, at: Pos2, align: Align2, text: &str) {
    let galley = painter.layout_no_wrap(text.into(), FontId::proportional(12.0), Color32::WHITE);
    let rect = align.anchor_size(at, galley.size() + vec2(10.0, 6.0));
    painter.rect_filled(rect, egui::CornerRadius::same(3), Color32::from_black_alpha(190));
    painter.galley(rect.min + vec2(5.0, 3.0), galley, Color32::WHITE);
}

/// The cells as pixels.
pub fn paint(map: &MapCells, style: &Style) -> Vec<Color32> {
    let [nx, nz] = map.n;
    let height = |x: usize, z: usize| map.cells[x.min(nx - 1) + nx * z.min(nz - 1)].height;
    let mut out = Vec::with_capacity(nx * nz);
    for z in 0..nz {
        for x in 0..nx {
            let c = colour(&map.cells[x + nx * z], style);
            // Lit from the upper left, by the slope over the picture's own cells: that up close
            // would be noise from afar.
            let light = if style.shade {
                let rise = [height(x + 1, z) - height(x.saturating_sub(1), z), height(x, z + 1) - height(x, z.saturating_sub(1))].map(|d| d / (2.0 * map.size));
                (0.92 + 0.55 * (0.6 * rise[0] + 0.8 * rise[1]) / (1.0 + rise[0].hypot(rise[1]))).clamp(0.3, 1.35)
            } else {
                1.0
            };
            out.push(rgb(c.map(|v| (v * light).clamp(0.0, 255.0) as u8)));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ramps_rise_and_are_met() {
        for ramp in Shows::ALL.iter().filter_map(|s| s.ramp()) {
            assert!(ramp.windows(2).all(|w| w[0].0 < w[1].0));
            for (v, c) in ramp {
                assert_eq!(at(ramp, *v).map(|v| v.round() as u8), *c);
            }
            assert_eq!(at(ramp, -1e9).map(|v| v as u8), ramp[0].1);
        }
    }
}
