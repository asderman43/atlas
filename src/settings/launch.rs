//! The launch options: `--name value`, `--name=value` or a bare `--switch`,
//! read against the table, and `--help` made from it.
//!
//! Strict, unlike the files: whoever typed it is there to read the message.

use super::options::{by_name, on_off, Group, Old, Opt, OPTIONS};

/// What a command line asks for.
#[derive(Debug, PartialEq)]
pub enum Launch {
    /// Play, with these values by option name.
    Run(Vec<(&'static str, String)>),
    /// Print this and end.
    Print(String),
}

/// Reads the arguments after the program's name.
pub fn parse(args: impl IntoIterator<Item = String>) -> Result<Launch, String> {
    let mut args = args.into_iter().peekable();
    let mut values: Vec<(&'static str, String)> = Vec::new();
    while let Some(arg) = args.next() {
        if arg == "--help" || arg == "-h" {
            return Ok(Launch::Print(help()));
        }
        if arg == "--version" || arg == "-V" {
            return Ok(Launch::Print(format!("atlas {}", env!("CARGO_PKG_VERSION"))));
        }
        let Some(given) = arg.strip_prefix("--") else {
            return Err(format!("\"{arg}\" is not an option: they start with --. In PowerShell a list needs quotes: --view \"1,2,3,4,5,6\""));
        };
        let (name, mut value) = match given.split_once('=') {
            Some((name, value)) => (name, Some(value.to_string())),
            None => (given, None),
        };
        let Some(option) = by_name(name) else {
            // The old names count too: --novsync leads to --vsync.
            let old = |o: &Opt| o.old.name().map(|v| (v.trim_start_matches("ATLAS_").to_ascii_lowercase().replace('_', "-"), example(o)));
            let near = nearest(name, OPTIONS.iter().flat_map(|o| [Some((o.name.to_string(), format!("--{}", o.name))), old(o)]).flatten());
            return Err(format!("unknown option --{name}{}", near.map_or(String::new(), |n| format!("; did you mean {n}?"))));
        };
        if option.is_switch() {
            // A switch takes a value only with `=`, so what follows it is never swallowed.
            value.get_or_insert_with(|| "on".into());
        } else if value.is_none() {
            // Not another option; a value may start with one dash (-12,40,...).
            value = args.next_if(|v| !v.starts_with("--"));
        }
        let Some(value) = value else {
            return Err(format!("--{name} needs a value: {}", option.takes));
        };
        (option.check)(&value).map_err(|expected| format!("--{name}: \"{value}\" won't do: {expected}"))?;
        if values.iter().any(|(n, _)| *n == option.name) {
            return Err(format!("--{name} is there twice"));
        }
        values.push((option.name, value));
    }
    Ok(Launch::Run(values))
}

/// How an option is written to do what its old variable did.
pub fn example(o: &Opt) -> String {
    match o.old {
        Old::Off(_) => format!("--{} off", o.name),
        _ if o.is_switch() => format!("--{}", o.name),
        _ => format!("--{} {}", o.name, o.takes),
    }
}

pub fn help() -> String {
    let mut out = String::from(
        "atlas: a generated voxel world to fly through and dig.\n\nUsage: atlas [options]      (cargo run -- [options])\n\n\
         An option here counts more than the same one in data/config, where every\n\
         option of the first three groups can be set for good (fps-cap is fps_cap there).\n",
    );
    for group in Group::ALL {
        out += &format!("\n{}:\n", group.title());
        for o in OPTIONS.iter().filter(|o| o.group == group) {
            let left = if o.is_switch() { format!("--{}", o.name) } else { format!("--{} {}", o.name, o.takes) };
            let default = if group.file().is_some() { format!(" [{}]", o.default) } else { String::new() };
            out += &format!("  {left:<36} {}{default}\n", o.help);
        }
    }
    out + "\nOther:\n  --help, -h                           This list.\n  --version, -V                        The version.\n"
}

/// The candidate nearest to what was typed, if one is near enough to be meant: each is what to
/// compare with and what to say.
pub fn nearest(typed: &str, candidates: impl IntoIterator<Item = (String, String)>) -> Option<String> {
    let far = (typed.chars().count() / 3).max(2);
    let best = candidates.into_iter().map(|(name, say)| (distance(typed, &name), say)).min_by_key(|(d, _)| *d)?;
    (best.0 <= far).then_some(best.1)
}

/// Letters to put in, take out, change or swap with the next to get from `a` to `b`.
fn distance(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let mut d = vec![vec![0usize; b.len() + 1]; a.len() + 1];
    for i in 0..=a.len() {
        for j in 0..=b.len() {
            d[i][j] = if i == 0 || j == 0 {
                i + j
            } else {
                let mut least = (d[i - 1][j] + 1).min(d[i][j - 1] + 1).min(d[i - 1][j - 1] + (a[i - 1] != b[j - 1]) as usize);
                if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                    least = least.min(d[i - 2][j - 2] + 1);
                }
                least
            };
        }
    }
    d[a.len()][b.len()]
}

/// An option's value as its old variable would hold it: `None` where the variable would be
/// missing (a switch that is off, `vsync` on).
pub fn as_old(o: &Opt, value: &str) -> Option<String> {
    if !o.is_on_off() {
        return Some(value.to_string());
    }
    let off_when_there = matches!(o.old, Old::Off(_));
    (on_off(value)? != off_when_there).then(|| "1".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(args: &[&str]) -> Result<Launch, String> {
        parse(args.iter().map(|s| s.to_string()))
    }

    #[test]
    fn values_come_with_a_space_or_an_equals_sign() {
        let expected = Launch::Run(vec![("view", "-1,2,3,4,5,6".into()), ("fps-cap", "60".into()), ("fresh", "on".into()), ("vsync", "off".into())]);
        assert_eq!(read(&["--view", "-1,2,3,4,5,6", "--fps-cap=60", "--fresh", "--vsync", "off"]), Ok(expected));
        assert_eq!(read(&[]), Ok(Launch::Run(vec![])));
    }

    #[test]
    fn mistakes_say_what_is_meant() {
        for (args, said) in [
            (&["--fps-cpa", "60"][..], "did you mean --fps-cap?"),
            (&["--novsync"], "did you mean --vsync off?"),
            (&["--screenshot-secs", "3"], "did you mean --screenshot-after SECONDS?"),
            (&["--fps-cap", "fast"], "\"fast\" won't do: expected a number from 0 up"),
            (&["--fps-cap", "NaN"], "won't do"),
            (&["--fps-cap"], "needs a value"),
            (&["--save", "--fresh"], "--save needs a value"),
            (&["--view", "1,2"], "expected 6 numbers"),
            (&["--view", "1", "2", "3"], "expected 6 numbers"),
            (&["60"], "In PowerShell"),
            (&["--fresh=maybe"], "expected on or off"),
            (&["--fps-cap", "1", "--fps-cap", "2"], "twice"),
            (&["--key-dig", "Escape"], "expected a key"),
        ] {
            let e = read(args).unwrap_err();
            assert!(e.contains(said), "{args:?} said: {e}");
        }
        let far = read(&["--wholly-other"]).unwrap_err();
        assert!(!far.contains("did you mean"), "{far}");
    }

    #[test]
    fn help_names_every_option() {
        let Ok(Launch::Print(help)) = read(&["--fresh", "--help"]) else { panic!("no help") };
        for o in OPTIONS {
            assert!(help.contains(&format!("--{}", o.name)), "{}", o.name);
        }
    }
}
