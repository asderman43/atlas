//! The command line: which file, what to show at the start, and a picture of the window for a
//! script.

use std::path::PathBuf;

use bevy_math::Vec2;
use eframe::egui;

use crate::{
    app::{Lab, Page},
    kinds::Kind,
    paint::Shows,
};

pub const HELP: &str = "atlas-lab [FILE]          the settings' file (assets/world/generation.yaml)
  --at X,Z                the middle of the map
  --scale N               units a point of the screen
  --show WHAT             biomes, materials, height, slope, heat, moisture or trees
  --page NAME             meetings, climate or materials
  --pair A,B              go to where these biomes meet, such as savanna,desert
  --seed N                another seed than the file's
  --size WxH              the window's
  --alone NAME            only the layer of that name, on flat land
  --before                the file's values (of use with --seed)
  --true-scale            the cut's heights as long as its widths
  --shot FILE.png         a picture of the window once all is worked out, then exit";

/// What the command line asks for.
#[derive(Clone, Debug)]
pub struct Shot {
    pub file: Option<PathBuf>,
    pub size: [f32; 2],
    at: Option<Vec2>,
    scale: Option<f32>,
    show: Option<Shows>,
    page: Option<Page>,
    pair: Option<(Kind, Kind)>,
    seed: Option<u32>,
    alone: Option<String>,
    before: bool,
    true_scale: bool,
    shot: Option<PathBuf>,
    /// Frames since all was worked out.
    calm: u32,
}

/// The one of `all` called so.
fn called<T: Copy + std::fmt::Debug>(name: &str, all: &[T]) -> Result<T, String> {
    let found = all.iter().find(|t| format!("{t:?}").eq_ignore_ascii_case(name));
    found.copied().ok_or_else(|| format!("no {name}; there are {all:?}"))
}

fn two<T: std::str::FromStr>(text: &str, by: char) -> Result<[T; 2], String> {
    let pair = text.split_once(by).and_then(|(a, b)| Some([a.trim().parse().ok()?, b.trim().parse().ok()?]));
    pair.ok_or_else(|| format!("expected two values with {by} between, not {text}"))
}

impl Shot {
    pub fn parse(args: impl IntoIterator<Item = String>) -> Result<Shot, String> {
        let mut out = Shot { file: None, size: [1600.0, 980.0], at: None, scale: None, show: None, page: None, pair: None, seed: None, alone: None, before: false, true_scale: false, shot: None, calm: 0 };
        let mut args = args.into_iter();
        while let Some(arg) = args.next() {
            if !arg.starts_with("--") {
                out.file = Some(arg.into());
                continue;
            }
            // (The two without a value.)
            match arg.as_str() {
                "--before" => {
                    out.before = true;
                    continue;
                }
                "--true-scale" => {
                    out.true_scale = true;
                    continue;
                }
                _ => {}
            }
            let value = args.next().ok_or(format!("{arg} needs a value"))?;
            match arg.as_str() {
                "--at" => out.at = Some(two(&value, ',')?.into()),
                "--scale" => out.scale = Some(value.parse().map_err(|_| "--scale needs a number")?),
                "--show" => out.show = Some(called(&value, &Shows::ALL)?),
                "--page" => out.page = Some(called(&value, &Page::ALL)?),
                "--pair" => {
                    let [a, b] = two::<String>(&value, ',')?;
                    out.pair = Some((called(&a, &Kind::ALL)?, called(&b, &Kind::ALL)?));
                }
                "--seed" => out.seed = Some(value.parse().map_err(|_| "--seed needs a whole number")?),
                "--alone" => out.alone = Some(value),
                "--size" => out.size = two(&value, 'x')?,
                "--shot" => out.shot = Some(value.into()),
                _ => return Err(format!("unknown option {arg}")),
            }
        }
        Ok(out)
    }

    /// Sets the window up as asked.
    pub fn before(&self, lab: &mut Lab) {
        self.at.into_iter().for_each(|p| lab.map.centre = p);
        self.scale.into_iter().for_each(|s| lab.map.scale = s);
        self.show.into_iter().for_each(|s| lab.shows = s);
        self.page.into_iter().for_each(|p| lab.page = p);
        self.pair.into_iter().for_each(|p| lab.meetings.pair = p);
        self.seed.into_iter().for_each(|s| lab.world.value.world.seed = s);
        if let Some(name) = &self.alone {
            if lab.world.value.layers.iter().all(|l| l.name != *name) {
                eprintln!("--alone: the file has no layer {name}");
            }
            lab.alone = Some(name.clone());
        }
        lab.before = self.before;
        lab.cut.true_scale = self.true_scale;
    }

    /// After each frame: goes to the pair's place once it is known, and takes the picture.
    pub fn after(&mut self, ctx: &egui::Context, lab: &mut Lab) {
        if !lab.settled() {
            self.calm = 0;
            return;
        }
        if self.pair.take().is_some() {
            lab.meet(0);
            // (Closer than that only if it was asked for.)
            self.scale.into_iter().for_each(|s| lab.map.scale = s);
            return ctx.request_repaint();
        }
        let Some(file) = &self.shot else { return };
        let taken = ctx.input(|i| i.events.iter().find_map(|e| if let egui::Event::Screenshot { image, .. } = e { Some(image.clone()) } else { None }));
        if let Some(image) = taken {
            let pixels: Vec<u8> = image.pixels.iter().flat_map(|p| [p.r(), p.g(), p.b()]).collect();
            let saved = image::save_buffer(file, &pixels, image.size[0] as u32, image.size[1] as u32, image::ColorType::Rgb8);
            if let Err(e) = saved {
                eprintln!("{}: {e}", file.display());
            }
            return ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        self.calm += 1;
        if self.calm == 5 {
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
        }
        ctx.request_repaint();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_line_is_read_or_refused() {
        let parse = |line: &str| Shot::parse(line.split(' ').map(String::from));
        let shot = parse("my.yaml --at 10,-20.5 --show heat --pair Desert,savanna --page climate").unwrap();
        assert_eq!((shot.file, shot.at, shot.show, shot.page, shot.pair), (Some("my.yaml".into()), Some(Vec2::new(10.0, -20.5)), Some(Shows::Heat), Some(Page::Climate), Some((Kind::Desert, Kind::Savanna))));
        let shot = parse("--before --alone cliffs --true-scale my.yaml").unwrap();
        assert_eq!((shot.before, shot.alone, shot.true_scale, shot.file), (true, Some("cliffs".into()), true, Some("my.yaml".into())));
        for bad in ["--alone", "--at 10", "--show lava", "--what 1", "--pair desert"] {
            assert!(parse(bad).is_err(), "{bad}");
        }
    }
}
