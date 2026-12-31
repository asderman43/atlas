//! What the map and the cut are pictures of: the world as it is here or as the file has it
//! (before), whole or with one layer alone. All else, the counting, the rules and the game's
//! command, stays with the whole world as it is here.

use atlas_world::generator::{params::{Layer, Terms, Where}, Params, WorldGen};
use eframe::egui;

use super::Lab;

/// `params` as the pictures show them: with `alone`, only the layer of that name, everywhere, on
/// land with its terms left out and no hills (mountains would hide it). Without such a layer,
/// `params` as they are.
pub fn shown(params: &Params, alone: Option<&str>) -> Params {
    let mut out = params.clone();
    let Some(layer) = alone.and_then(|name| params.layers.iter().find(|l| l.name == name)) else { return out };
    out.layers = vec![Layer { active: true, place: Where::Everywhere, ..layer.clone() }];
    out.terms = Terms { massifs: false, terraces: false, peaks: false, meadows: false, dunes: false };
    (out.land.hill_height, out.land.bump_height) = (0.0, 0.0);
    out
}

/// A world pictures are made of; another version, another world.
pub struct Pictured {
    pub gen: WorldGen,
    of: Params,
    pub version: u64,
}

impl Pictured {
    pub fn new(of: &Params) -> Pictured {
        Pictured { gen: WorldGen::new(of.clone()), of: of.clone(), version: 0 }
    }

    fn follow(&mut self, params: Params) {
        if params != self.of {
            *self = Pictured { gen: WorldGen::new(params.clone()), of: params, version: self.version + 1 };
        }
    }
}

impl Lab {
    /// Which of the two the frame shows: before while its button is on or B is held.
    pub(super) fn which(&self, ctx: &egui::Context) -> usize {
        let held = !ctx.wants_keyboard_input() && ctx.input(|i| i.key_down(egui::Key::B));
        usize::from(self.before || held)
    }

    /// The values the pictures on screen are made of.
    #[cfg(test)]
    pub fn pictured(&self) -> &Params {
        &self.views[self.showing].of
    }

    /// Brings the world shown up to date: the other one waits until it is shown.
    pub(super) fn follow(&mut self) {
        // (Its layer may be removed, or gone from the file read again.)
        if self.alone.as_ref().is_some_and(|n| self.world.value.layers.iter().all(|l| l.name != *n)) {
            self.alone = None;
        }
        let params = if self.showing == 1 { &self.world.saved } else { &self.world.value };
        self.views[self.showing].follow(shown(params, self.alone.as_deref()));
    }

    /// What is to be said over the pictures, if they aren't the plain world.
    pub(super) fn note(&self) -> Option<String> {
        let before = self.showing == 1;
        let alone = self.alone.as_ref().map(|name| {
            if before && self.world.saved.layers.iter().all(|l| l.name != *name) {
                format!("the whole land, as the file has no layer {name}")
            } else {
                format!("only {name}, the other land left out")
            }
        });
        match (before, alone) {
            (true, Some(alone)) => Some(format!("Before: as in the file; {alone}")),
            (true, None) => Some("Before: as in the file".into()),
            (false, Some(alone)) => Some(format!("Alone: {alone}")),
            (false, None) => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use atlas_world::generator::Curve;
    use bevy_math::Vec2;

    use super::*;

    #[test]
    fn a_layer_alone_is_all_the_land_there_is() {
        let mut params = Params::default();
        let curve = Curve::new(&[Vec2::new(-1.0, 0.0), Vec2::new(1.0, 1.0)]).unwrap();
        params.layers = vec![Layer::new("other"), Layer { curve, active: false, place: Where::Mountains, height: 50.0, ..Layer::new("mine") }];
        assert_eq!(shown(&params, None), params);
        assert_eq!(shown(&params, Some("gone")), params);
        let out = shown(&params, Some("mine"));
        assert_eq!(out.layers, [Layer { active: true, place: Where::Everywhere, ..params.layers[1].clone() }]);
        assert_eq!((out.land.hill_height, out.land.bump_height, out.terms.massifs, out.terms.peaks), (0.0, 0.0, false, false));
        assert_eq!((out.world, out.biomes, out.land.warp), (params.world, params.biomes, params.land.warp));
        // Far from the start the ground is then the layer on flat land.
        let gen = WorldGen::new(out.clone());
        let layer = &out.layers[0];
        let at: Vec<Vec2> = (0..40).map(|i| Vec2::new(4000.0 + i as f32 * 90.0, 3000.0 - i as f32 * 40.0)).collect();
        let flat = WorldGen::new(Params { layers: Vec::new(), ..out.clone() });
        for (p, l) in at.iter().zip(gen.layer_at(layer, &at)) {
            let rise = gen.shape(p.x, p.y).height - flat.shape(p.x, p.y).height;
            assert!((rise - l.height).abs() < 0.01, "{rise} at {p}, the layer says {}", l.height);
        }
    }
}
