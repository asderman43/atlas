//! Where the settings come from: launch options, the old `ATLAS_*` variables,
//! the files in `data/config/`, defaults, the first that says something wins.
//!
//! `main` calls [`launch`] once, before anything asks for
//! `dev::config::config()`. What there is to tell (old variables, bad lines in
//! files) is kept for [`report`], since the log isn't there yet.

pub mod files;
pub mod generation;
pub mod keys;
pub mod launch;
pub mod nested;
pub mod options;

use std::{path::{Path, PathBuf}, sync::Mutex};

use bevy::log::{info, warn};

use crate::dev::config::Config;
use launch::Launch;
use options::{by_name, by_old, OPTIONS};

/// Where saves and config are kept, unless `--data` says otherwise.
pub const DATA: &str = "data";

/// What each source says.
pub struct Sources<Var: Fn(&str) -> Option<String>> {
    /// Values by option name.
    pub launch: Vec<(&'static str, String)>,
    /// The environment, or a test's.
    pub var: Var,
    /// Values by option name, checked.
    pub file: Vec<(&'static str, String)>,
}

impl<Var: Fn(&str) -> Option<String>> Sources<Var> {
    /// What `Config` asks for: by the variable's name, or the option's for one that never had a
    /// variable. In the form the variable has (`ATLAS_NOVSYNC` is there or not).
    pub fn get(&self, asked: &str) -> Option<String> {
        let Some(option) = by_old(asked).or_else(|| by_name(asked)) else {
            // A variable without a row yet still works.
            return (self.var)(asked);
        };
        let of = |values: &[(&'static str, String)]| values.iter().find(|(n, _)| *n == option.name).map(|(_, v)| v.clone());
        if let Some(value) = of(&self.launch) {
            return launch::as_old(option, &value);
        }
        if let Some(value) = option.old.name().and_then(&self.var) {
            return Some(value);
        }
        launch::as_old(option, &of(&self.file)?)
    }

    /// Whether a launch option or variable asks for this option.
    fn asked_for(&self, name: &str) -> bool {
        self.launch.iter().any(|(n, _)| *n == name) || by_name(name).and_then(|o| o.old.name()).is_some_and(|v| (self.var)(v).is_some())
    }

    /// Whether `data/config` is left alone: a screenshot or replay without `--data`. Its picture
    /// and times shouldn't hang on the settings of whoever's machine it is, nor should it write there.
    fn without_files(&self) -> bool {
        (self.asked_for("screenshot") || self.asked_for("replay")) && !self.asked_for("data")
    }

    fn data(&self) -> PathBuf {
        self.launch.iter().find(|(n, _)| *n == "data").map_or(DATA.into(), |(_, v)| v.into())
    }

    /// Reads the config files, unless this run leaves them alone.
    fn read_files(&mut self) -> Vec<String> {
        if self.without_files() {
            return Vec::new();
        }
        let (values, warnings) = files::read_all(&config_dir(&self.data()));
        self.file = values;
        warnings
    }
}

/// The config files' folder in the data folder.
pub fn config_dir(data: &Path) -> PathBuf {
    data.join("config")
}

/// Lines for [`report`]: whether it is a warning, and what.
static TO_TELL: Mutex<Vec<(bool, String)>> = Mutex::new(Vec::new());

/// Reads this run's settings. `Ok(None)`: play. `Ok(Some(text))`: print it and end. `Err`: a
/// launch option that won't do.
pub fn launch(args: impl IntoIterator<Item = std::ffi::OsString>) -> Result<Option<String>, String> {
    let args: Vec<String> = args.into_iter().map(|a| a.into_string().map_err(|a| format!("{a:?} is not UTF-8 text"))).collect::<Result<_, _>>()?;
    let launch = match launch::parse(args)? {
        Launch::Print(text) => return Ok(Some(text)),
        Launch::Run(launch) => launch,
    };
    let mut sources = Sources { launch, var: |name: &str| std::env::var(name).ok(), file: Vec::new() };
    let mut tell = old_variables(sources.var);
    tell.extend(sources.read_files().into_iter().map(|w| (true, w)));
    let (config, warnings) = Config::from_sources(&sources);
    tell.extend(warnings.into_iter().map(|w| (true, w)));
    crate::dev::config::set(config);
    TO_TELL.lock().unwrap().extend(tell);
    Ok(None)
}

/// Each old variable that is set: what to use instead, and whether its value looks wrong.
fn old_variables(var: impl Fn(&str) -> Option<String>) -> Vec<(bool, String)> {
    let mut out = Vec::new();
    for option in OPTIONS {
        let Some((name, value)) = option.old.name().and_then(|n| Some((n, var(n)?))) else { continue };
        out.push((false, format!("{name} is set: use the launch option {} instead", launch::example(option))));
        if !option.is_on_off() {
            if let Err(expected) = (option.check)(&value) {
                out.push((true, format!("{name}=\"{value}\" may not do what you want: {expected}")));
            }
        }
    }
    out
}

/// Logs what reading the settings had to say, once there is a log.
pub fn report() {
    for (warning, line) in TO_TELL.lock().unwrap().drain(..) {
        if warning {
            warn!("{line}");
        } else {
            info!("{line}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Under one a frame would wait for seconds, or for longer than a wait can be.
    #[test]
    fn a_frame_cap_is_none_or_one_and_up() {
        let check = options::by_name("fps-cap").unwrap().check;
        for good in ["0", "1", "59.9", "80", "1e9"] {
            assert_eq!(check(good), Ok(()), "{good}");
        }
        for bad in ["0.5", "1e-30", "1e-44", "-1", "inf", "NaN"] {
            assert!(check(bad).is_err(), "{bad}");
        }
    }

    fn sources<'a>(launch: &'a [(&'static str, &str)], vars: &'a [(&str, &str)], file: &'a [(&'static str, &str)]) -> Sources<impl Fn(&str) -> Option<String> + 'a> {
        let own = |v: &[(&'static str, &str)]| v.iter().map(|(n, v)| (*n, v.to_string())).collect();
        Sources { launch: own(launch), var: |name| vars.iter().find(|(n, _)| *n == name).map(|(_, v)| v.to_string()), file: own(file) }
    }

    #[test]
    fn a_launch_option_beats_a_variable_beats_a_file_beats_the_default() {
        let cap = |launch: &[(&'static str, &str)], vars: &[(&str, &str)], file: &[(&'static str, &str)]| Config::from_sources(&sources(launch, vars, file)).0.fps_cap;
        let (l, v, f) = (&[("fps-cap", "30")][..], &[("ATLAS_FPS_CAP", "40")][..], &[("fps-cap", "50")][..]);
        assert_eq!(cap(l, v, f), Some(30.0));
        assert_eq!(cap(&[], v, f), Some(40.0));
        assert_eq!(cap(&[], &[], f), Some(50.0));
        assert_eq!(cap(&[], &[], &[]), Some(crate::dev::config::FPS_CAP));
        assert_eq!(cap(&[("fps-cap", "0")], v, f), None);
    }

    #[test]
    fn the_view_distance_is_2_to_12_km_and_8_unless_said() {
        let option = options::by_name("view-distance").unwrap();
        for good in ["2", "4.8", "8", "12"] {
            assert_eq!((option.check)(good), Ok(()), "{good}");
        }
        for bad in ["1.9", "12.1", "0", "-8", "8000", "NaN", "far", ""] {
            assert!((option.check)(bad).is_err(), "{bad}");
        }
        let view = |launch: &[(&'static str, &str)], file: &[(&'static str, &str)]| Config::from_sources(&sources(launch, &[], file)).0.view_distance;
        assert_eq!(view(&[], &[]), atlas_world::lod::VIEW);
        assert_eq!(view(&[], &[("view-distance", option.default)]), atlas_world::lod::VIEW);
        assert_eq!(view(&[], &[("view-distance", "4.5")]), 4500.0);
        assert_eq!(view(&[("view-distance", "12")], &[("view-distance", "4.5")]), 12_000.0);
    }

    #[test]
    fn on_and_off_reach_through_the_layers_too() {
        let novsync = |launch: &[(&'static str, &str)], vars: &[(&str, &str)], file: &[(&'static str, &str)]| Config::from_sources(&sources(launch, vars, file)).0.novsync;
        assert!(!novsync(&[], &[], &[]));
        assert!(novsync(&[], &[], &[("vsync", "off")]));
        assert!(novsync(&[], &[("ATLAS_NOVSYNC", "1")], &[("vsync", "on")]));
        assert!(!novsync(&[("vsync", "on")], &[("ATLAS_NOVSYNC", "1")], &[("vsync", "off")]));
        assert!(!Config::from_sources(&sources(&[("fresh", "off")], &[("ATLAS_FRESH", "1")], &[])).0.fresh);
    }

    /// What `Config` asks for and what the table has are the same: a variable added in one
    /// without the other shows here.
    #[test]
    fn every_setting_asked_for_is_an_option_and_the_other_way_round() {
        let asked = std::cell::RefCell::new(std::collections::BTreeSet::new());
        Config::from_vars(|name| {
            asked.borrow_mut().insert(name.to_string());
            None
        });
        let asked = asked.into_inner();
        for name in &asked {
            assert!(by_old(name).or(by_name(name)).is_some(), "{name} has no row in src/settings/options.rs: it can't be given at launch");
        }
        for o in OPTIONS {
            assert!(asked.contains(o.old.name().unwrap_or(o.name)), "--{} is read by nothing", o.name);
        }
    }

    /// The defaults in the files are those of a game without files.
    #[test]
    fn the_files_defaults_change_nothing() {
        let file: Vec<(&'static str, &str)> = OPTIONS.iter().filter(|o| o.group.file().is_some()).map(|o| (o.name, o.default)).collect();
        let (mut with, warnings) = Config::from_sources(&sources(&[], &[], &file));
        assert!(warnings.is_empty(), "{warnings:?}");
        // 2 is Bevy's own default.
        assert_eq!(with.frame_latency.take(), Some(2));
        assert_eq!(format!("{with:?}"), format!("{:?}", Config::from_sources(&sources(&[], &[], &[])).0));
    }

    #[test]
    fn scripted_runs_leave_the_config_files_alone() {
        assert!(!sources(&[], &[], &[]).without_files());
        assert!(sources(&[("screenshot", "x.png")], &[], &[]).without_files());
        assert!(sources(&[], &[("ATLAS_REPLAY", "x")], &[]).without_files());
        assert!(!sources(&[("screenshot", "x.png"), ("data", "d")], &[], &[]).without_files());
    }

    #[test]
    fn old_variables_say_what_to_use_and_bad_ones_warn() {
        let vars = |name: &str| match name {
            "ATLAS_NOVSYNC" => Some("1".to_string()),
            "ATLAS_VIEW" => Some("1,2".to_string()),
            _ => None,
        };
        let told = old_variables(vars);
        assert_eq!(told.len(), 3, "{told:?}");
        assert!(told.iter().any(|(w, l)| !w && l.contains("--vsync off")) && told.iter().any(|(w, l)| *w && l.contains("ATLAS_VIEW")), "{told:?}");
    }
}
