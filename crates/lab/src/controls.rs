//! The settings: a control for each row of the generator's table (`params::ROWS`), so that a new
//! value there is a new control here.

use atlas_world::generator::{params::{Row, ROWS, SECTIONS}, Params};
use eframe::egui::{self, vec2, Color32, DragValue, RichText, Slider, Ui};

/// What a row takes.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Takes {
    Switch,
    Whole(u32, u32),
    Number(f32, f32),
    Pair(f32, f32),
}

/// By the row's range, and how its value is written.
fn takes(row: &Row, value: &str) -> Takes {
    let (lo, hi) = row.range.split_once(" to ").unwrap_or(("0", "1"));
    if matches!(value, "on" | "off") {
        Takes::Switch
    } else if let (Ok(lo), Ok(hi)) = (lo.parse(), hi.parse()) {
        Takes::Whole(lo, hi)
    } else {
        let [lo, hi] = [lo, hi].map(|v| v.parse().unwrap_or(0.0));
        if value.contains(',') { Takes::Pair(lo, hi) } else { Takes::Number(lo, hi) }
    }
}

/// `v` with no more digits than a slider means: four that count.
pub fn tidy(v: f32, lo: f32, hi: f32) -> f32 {
    let size = v.abs().max((hi - lo) * 0.01).max(1e-6);
    let step = 10f64.powi(size.log10().floor() as i32 - 3);
    // (By a division, so that 0.35 is 0.35 and not 0.35000002.)
    let rounded = if step < 1.0 { (v as f64 / step).round() / (1.0 / step).round() } else { (v as f64 / step).round() * step };
    (rounded as f32).clamp(lo, hi)
}

/// Which rows are shown: those with this in their name, section or help.
#[derive(Default)]
pub struct Controls {
    pub find: String,
    pub explain: bool,
}

/// The seed has its place at the top of the window.
const ELSEWHERE: [&str; 1] = ["world.seed"];

fn full_name(row: &Row) -> String {
    format!("{}.{}", row.section, row.name)
}

impl Controls {
    /// Every section with its rows. `saved` are the file's values: what differs is marked.
    pub fn ui(&mut self, ui: &mut Ui, params: &mut Params, saved: &Params) {
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut self.find).hint_text("find a setting").desired_width(150.0));
            if ui.add_enabled(!self.find.is_empty(), egui::Button::new("x")).clicked() {
                self.find.clear();
            }
            ui.checkbox(&mut self.explain, "explain").on_hover_text("Show what each setting does under it");
        });
        let find = self.find.to_lowercase();
        for (section, about) in SECTIONS {
            let rows: Vec<&Row> = ROWS.iter().filter(|r| r.section == *section && !ELSEWHERE.contains(&full_name(r).as_str())).filter(|r| full_name(r).contains(&find) || r.help.to_lowercase().contains(&find)).collect();
            if rows.is_empty() {
                continue;
            }
            let changed = rows.iter().filter(|r| (r.get)(params) != (r.get)(saved)).count();
            let title = if changed > 0 { format!("{section} ({changed} changed)") } else { section.to_string() };
            egui::CollapsingHeader::new(RichText::new(title).strong()).id_salt(section).default_open(*section == "land").open((!find.is_empty()).then_some(true)).show(ui, |ui| {
                ui.label(RichText::new(about.trim()).weak().small());
                for row in rows {
                    control(ui, row, params, saved, self.explain);
                }
            });
        }
    }
}

/// The rows of these names (`section.name`), for a page about them.
pub fn some(ui: &mut Ui, names: &[&str], params: &mut Params, saved: &Params) {
    for row in names.iter().filter_map(|n| ROWS.iter().find(|r| full_name(r) == *n)) {
        control(ui, row, params, saved, false);
    }
}

/// A line with its name at the left, which tells `about`, and what `add` puts beside it.
pub fn titled<T>(ui: &mut Ui, name: impl Into<RichText>, about: &str, add: impl FnOnce(&mut Ui) -> T) -> T {
    ui.horizontal(|ui| {
        ui.allocate_ui_with_layout(vec2(112.0, 18.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
            ui.set_min_width(112.0);
            ui.add(egui::Label::new(name.into()).truncate()).on_hover_text(about);
        });
        add(ui)
    })
    .inner
}

fn control(ui: &mut Ui, row: &Row, params: &mut Params, saved: &Params, explain: bool) {
    let value = (row.get)(params);
    let default = (row.get)(&Params::default());
    let mut new = None;
    let mut name = RichText::new(row.name.replace('_', " "));
    if value != (row.get)(saved) {
        name = name.strong().color(Color32::from_rgb(240, 180, 70));
    }
    let about = format!("{}\n\nFrom {}. Default: {default}. In the file: {}", row.help, row.range, (row.get)(saved));
    titled(ui, name, &about, |ui| {
        new = editor(ui, takes(row, &value), &value);
        if ui.add_enabled(value != default, egui::Button::new("⟲").small()).on_hover_text(format!("Back to the default, {default}")).clicked() {
            new = Some(default.clone());
        }
    });
    if explain {
        ui.label(RichText::new(row.help).weak().small());
    }
    if let Some(Err(e)) = new.map(|text| (row.set)(params, &text)) {
        ui.colored_label(Color32::from_rgb(230, 90, 80), e);
    }
}

/// The value's widget; the new value's text if it was changed.
fn editor(ui: &mut Ui, takes: Takes, value: &str) -> Option<String> {
    match takes {
        Takes::Switch => {
            let mut on = value == "on";
            ui.checkbox(&mut on, "").changed().then(|| if on { "on" } else { "off" }.to_string())
        }
        Takes::Whole(lo, hi) => {
            let mut v: u32 = value.parse().unwrap_or(lo);
            ui.add(Slider::new(&mut v, lo..=hi)).changed().then(|| v.to_string())
        }
        Takes::Number(lo, hi) => {
            let mut v: f32 = value.parse().unwrap_or(lo);
            // Sizes over a wide range: each doubling as far as the next.
            let sizes = lo > 0.0 && hi / lo >= 40.0;
            ui.add(Slider::new(&mut v, lo..=hi).logarithmic(sizes).max_decimals(4)).changed().then(|| tidy(v, lo, hi).to_string())
        }
        Takes::Pair(lo, hi) => {
            let (a, b) = value.split_once(',')?;
            let (mut a, mut b): (f32, f32) = (a.trim().parse().ok()?, b.trim().parse().ok()?);
            // One never passes the other.
            let (rises, least) = (a < b, (hi - lo) * 2e-4);
            let (of_a, of_b) = if rises { (lo..=b - least, a + least..=hi) } else { (b + least..=hi, lo..=a - least) };
            let speed = ((hi - lo) as f64 / 600.0).min((a.abs().max(b.abs()) as f64 / 60.0).max((hi - lo) as f64 / 5000.0));
            let one = ui.add(DragValue::new(&mut a).range(of_a).speed(speed).max_decimals(4)).changed();
            ui.label(if rises { "<" } else { ">" });
            let two = ui.add(DragValue::new(&mut b).range(of_b).speed(speed).max_decimals(4)).changed();
            (one || two).then(|| format!("{}, {}", tidy(a, lo, hi), tidy(b, lo, hi)))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_row_has_a_control_of_its_range() {
        for row in ROWS {
            let value = (row.get)(&Params::default());
            match takes(row, &value) {
                Takes::Whole(lo, hi) => assert!(lo < hi, "{}", full_name(row)),
                Takes::Number(lo, hi) | Takes::Pair(lo, hi) => {
                    assert!(lo < hi, "{}", full_name(row));
                    // A slider's ends will do, and tidying a default changes nothing.
                    let mut params = Params::default();
                    if let Takes::Number(..) = takes(row, &value) {
                        [lo, hi].iter().for_each(|v| (row.set)(&mut params, &v.to_string()).unwrap());
                        let v: f32 = value.parse().unwrap();
                        assert_eq!(tidy(v, lo, hi), v, "{}", full_name(row));
                    }
                }
                Takes::Switch => {}
            }
        }
    }

    #[test]
    fn numbers_stay_short() {
        assert_eq!(tidy(0.35000002, 0.0, 1.0).to_string(), "0.35");
        assert_eq!(tidy(8.123_457, 0.0, 40.0).to_string(), "8.123");
        assert_eq!(tidy(5_234.567, 300.0, 100_000.0).to_string(), "5235");
        assert_eq!(tidy(0.0, 0.0, 40.0), 0.0);
    }
}
