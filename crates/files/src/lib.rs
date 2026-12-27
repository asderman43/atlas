//! The YAML files a world is made by, for the game and for the lab: read, checked against the
//! tables, and written back.
//!
//! - [`generation`], `assets/world/generation.yaml`, into the generator's `Params`;
//! - [`materials`], `assets/textures/terrain/materials.yaml`;
//! - [`nested`], YAML with a table in each line, as both have it.
//!
//! What a file says never stops a program: a value that won't do is a warning with its line, and
//! the default. No engine here, and no log: whoever reads says the warnings.

pub mod generation;
pub mod materials;
pub mod nested;

/// One `name: value` line of a file.
#[derive(Debug, PartialEq)]
pub struct Line {
    pub at: usize,
    pub name: String,
    pub value: String,
}

/// `on`, `true`, `yes` or their opposites.
pub fn on_off(v: &str) -> Option<bool> {
    match v.trim().to_ascii_lowercase().as_str() {
        "on" | "true" | "yes" => Some(true),
        "off" | "false" | "no" => Some(false),
        _ => None,
    }
}

/// `text` as YAML reads it back, in quotes if it holds what could mean something else.
fn word(text: &str) -> String {
    let plain = text.chars().all(|c| c.is_ascii_alphanumeric() || "_-".contains(c)) && text.starts_with(|c: char| c.is_ascii_alphabetic());
    if plain { text.into() } else { format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\"")) }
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
