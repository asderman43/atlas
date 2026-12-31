//! The window: what is open, what was changed, and which picture has to be made again.

mod panels;
mod top;
mod view;

#[cfg(test)]
pub use view::shown;

use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use atlas_files::{generation, materials::{self, Look, NAMES}};
use atlas_voxel::CHANNELS;
use atlas_world::generator::{Params, WorldGen};
use bevy_math::Vec2;
use eframe::egui;

use crate::{
    census::{self, Census, CensusAsk},
    climate_view::ClimateView,
    controls::Controls,
    curve::Curves,
    cut_view::CutView,
    doc::{Doc, Format},
    kinds::Kind,
    layers_view,
    map::Cell,
    map_view::MapView,
    materials_view::MaterialsView,
    meet_view::{Go, Meetings},
    paint::{rgb, Shows},
    rules::{self, Rules},
    textures::Textures,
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
    pub cut: CutView,
    /// The layer the pictures show alone, by its name; never in the file.
    pub alone: Option<String>,
    /// Whether the button for the pictures of before is on.
    pub before: bool,
    /// Which of `views` this frame shows.
    showing: usize,
    /// The world the pictures are of: as it is here, and as the file has it.
    views: [view::Pictured; 2],
    pub shows: Shows,
    shade: bool,
    soft: bool,
    pub page: Page,
    controls: Controls,
    pub curves: Curves,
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
        let views = [&world.value, &world.saved].map(view::Pictured::new);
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
            alone: None,
            before: false,
            showing: 0,
            views,
            shows: Shows::Biomes,
            shade: true,
            soft: false,
            page: Page::Meetings,
            controls: Controls::default(),
            curves: Curves::new(ctx),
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
        self.counted == Some((self.version, self.side)) && !self.map.busy() && !self.cut.busy() && !self.curves.busy() && !self.census_worker.busy() && !self.rules_worker.busy()
    }

    /// The whole window, once a frame.
    pub fn ui(&mut self, ctx: &egui::Context) {
        self.world.look();
        self.looks.look();
        self.answers();
        egui::TopBottomPanel::top("top").show(ctx, |ui| self.top(ui));
        self.showing = self.which(ctx);
        egui::SidePanel::left("settings").default_width(355.0).show(ctx, |ui| {
            egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                layers_view::ui(ui, &mut self.world.value, &self.world.saved, &self.curves, &mut self.alone);
                self.controls.ui(ui, &mut self.world.value, &self.world.saved);
            });
        });
        let mut go = None;
        egui::SidePanel::right("pages").default_width(385.0).show(ctx, |ui| go = self.pages(ui));
        // (After all that changes the values, and before the pictures are asked for.)
        self.follow();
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
        self.curves.answers();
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
        if let Some(area) = self.map.area() {
            self.curves.ask(&self.gen, &self.world.value, area);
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
}

/// The look of the window: dark, so that the maps' colours stand out.
pub fn dress(ctx: &egui::Context) {
    ctx.set_visuals(egui::Visuals { panel_fill: rgb([32, 34, 38]), ..egui::Visuals::dark() });
    ctx.style_mut(|s| {
        s.spacing.slider_width = 105.0;
        s.spacing.item_spacing.y = 4.0;
    });
}
