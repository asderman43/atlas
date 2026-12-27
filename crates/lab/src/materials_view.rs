//! The materials: how each looks (`materials.yaml`), how much of the world it covers, and the
//! settings that say where it lies.

use atlas_files::materials::{Look, NAMES};
use atlas_voxel::{Material, CHANNELS};
use atlas_world::generator::Params;
use eframe::egui::{self, vec2, Color32, ColorImage, DragValue, RichText, Slider, TextureHandle, TextureOptions, Ui};

use crate::{
    census::Census,
    controls,
    textures::{Palette, Textures, SIDE},
};

/// Where a material lies, in words and by which settings.
fn lies(m: Material) -> (&'static str, &'static [&'static str]) {
    match m {
        Material::Grass => ("On top wherever nothing else is.", &["ground.soil"]),
        Material::Dirt => ("Under grass, and on top of steep banks (slope 0.95 to 1.25).", &["ground.soil", "ground.dirt_depth"]),
        Material::Sand => ("On top where a place is over half desert.", &["biomes.desert_heat", "biomes.desert_moisture", "ground.sand_depth"]),
        Material::Stone => ("On top of rock (terraces, peaks) and where it is steeper than 1.25; under everything.", &["ground.soil", "mountains.mesa", "ground.cliff_roughness"]),
        Material::DeepStone => ("Instead of stone, low down.", &["ground.deep_stone", "ground.deep_stone_blend"]),
        Material::Snow => ("On top above the snow line where it isn't too steep, and down to the lowlands in the tundra. None in deserts and on the savanna.", &["ground.snow_line", "ground.snow_waver", "ground.snow_slope", "ground.snow_sun", "ground.snow_depth", "biomes.tundra_heat"]),
        Material::Gravel => ("On the floors of caves and ravines.", &["caves.ravines", "caves.ravine_depth"]),
        Material::Moss => ("On the walls and floors of caves, in patches.", &["caves.moss_rarity", "caves.moss_size"]),
        Material::Air => ("", &[]),
    }
}

#[derive(Default)]
pub struct MaterialsView {
    pictures: Vec<Option<(Look, TextureHandle)>>,
}

impl MaterialsView {
    /// `looks` and `params` may be changed here.
    #[allow(clippy::too_many_arguments)]
    pub fn ui(&mut self, ui: &mut Ui, looks: &mut [Look; CHANNELS], params: &mut Params, saved: &Params, textures: &Textures, palette: &Palette, census: Option<&Census>) {
        ui.label(RichText::new("Share of the ground's surface; open one to change it.").weak().small());
        self.pictures.resize_with(CHANNELS, || None);
        for (i, m) in Material::SOLID.into_iter().enumerate() {
            let look = &mut looks[i];
            let picture = &mut self.pictures[i];
            if picture.as_ref().is_none_or(|(l, _)| l != look) {
                *picture = textures.tinted(look).map(|texels| {
                    let image = ColorImage::new([SIDE, SIDE], texels.into_iter().map(crate::paint::rgb).collect());
                    (look.clone(), ui.ctx().load_texture(NAMES[i], image, TextureOptions::LINEAR))
                });
            }
            let id = ui.make_persistent_id(("material", i));
            egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), id, false)
                .show_header(ui, |ui| {
                    match picture {
                        Some((_, t)) => _ = ui.add(egui::Image::new((t.id(), vec2(26.0, 26.0)))),
                        None => _ = ui.add_sized([26.0, 26.0], egui::Label::new("–")).on_hover_text("No picture in this folder: the game draws it by code"),
                    }
                    crate::meet_view::swatch(ui, palette.of(m)).on_hover_text("Its colour in the map");
                    ui.label(RichText::new(NAMES[i].replace('_', " ")).strong());
                    let share = census.map_or(0.0, |c| c.tops[m as usize] * 100.0);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(if share > 0.0 { format!("{share:.1}%") } else { "not on top".into() });
                    });
                })
                .body(|ui| {
                    ui.label(RichText::new(lies(m).0).weak());
                    controls::some(ui, lies(m).1, params, saved);
                    ui.add_space(4.0);
                    edit(ui, NAMES[i], look, textures);
                });
        }
    }
}

fn edit(ui: &mut Ui, name: &str, look: &mut Look, textures: &Textures) {
    let line = |ui: &mut Ui, title: &str, about: &str, add: &mut dyn FnMut(&mut Ui)| {
        ui.horizontal(|ui| {
            ui.add_sized([112.0, 18.0], egui::Label::new(title).halign(egui::Align::LEFT)).on_hover_text(about);
            add(ui);
        });
    };
    line(ui, "texture", "The folder with its files, in assets/textures/terrain", &mut |ui| {
        egui::ComboBox::from_id_salt((name, "texture")).selected_text(look.texture.clone()).show_ui(ui, |ui| {
            for folder in textures.folders.keys() {
                ui.selectable_value(&mut look.texture, folder.clone(), folder);
            }
        });
    });
    line(ui, "units", "How many units of the world one copy covers", &mut |ui| _ = ui.add(Slider::new(&mut look.units, 0.5..=1024.0).logarithmic(true).max_decimals(1)));
    line(ui, "tint", "What its red, green and blue are multiplied by, 0 to 4", &mut |ui| {
        for (v, colour) in look.tint.iter_mut().zip([Color32::from_rgb(230, 110, 100), Color32::from_rgb(110, 200, 110), Color32::from_rgb(120, 160, 240)]) {
            ui.visuals_mut().override_text_color = Some(colour);
            ui.add(DragValue::new(v).range(0.0..=4.0).speed(0.01).max_decimals(2));
        }
    });
    line(ui, "brightness", "The same for all three", &mut |ui| _ = ui.add(Slider::new(&mut look.brightness, 0.0..=4.0).max_decimals(2)));
    line(ui, "height", "Raises it, or sinks it, where it meets another: the higher one covers the other", &mut |ui| _ = ui.add(Slider::new(&mut look.height, -1.0..=1.0).max_decimals(2)));
    line(ui, "patches", "Laid in patches that each show another part of the texture, so that copies don't line up", &mut |ui| _ = ui.checkbox(&mut look.patches, ""));
    let plain = Look { texture: look.texture.clone(), units: look.units, ..Look::of(name) };
    if ui.add_enabled(*look != plain, egui::Button::new("⟲ as the picture is")).on_hover_text("Tint, brightness, height and patches back to their defaults").clicked() {
        *look = plain;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use atlas_world::generator::params::ROWS;

    #[test]
    fn the_settings_named_are_there() {
        for name in Material::SOLID.iter().flat_map(|m| lies(*m).1) {
            assert!(ROWS.iter().any(|r| format!("{}.{}", r.section, r.name) == *name), "{name}");
        }
    }
}
