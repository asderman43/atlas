//! The window: what is open, what was changed, and which picture has to be made again.

use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use atlas_files::{generation, materials::{self, Look, NAMES}};
use atlas_voxel::CHANNELS;
use atlas_world::generator::{Params, WorldGen};
use bevy_math::Vec2;
use eframe::egui::{self, Color32, DragValue, RichText, Ui};

use crate::{
    census::{self, Census, CensusAsk},
    climate_view::ClimateView,
    controls::Controls,
    cut_view::{shares, CutView},
    doc::{Doc, Format},
    kinds::Kind,
    layers_view,
    map::Cell,
    map_view::{MapView, Marks},
    materials_view::MaterialsView,
    meet_view::{swatch, Go, Meetings},
    paint::{rgb, Shows, Style},
    rules::{self, Rules},
    textures::{name, Textures},
    work::Worker,
};

/// The pages at the right.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Meetings,
    Climate,
    Materials,
}

impl Page {
    pub const ALL: [Page; 3] = [Page::Meetings, Page::Climate, Page::Materials];
}

/// Samples a side of the square counted.
const COUNTED: usize = 1200;
/// How long nothing has to change before the world is counted again.
const CALM: Duration = Duration::from_millis(250);

pub struct Lab {
    pub world: Doc<Params>,
    pub looks: Doc<[Look; CHANNELS]>,
    textures: Textures,
    /// The world of the settings, which one of those made, and since when.
    gen: WorldGen,
    made_of: Params,
    version: u64,
    since: Instant,
    pub map: MapView,
    cut: CutView,
    pub shows: Shows,
    shade: bool,
    soft: bool,
    pub page: Page,
    controls: Controls,
    pub meetings: Meetings,
    climate: ClimateView,
    materials: MaterialsView,
    rules_worker: Worker<WorldGen, Rules>,
    rules: Option<Rules>,
    census_worker: Worker<CensusAsk, Census>,
    census: Option<Census>,
    counted: Option<(u64, f32)>,
    /// The side of the square counted, in units.
    side: f32,
    /// The places under the pointer, a frame ago.
    on_map: Option<(Vec2, Cell)>,
    on_cut: Option<Vec2>,
    /// The name being typed for another file.
    file: String,
    /// It is there already, and saving asks once more.
    over: bool,
}

/// The repository's `assets`, as built.
pub fn assets() -> PathBuf {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets")).canonicalize().unwrap_or_else(|_| "assets".into())
}

/// A path as it is from here, if it is under here.
fn short(path: &Path) -> String {
    let here = std::env::current_dir().unwrap_or_default();
    path.strip_prefix(&here).unwrap_or(path).display().to_string()
}

impl Lab {
    /// Opens `world` and the materials' list at `looks`.
    pub fn new(ctx: &egui::Context, world: &Path, looks: &Path) -> Lab {
        let world = Doc::open(world, Format { parse: generation::parse, write: generation::text }, Params::default());
        let looks = Doc::open(looks, Format { parse: materials::parse, write: |l| materials::text(l) }, NAMES.map(Look::of));
        let gen = WorldGen::new(world.value.clone());
        let (one, two) = (ctx.clone(), ctx.clone());
        let lab = Lab {
            file: short(&world.path),
            made_of: world.value.clone(),
            textures: Textures::load(&assets().join("textures/terrain")),
            world,
            looks,
            gen,
            version: 0,
            since: Instant::now(),
            map: MapView::new(ctx),
            cut: CutView::new(ctx),
            shows: Shows::Biomes,
            shade: true,
            soft: false,
            page: Page::Meetings,
            controls: Controls::default(),
            meetings: Meetings { pair: (Kind::Savanna, Kind::Desert), place: None },
            climate: ClimateView::new(),
            materials: MaterialsView::default(),
            rules_worker: Worker::new(move || one.request_repaint(), rules::make),
            rules: None,
            census_worker: Worker::new(move || two.request_repaint(), census::make),
            census: None,
            counted: None,
            side: 40_000.0,
            on_map: None,
            on_cut: None,
            over: false,
        };
        lab.rules_worker.ask(lab.gen.clone());
        lab
    }

    /// Whether every picture is that of the settings, and the world counted.
    pub fn settled(&self) -> bool {
        self.counted == Some((self.version, self.side)) && !self.map.busy() && !self.cut.busy() && !self.census_worker.busy() && !self.rules_worker.busy()
    }

    /// The whole window, once a frame.
    pub fn ui(&mut self, ctx: &egui::Context) {
        self.world.look();
        self.looks.look();
        self.answers();
        egui::TopBottomPanel::top("top").show(ctx, |ui| self.top(ui));
        egui::SidePanel::left("settings").default_width(355.0).show(ctx, |ui| {
            egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                layers_view::ui(ui, &mut self.world.value, &self.world.saved);
                self.controls.ui(ui, &mut self.world.value, &self.world.saved);
            });
        });
        let mut go = None;
        egui::SidePanel::right("pages").default_width(385.0).show(ctx, |ui| go = self.pages(ui));
        egui::TopBottomPanel::bottom("cut").resizable(true).default_height(270.0).show(ctx, |ui| self.section(ui));
        egui::CentralPanel::default().show(ctx, |ui| self.middle(ui));
        if let Some(go) = go {
            self.look_at(go);
        }
        self.remake(ctx);
        // The files are looked at now and then, though nothing moves.
        ctx.request_repaint_after(Duration::from_millis(500));
    }

    pub fn look_at(&mut self, go: Go) {
        (self.map.centre, self.map.line) = (go.centre, Some(go.line));
        self.map.scale = self.map.scale.min(2.5);
    }

    /// The pair's `i`th place, once the world is counted.
    pub fn meet(&mut self, i: usize) {
        if let Some(go) = self.census.as_ref().and_then(|c| self.meetings.go(&self.gen, c, i)) {
            self.look_at(go);
        }
    }

    fn answers(&mut self) {
        if let Some(rules) = self.rules_worker.answers().last() {
            self.rules = Some(rules);
            self.climate.stale();
        }
        if let Some(census) = self.census_worker.answers().last() {
            self.census = Some(census);
            self.climate.stale();
        }
    }

    /// The world of the settings as they are now, and the counting once they rest.
    fn remake(&mut self, ctx: &egui::Context) {
        if self.world.value != self.made_of {
            self.made_of = self.world.value.clone();
            self.gen = WorldGen::new(self.made_of.clone());
            self.version += 1;
            self.since = Instant::now();
            self.meetings.place = None;
            self.rules_worker.ask(self.gen.clone());
            ctx.request_repaint();
        }
        if self.counted != Some((self.version, self.side)) {
            if self.since.elapsed() > CALM && !self.map.busy() && !self.cut.busy() {
                self.counted = Some((self.version, self.side));
                self.census_worker.ask(CensusAsk { gen: self.gen.clone(), side: self.side, n: COUNTED });
            } else {
                ctx.request_repaint_after(CALM);
            }
        }
    }

    /// The seed, and the file.
    fn top(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Seed").strong());
            let seed = &mut self.world.value.world.seed;
            ui.add(DragValue::new(seed).range(0..=4_000_000_000u32).speed(0.05)).on_hover_text("Click to type one, drag for the next");
            if ui.button("🎲 Random").clicked() {
                let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |t| t.as_nanos() as u32);
                *seed = atlas_world::noise::hash(now ^ *seed) % 1_000_000;
            }
            ui.separator();
            let changed = self.world.changed();
            ui.add(egui::TextEdit::singleline(&mut self.file).desired_width(330.0)).on_hover_text("The settings' file. Another name here: Open it, or Save there");
            let path = PathBuf::from(self.file.trim());
            let same = self.file.trim() == short(&self.world.path);
            if ui.button("Open").on_hover_text("Read this file; changes that aren't saved are lost").clicked() {
                self.world.load(&path);
            }
            if ui.add_enabled(changed || !same, egui::Button::new(if same { "Save" } else { "Save as" })).clicked() {
                if same || !path.exists() || self.over {
                    self.world.save(&path);
                    self.over = false;
                } else {
                    self.over = true;
                    self.world.said = vec![format!("{} is there already: Save as again to write over it", path.display())];
                }
            }
            if ui.add_enabled(changed, egui::Button::new("Undo all")).on_hover_text("Back to the values in the file").clicked() {
                self.world.value = self.world.saved.clone();
            }
            if ui.button("All defaults").on_hover_text("The game's built-in values; the file is left as it is").clicked() {
                self.world.value = Params::default();
            }
            if changed {
                ui.colored_label(Color32::from_rgb(240, 180, 70), "not saved");
            }
            ui.separator();
            if ui.button("Copy game command").on_hover_text("For a terminal: opens the game at the middle of the map, in a new world of this file. Save first").clicked() {
                ui.ctx().copy_text(self.command());
            }
        });
        if self.world.clash {
            ui.horizontal(|ui| {
                ui.colored_label(Color32::from_rgb(240, 120, 80), "The file was changed on disk, and there are changes here that aren't saved.");
                if ui.button("Take the file's").clicked() {
                    self.world.reload();
                }
                if ui.button("Keep mine").clicked() {
                    self.world.clash = false;
                }
            });
        }
        for said in &self.world.said {
            ui.label(RichText::new(said).small());
        }
    }

    /// What shows the middle of the map in the game.
    fn command(&self) -> String {
        let p = self.map.centre;
        let h = self.gen.shape(p.x, p.y).height;
        let file = short(&self.world.path);
        format!("cargo run --release -- --fresh --generation \"{file}\" --view \"{:.0},{:.0},{:.0},{:.0},{:.0},{:.0}\"", p.x - 60.0, h + 45.0, p.y - 60.0, p.x, h, p.y)
    }

    fn pages(&mut self, ui: &mut Ui) -> Option<Go> {
        ui.horizontal(|ui| Page::ALL.into_iter().for_each(|p| _ = ui.selectable_value(&mut self.page, p, format!("{p:?}"))));
        ui.horizontal(|ui| {
            ui.label(RichText::new("Counted round the start:").weak().small());
            egui::ComboBox::from_id_salt("side").selected_text(format!("{:.0} km", self.side / 1000.0)).width(70.0).show_ui(ui, |ui| {
                for side in [10_000.0, 20_000.0, 40_000.0, 80_000.0, 160_000.0] {
                    ui.selectable_value(&mut self.side, side, format!("{:.0} km", side / 1000.0));
                }
            });
            if self.counted != Some((self.version, self.side)) || self.census_worker.busy() {
                ui.spinner();
            }
        });
        ui.separator();
        let mut go = None;
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| match self.page {
            Page::Meetings => go = self.meetings.ui(ui, &self.gen, self.rules.as_ref(), self.census.as_ref()),
            Page::Climate => {
                let here = self.on_map.map(|(_, c)| c.climate);
                let place = self.climate.ui(ui, &self.gen, &mut self.world.value, &self.world.saved, self.rules.as_ref(), self.census.as_ref(), here);
                go = place.map(|p| Go { centre: p, line: [p - Vec2::X * 500.0, p + Vec2::X * 500.0] });
            }
            Page::Materials => self.material_page(ui),
        });
        go
    }

    fn material_page(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.label(RichText::new("materials.yaml").strong());
            let changed = self.looks.changed();
            if ui.add_enabled(changed, egui::Button::new("Save")).on_hover_text(self.looks.path.display().to_string()).clicked() {
                let path = self.looks.path.clone();
                self.looks.save(&path);
            }
            if ui.add_enabled(changed || self.looks.clash, egui::Button::new("Undo all")).on_hover_text("Back to what the file says").clicked() {
                self.looks.reload();
            }
            if changed {
                ui.colored_label(Color32::from_rgb(240, 180, 70), "not saved");
            }
        });
        if self.looks.clash {
            ui.colored_label(Color32::from_rgb(240, 120, 80), "The file was changed on disk: Undo all takes its values, Save writes over it.");
        }
        self.looks.said.iter().for_each(|s| _ = ui.label(RichText::new(s).small()));
        let palette = self.textures.palette(&self.looks.value);
        self.materials.ui(ui, &mut self.looks.value, &mut self.world.value, &self.world.saved, &self.textures, &palette, self.census.as_ref());
    }

    fn section(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Cut").strong());
            ui.checkbox(&mut self.cut.deep, "down to the caves");
            if self.map.line.is_some() && ui.button("Along the map's middle").on_hover_text("Instead of the line drawn").clicked() {
                self.map.line = None;
            }
            ui.label(RichText::new("Drag with the right button on the map for another line.").weak().small());
            if self.cut.busy() {
                ui.spinner();
            }
        });
        let palette = self.textures.palette(&self.looks.value);
        self.on_cut = self.cut.ui(ui, &self.gen, self.version, self.map.cut_line(), &palette);
    }

    fn middle(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            for shows in Shows::ALL {
                ui.selectable_value(&mut self.shows, shows, shows.name());
            }
            ui.separator();
            ui.checkbox(&mut self.shade, "shade");
            ui.add_enabled(self.shows == Shows::Biomes, egui::Checkbox::new(&mut self.soft, "blend")).on_hover_text("Colours run into each other as the biomes do");
            if ui.button("To the start").clicked() {
                (self.map.centre, self.map.line) = (self.gen.window_centre(), None);
            }
        });
        self.legend(ui);
        let tell = self.on_map.map_or("Drag to move, wheel to zoom. The pointer tells what is there.".to_string(), |(p, c)| {
            let Cell { height, slope, top, climate, trees, .. } = c;
            format!("{:.0}, {:.0}   {height:.0} up, slope {slope:.2}, {}   heat {:.2}, moisture {:.2}   trees {:.0}%   {}", p.x, p.y, name(top), climate.heat, climate.moist, trees * 100.0, shares(&c))
        });
        ui.label(RichText::new(tell).small());
        let palette = self.textures.palette(&self.looks.value);
        let style = Style { shows: self.shows, shade: self.shade, soft: self.soft, palette };
        let on = self.page == Page::Meetings;
        let places = if on { self.meetings.places(self.census.as_ref()) } else { &[] };
        let marks = Marks { places, chosen: self.meetings.place.and_then(|i| places.get(i).copied()), cut: self.on_cut };
        self.on_map = self.map.ui(ui, &self.gen, self.version, &style, &marks);
    }

    fn legend(&self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            let mut entry = |colour, text: String| {
                swatch(ui, colour);
                ui.label(RichText::new(text).small());
            };
            match self.shows {
                Shows::Biomes => Kind::ALL.iter().for_each(|k| entry(k.colour(), k.name().into())),
                Shows::Materials => {
                    let palette = self.textures.palette(&self.looks.value);
                    use atlas_voxel::Material::*;
                    [Grass, Dirt, Sand, Stone, Snow].into_iter().for_each(|m| entry(palette.of(m), name(m).into()));
                }
                shows => shows.ramp().into_iter().flatten().for_each(|(v, c)| entry(*c, v.to_string())),
            }
        });
    }
}

/// The look of the window: dark, so that the maps' colours stand out.
pub fn dress(ctx: &egui::Context) {
    ctx.set_visuals(egui::Visuals { panel_fill: rgb([32, 34, 38]), ..egui::Visuals::dark() });
    ctx.style_mut(|s| {
        s.spacing.slider_width = 105.0;
        s.spacing.item_spacing.y = 4.0;
    });
}
