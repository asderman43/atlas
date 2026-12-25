//! Key bindings: the player's keys turned into the game's own as they come in.
//!
//! Everywhere else the game asks for an action by its **default** key (dig is
//! `KeyE`). [`Bindings::pressed_as`] says which of those a key stands for, and
//! [`translate`] changes the key events before Bevy counts them. So a new
//! binding changes no other code, and scripted presses and recordings mean the
//! same whatever is bound. What must show the player's own key asks
//! [`Bindings::label`].

use bevy::{input::keyboard::{KeyboardInput, NativeKeyCode}, prelude::*};

use super::options::{Group, OPTIONS};
use crate::dev::{config::config, console::Console};

/// Keys that can be bound besides letters, digits and F1 to F12. `Shift`, `Ctrl` and
/// `Alt` are both keys of that name. Escape, Enter, Backspace and the console's key are not here:
/// they always do what they do.
const NAMED: [(&str, &[KeyCode]); 14] = [
    ("Space", &[KeyCode::Space]),
    ("Shift", &[KeyCode::ShiftLeft, KeyCode::ShiftRight]),
    ("Ctrl", &[KeyCode::ControlLeft, KeyCode::ControlRight]),
    ("Alt", &[KeyCode::AltLeft, KeyCode::AltRight]),
    ("Tab", &[KeyCode::Tab]),
    ("Up", &[KeyCode::ArrowUp]),
    ("Down", &[KeyCode::ArrowDown]),
    ("Left", &[KeyCode::ArrowLeft]),
    ("Right", &[KeyCode::ArrowRight]),
    ("Insert", &[KeyCode::Insert]),
    ("Delete", &[KeyCode::Delete]),
    ("PageUp", &[KeyCode::PageUp]),
    ("PageDown", &[KeyCode::PageDown]),
    ("CapsLock", &[KeyCode::CapsLock]),
];

const LETTERS: [KeyCode; 26] = [
    KeyCode::KeyA, KeyCode::KeyB, KeyCode::KeyC, KeyCode::KeyD, KeyCode::KeyE, KeyCode::KeyF, KeyCode::KeyG, KeyCode::KeyH, KeyCode::KeyI,
    KeyCode::KeyJ, KeyCode::KeyK, KeyCode::KeyL, KeyCode::KeyM, KeyCode::KeyN, KeyCode::KeyO, KeyCode::KeyP, KeyCode::KeyQ, KeyCode::KeyR,
    KeyCode::KeyS, KeyCode::KeyT, KeyCode::KeyU, KeyCode::KeyV, KeyCode::KeyW, KeyCode::KeyX, KeyCode::KeyY, KeyCode::KeyZ,
];

const DIGITS: [KeyCode; 10] = [
    KeyCode::Digit0, KeyCode::Digit1, KeyCode::Digit2, KeyCode::Digit3, KeyCode::Digit4, KeyCode::Digit5, KeyCode::Digit6, KeyCode::Digit7,
    KeyCode::Digit8, KeyCode::Digit9,
];

const FUNCTION: [KeyCode; 12] = [
    KeyCode::F1, KeyCode::F2, KeyCode::F3, KeyCode::F4, KeyCode::F5, KeyCode::F6, KeyCode::F7, KeyCode::F8, KeyCode::F9, KeyCode::F10,
    KeyCode::F11, KeyCode::F12,
];

/// The keys a name in a config file means, and the name as we write it.
fn keys_named(name: &str) -> Option<(String, Vec<KeyCode>)> {
    let name = name.trim();
    if let Some((n, codes)) = NAMED.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)) {
        return Some((n.to_string(), codes.to_vec()));
    }
    let upper = name.to_ascii_uppercase();
    let code = match upper.as_bytes() {
        [c @ b'A'..=b'Z'] => LETTERS[(c - b'A') as usize],
        [c @ b'0'..=b'9'] => DIGITS[(c - b'0') as usize],
        [b'F', number @ ..] if !number.starts_with(b"0") => *FUNCTION.get(upper[1..].parse::<usize>().ok()?.checked_sub(1)?)?,
        _ => return None,
    };
    Some((upper, vec![code]))
}

/// Whether `v` names a key that can be bound.
pub fn check(v: &str) -> Result<(), String> {
    keys_named(v).map(|_| ()).ok_or_else(|| "expected a key: A to Z, 0 to 9, F1 to F12, Space, Shift, Ctrl, Alt, Tab, Up, Down, Left or Right".into())
}

/// Whether `v` is a script for `--press`: `F6@2,W@4-8`.
pub fn check_script(v: &str) -> Result<(), String> {
    let good = |part: &str| {
        let (name, at) = part.split_once('@')?;
        crate::dev::key_code(name.trim())?;
        let (from, to) = at.split_once('-').unwrap_or((at, "0"));
        (from.trim().parse::<f32>().is_ok() && to.trim().parse::<f32>().is_ok()).then_some(())
    };
    match v.split(',').find(|p| !p.trim().is_empty() && good(p).is_none()) {
        Some(part) => Err(format!("\"{}\" is not a key and its seconds, as in F6@2 or W@4-8", part.trim())),
        None => Ok(()),
    }
}

/// What the player's keys stand for.
#[derive(Clone, Debug, Default)]
pub struct Bindings {
    /// A key, and the default key of the action bound to it. Only what differs from the defaults.
    changed: Vec<(KeyCode, KeyCode)>,
    /// Default keys whose action went to another key: pressed, they do nothing.
    freed: Vec<KeyCode>,
    /// Option (`key-dig`) and the name of its key, where it isn't the default.
    labels: Vec<(&'static str, String)>,
}

impl Bindings {
    /// The bindings from the options' values, and what to warn about. A key given to two actions
    /// does the one that was moved to it, or the first of them.
    pub fn new(value: impl Fn(&str) -> Option<String>) -> (Self, Vec<String>) {
        let mut out = Bindings::default();
        let mut warnings = Vec::new();
        // (option, its default keys, the keys it has now), those moved first.
        let mut actions: Vec<_> = OPTIONS
            .iter()
            .filter(|o| o.group == Group::Controls && o.name.starts_with("key-"))
            .map(|o| {
                let (_, default) = keys_named(o.default).expect("the table's defaults are keys");
                let (label, now) = value(o.name).and_then(|v| keys_named(&v)).unwrap_or((o.default.into(), default.clone()));
                (o.name, default, label, now)
            })
            .collect();
        actions.sort_by_key(|(_, default, _, now)| default == now);
        let mut taken: Vec<(KeyCode, &str)> = Vec::new();
        for (name, default, label, now) in actions {
            if let Some((_, other)) = taken.iter().find(|(k, _)| now.contains(k)) {
                warnings.push(format!("{label} is bound to both {other} and {name}: it does {other}, and {name} has no key"));
                out.labels.push((name, "no key".into()));
                out.freed.extend(default);
                continue;
            }
            taken.extend(now.iter().map(|&k| (k, name)));
            if now != default {
                out.changed.extend(now.iter().map(|&k| (k, default[0])));
                out.freed.extend(default);
                out.labels.push((name, label));
            }
        }
        (out, warnings)
    }

    /// The game's own key that `key` stands for.
    pub fn pressed_as(&self, key: KeyCode) -> KeyCode {
        match self.changed.iter().find(|(k, _)| *k == key) {
            Some((_, action)) => *action,
            None if self.freed.contains(&key) => KeyCode::Unidentified(NativeKeyCode::Unidentified),
            None => key,
        }
    }

    /// The name of the key bound to an option (`key-dig`: `E`).
    pub fn label(&self, option: &str) -> &str {
        let changed = self.labels.iter().find(|(o, _)| *o == option).map(|(_, l)| l.as_str());
        changed.or_else(|| super::options::by_name(option).map(|o| o.default)).unwrap_or("?")
    }
}

/// Changes the key events that came in, before Bevy counts them (`InputSystem`). Not while the
/// console is open: it is typed into with the keys as they are.
pub(crate) fn translate(mut events: EventMutator<KeyboardInput>, console: Res<Console>) {
    for event in events.read() {
        if !console.is_open() {
            event.key_code = config().bindings.pressed_as(event.key_code);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bound(pairs: &[(&str, &str)]) -> (Bindings, Vec<String>) {
        Bindings::new(|name| pairs.iter().find(|(n, _)| *n == name).map(|(_, v)| v.to_string()))
    }

    #[test]
    fn with_the_defaults_every_key_is_itself() {
        let (b, warnings) = bound(&[("key-dig", "e"), ("key-down", "ctrl")]);
        assert!(warnings.is_empty());
        for k in [KeyCode::KeyE, KeyCode::ControlRight, KeyCode::ShiftRight, KeyCode::Digit1, KeyCode::Escape] {
            assert_eq!(b.pressed_as(k), k);
        }
        assert_eq!(b.label("key-dig"), "E");
    }

    #[test]
    fn a_moved_action_leaves_its_old_key() {
        let (b, warnings) = bound(&[("key-dig", "f"), ("key-fast", "Alt")]);
        assert!(warnings.is_empty());
        assert_eq!(b.pressed_as(KeyCode::KeyF), KeyCode::KeyE);
        assert_ne!(b.pressed_as(KeyCode::KeyE), KeyCode::KeyE);
        assert_eq!(b.pressed_as(KeyCode::AltRight), KeyCode::ShiftLeft);
        assert_eq!((b.label("key-dig"), b.label("key-fast")), ("F", "Alt"));
    }

    #[test]
    fn two_actions_can_swap_keys() {
        let (b, warnings) = bound(&[("key-dig", "R"), ("key-build", "E")]);
        assert!(warnings.is_empty());
        assert_eq!((b.pressed_as(KeyCode::KeyR), b.pressed_as(KeyCode::KeyE)), (KeyCode::KeyE, KeyCode::KeyR));
    }

    #[test]
    fn a_key_for_two_actions_does_the_one_moved_to_it() {
        let (b, warnings) = bound(&[("key-dig", "R")]);
        assert_eq!(b.pressed_as(KeyCode::KeyR), KeyCode::KeyE);
        assert_eq!(b.label("key-build"), "no key");
        assert!(warnings.len() == 1 && warnings[0].contains("key-build has no key"), "{warnings:?}");
    }

    #[test]
    fn only_known_keys_are_taken() {
        for good in ["w", "F12", "space", "0", "PageUp"] {
            assert_eq!(check(good), Ok(()), "{good}");
        }
        for bad in ["", "F13", "F0", "F01", "Escape", "ä", "EE"] {
            assert!(check(bad).is_err(), "{bad}");
        }
        assert_eq!(check_script("F6@2, W@4-8,"), Ok(()));
        assert!(check_script("F6@2,Nope@3").is_err());
        assert!(check_script("F6").is_err());
    }
}
