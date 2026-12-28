//! The window run without a screen: its frames, with a pointer that is moved and pressed.

use std::time::{Duration, Instant};

use bevy_math::Vec2;
use eframe::egui::{self, pos2, vec2, Event, PointerButton, Pos2, Rect};

use crate::{
    app::{assets, dress, Lab, Page},
    paint::Shows,
};

struct Screen {
    ctx: egui::Context,
    lab: Lab,
    time: f64,
}

impl Screen {
    fn new() -> Screen {
        let ctx = egui::Context::default();
        dress(&ctx);
        let assets = assets();
        let lab = Lab::new(&ctx, &assets.join("world/generation.yaml"), &assets.join("textures/terrain/materials.yaml"));
        Screen { ctx, lab, time: 0.0 }
    }

    fn frame(&mut self, events: Vec<Event>) -> egui::FullOutput {
        self.time += 0.02;
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1500.0, 900.0))), time: Some(self.time), events, ..Default::default() };
        let lab = &mut self.lab;
        self.ctx.run(input, |ctx| lab.ui(ctx))
    }

    /// Frames until everything is worked out.
    fn settle(&mut self) {
        let from = Instant::now();
        loop {
            self.frame(vec![]);
            if self.lab.settled() {
                break;
            }
            assert!(from.elapsed() < Duration::from_secs(120), "never done");
            std::thread::sleep(Duration::from_millis(5));
        }
        self.frame(vec![]);
    }

    fn button(&mut self, at: Pos2, button: PointerButton, pressed: bool) {
        self.frame(vec![Event::PointerMoved(at), Event::PointerButton { pos: at, button, pressed, modifiers: Default::default() }]);
    }

    fn drag(&mut self, from: Pos2, to: Pos2, button: PointerButton) {
        self.frame(vec![Event::PointerMoved(from)]);
        self.button(from, button, true);
        self.frame(vec![Event::PointerMoved(from.lerp(to, 0.5))]);
        self.frame(vec![Event::PointerMoved(to)]);
        self.button(to, button, false);
    }

    /// Where this text is written.
    fn find(&mut self, text: &str) -> Pos2 {
        let out = self.frame(vec![]);
        let written = out.shapes.iter().find_map(|s| match &s.shape {
            egui::Shape::Text(t) if t.galley.text() == text => Some(t.visual_bounding_rect().center()),
            _ => None,
        });
        written.unwrap_or_else(|| panic!("nowhere: {text}"))
    }

    fn click(&mut self, text: &str) {
        let at = self.find(text);
        self.frame(vec![Event::PointerMoved(at)]);
        self.button(at, PointerButton::Primary, true);
        self.button(at, PointerButton::Primary, false);
    }
}

#[test]
fn the_window_works() {
    let files = ["world/generation.yaml", "textures/terrain/materials.yaml"].map(|f| assets().join(f));
    let before = files.clone().map(|f| std::fs::read_to_string(f).unwrap());
    let mut screen = Screen::new();
    screen.settle();
    for (page, shows) in Page::ALL.into_iter().cycle().zip(Shows::ALL) {
        (screen.lab.page, screen.lab.shows) = (page, shows);
        screen.frame(vec![]);
    }

    // The map is moved by dragging, and a line is drawn with the right button.
    let (middle, was) = (pos2(740.0, 350.0), screen.lab.map.centre);
    screen.drag(middle, middle + vec2(50.0, 20.0), PointerButton::Primary);
    assert_eq!(screen.lab.map.centre, was - Vec2::new(50.0, 20.0) * screen.lab.map.scale);
    screen.drag(middle, middle + vec2(80.0, 0.0), PointerButton::Secondary);
    let line = screen.lab.map.line.expect("a line");
    assert!((line[1] - line[0]).distance(Vec2::new(80.0 * screen.lab.map.scale, 0.0)) < 1.0, "{line:?}");
    // The wheel zooms about the pointer.
    let scale = screen.lab.map.scale;
    screen.frame(vec![Event::PointerMoved(middle), Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: vec2(0.0, 120.0), modifiers: Default::default() }]);
    (0..20).for_each(|_| _ = screen.frame(vec![]));
    assert!(screen.lab.map.scale < scale * 0.9);

    // A random seed is another world, not saved until asked, and gone again when undone.
    let seed = screen.lab.world.value.world.seed;
    screen.click("🎲 Random");
    assert_ne!(screen.lab.world.value.world.seed, seed);
    assert!(screen.lab.world.changed() && !screen.lab.settled());
    screen.settle();
    screen.click("Undo all");
    assert_eq!(screen.lab.world.value.world.seed, seed);

    // A layer put in, and out again.
    screen.click("ridges");
    assert_eq!(screen.lab.world.value.layers.len(), 1);
    assert!(!screen.lab.settled());
    screen.settle();
    screen.click("Remove");
    assert!(!screen.lab.world.changed());

    // A place where two biomes meet.
    screen.lab.page = Page::Meetings;
    screen.settle();
    screen.click("Go there");
    assert!(screen.lab.meetings.place == Some(0) && screen.lab.map.scale <= 2.5);
    screen.settle();
    assert_eq!(files.map(|f| std::fs::read_to_string(f).unwrap()), before, "nothing is written unasked");
}
