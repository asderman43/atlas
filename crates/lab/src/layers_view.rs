//! The layers: noises of one's own added to the land, put in, changed and taken out.

use atlas_world::generator::{params::{Layer, Noise, Where, MOST_LAYERS}, Params};
use eframe::egui::{self, Color32, RichText, Slider, Ui};

use crate::{
    controls::{tidy, titled},
    curve::{Curves, Histogram},
    curve_view,
};

/// A name no layer has yet.
fn free_name(layers: &[Layer], like: &str) -> String {
    (1..).map(|i| format!("{like}_{i}")).find(|n| layers.iter().all(|l| l.name != *n)).expect("numbers go on")
}

pub fn ui(ui: &mut Ui, params: &mut Params, saved: &Params, curves: &Curves, alone: &mut Option<String>) {
    let layers = &mut params.layers;
    let title = if *layers == saved.layers { "layers".to_string() } else { "layers (changed)".into() };
    egui::CollapsingHeader::new(RichText::new(title).strong()).id_salt("layers").default_open(true).show(ui, |ui| {
        ui.label(RichText::new("Noises of your own, added to the land's height one on another. The parts there are can be left out under terms.").weak().small());
        let (mut out, mut twice) = (None, None);
        for i in 0..layers.len() {
            ui.push_id(i, |ui| {
                ui.separator();
                let others: Vec<String> = layers.iter().enumerate().filter(|(j, _)| *j != i).map(|(_, l)| l.name.clone()).collect();
                let layer = &mut layers[i];
                ui.horizontal(|ui| {
                    ui.checkbox(&mut layer.active, "").on_hover_text("Whether it is there");
                    let mut name = layer.name.clone();
                    // (A dot parts a name from its value in the messages, and two of a name are one.)
                    if ui.add(egui::TextEdit::singleline(&mut name).desired_width(130.0)).changed() && !name.trim().is_empty() && !name.contains(['.', '\n']) && !others.contains(&name) {
                        // (It stays the one shown alone.)
                        if alone.as_ref() == Some(&layer.name) {
                            *alone = Some(name.clone());
                        }
                        layer.name = name;
                    }
                    if ui.button("Copy").clicked() {
                        twice = Some(i);
                    }
                    if ui.button("Remove").clicked() {
                        out = Some(i);
                    }
                    let on = alone.as_ref() == Some(&layer.name);
                    if ui.add(egui::Button::new("Alone").selected(on)).on_hover_text("The pictures show this layer only, on flat land: the other layers, the hills and mountains left out. Never saved").clicked() {
                        *alone = (!on).then(|| layer.name.clone());
                    }
                });
                ui.add_enabled_ui(layer.active, |ui| edit(ui, i, layer, curves.of(i)));
            });
        }
        if let Some(i) = twice.filter(|_| layers.len() < MOST_LAYERS) {
            let name = free_name(layers, &layers[i].name);
            // (Of the same pattern it would only be the same twice as high.)
            let copy = Layer { name, pattern: (layers[i].pattern + 1) % 1001, ..layers[i].clone() };
            layers.insert(i + 1, copy);
        }
        if let Some(i) = out {
            layers.remove(i);
        }
        ui.separator();
        ui.horizontal(|ui| {
            ui.label("Add");
            for (kind, name, about) in Noise::ALL {
                if ui.add_enabled(layers.len() < MOST_LAYERS, egui::Button::new(*name)).on_hover_text(about.trim()).clicked() {
                    let layer = Layer { kind: *kind, pattern: layers.len() as u32 + 1, ..Layer::new(&free_name(layers, name)) };
                    layers.push(layer);
                }
            }
        });
        if layers.len() == MOST_LAYERS {
            ui.colored_label(Color32::GRAY, "That is as many as a file takes.");
        }
    });
}

fn edit(ui: &mut Ui, i: usize, layer: &mut Layer, made: Option<&Histogram>) {
    // (What each is, by the generator's own words.)
    let help = |value: &str| Layer::VALUES.iter().find(|(v, ..)| *v == value).map_or(String::new(), |(_, help, takes)| format!("{help}\n\n{takes}"));
    titled(ui, "kind", &help("kind"), |ui| choose(ui, "kind", &mut layer.kind, Noise::ALL, Noise::name));
    titled(ui, "where", &help("where"), |ui| choose(ui, "where", &mut layer.place, Where::ALL, Where::name));
    titled(ui, "size", &help("size"), |ui| {
        if ui.add(Slider::new(&mut layer.size, 12.0..=20_000.0).logarithmic(true).max_decimals(1)).changed() {
            layer.size = tidy(layer.size, 12.0, 20_000.0);
        }
    });
    titled(ui, "height", &help("height"), |ui| {
        if ui.add(Slider::new(&mut layer.height, -200.0..=200.0).max_decimals(1)).changed() {
            layer.height = tidy(layer.height, -200.0, 200.0);
        }
    });
    titled(ui, "pattern", &help("pattern"), |ui| _ = ui.add(Slider::new(&mut layer.pattern, 0..=1000)));
    // (The wobble pushes the curve's input: without a curve it does nothing.)
    ui.add_enabled_ui(!layer.curve.is_empty(), |ui| share(ui, "wobble", &help("wobble"), &mut layer.wobble));
    share(ui, "rock", &help("rock"), &mut layer.rock);
    curve_view::ui(ui, i, layer, made);
}

/// A value from 0 to 1.
fn share(ui: &mut Ui, name: &str, about: &str, value: &mut f32) {
    titled(ui, name, about, |ui| {
        if ui.add(Slider::new(value, 0.0..=1.0).max_decimals(2)).changed() {
            *value = tidy(*value, 0.0, 1.0);
        }
    });
}

fn choose<T: Copy + PartialEq>(ui: &mut Ui, id: &str, value: &mut T, all: &[(T, &str, &str)], name: fn(T) -> &'static str) {
    egui::ComboBox::from_id_salt(id).selected_text(name(*value)).show_ui(ui, |ui| {
        for (one, name, about) in all {
            ui.selectable_value(value, *one, *name).on_hover_text(about.trim());
        }
    });
}
