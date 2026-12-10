//! `--features profile`: a tracing layer that times Bevy's system spans and,
//! after a main-app update slower than `ATLAS_PROFILE_MS` (default 25),
//! logs the spans that took longest since the previous update, render world
//! included. perf isn't available on this machine and the chrome tracer
//! isn't vendored; this is enough to name a slow frame's culprit.

use bevy::log::{
    tracing::{
        field::{Field, Visit},
        span::{Attributes, Id},
        Subscriber,
    },
    tracing_subscriber::{layer::Context, registry::LookupSpan, Layer},
    BoxedLayer,
};
use bevy::prelude::*;
use std::{
    collections::HashMap,
    sync::Mutex,
    time::{Duration, Instant},
};

/// The span's label (`system: name`) and when it was last entered.
struct Timed {
    label: String,
    entered: Option<Instant>,
}

#[derive(Default)]
struct Frame {
    spans: HashMap<String, Duration>,
    /// Since the last average was logged.
    totals: HashMap<String, Duration>,
    updates: u32,
    since: Option<Instant>,
}

static FRAME: Mutex<Option<Frame>> = Mutex::new(None);

/// The last main-app update's slowest systems (render world spans that ended
/// meanwhile included), for `ATLAS_FRAME_LOG`.
static LAST_TOP: Mutex<String> = Mutex::new(String::new());

/// The slowest systems of the last update: `ms name` pairs, `;`-separated.
pub fn last_top() -> String {
    LAST_TOP.lock().unwrap().clone()
}

struct Name(String);

impl Visit for Name {
    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        if field.name() == "name" {
            self.0 = format!("{value:?}").trim_matches('"').to_string();
        }
    }
    fn record_str(&mut self, field: &Field, value: &str) {
        if field.name() == "name" {
            self.0 = value.to_string();
        }
    }
}

struct Profile {
    slow: Duration,
}

impl<S: Subscriber + for<'a> LookupSpan<'a>> Layer<S> for Profile {
    fn on_new_span(&self, attrs: &Attributes<'_>, id: &Id, ctx: Context<'_, S>) {
        let mut name = Name(String::new());
        attrs.record(&mut name);
        let base = attrs.metadata().name();
        // Systems by their name, shortened to the last path segments.
        let label = if name.0.is_empty() {
            base.to_string()
        } else {
            let short: Vec<&str> = name.0.rsplit("::").take(2).collect();
            format!("{base}: {}", short.into_iter().rev().collect::<Vec<_>>().join("::"))
        };
        if let Some(span) = ctx.span(id) {
            span.extensions_mut().insert(Timed { label, entered: None });
        }
    }

    fn on_enter(&self, id: &Id, ctx: Context<'_, S>) {
        if let Some(span) = ctx.span(id) {
            if let Some(t) = span.extensions_mut().get_mut::<Timed>() {
                t.entered = Some(Instant::now());
            }
        }
    }

    fn on_exit(&self, id: &Id, ctx: Context<'_, S>) {
        let Some(span) = ctx.span(id) else { return };
        let mut ext = span.extensions_mut();
        let Some(t) = ext.get_mut::<Timed>() else { return };
        let Some(start) = t.entered.take() else { return };
        let took = start.elapsed();
        let mut frame = FRAME.lock().unwrap();
        let frame = frame.get_or_insert_with(Frame::default);
        *frame.spans.entry(t.label.clone()).or_default() += took;
        if t.label == "main app" {
            let spans = std::mem::take(&mut frame.spans);
            {
                let mut top: Vec<(&String, &Duration)> = spans.iter().filter(|(l, _)| l.starts_with("system")).collect();
                top.sort_by_key(|e| std::cmp::Reverse(*e.1));
                *LAST_TOP.lock().unwrap() = top.iter().take(5).map(|(l, d)| format!("{:.2} {}", d.as_secs_f64() * 1000.0, l.trim_start_matches("system: "))).collect::<Vec<_>>().join("; ");
            }
            for (l, d) in &spans {
                *frame.totals.entry(l.clone()).or_default() += *d;
            }
            frame.updates += 1;
            let since = *frame.since.get_or_insert_with(Instant::now);
            if since.elapsed() > Duration::from_secs(5) {
                let n = frame.updates as f64;
                let mut top: Vec<(String, Duration)> = std::mem::take(&mut frame.totals).into_iter().filter(|(l, _)| l.starts_with("system")).collect();
                top.sort_by_key(|e| std::cmp::Reverse(e.1));
                let list: Vec<String> = top.iter().take(12).map(|(l, d)| format!("{:.2} {}", d.as_secs_f64() * 1000.0 / n, l.trim_start_matches("system: "))).collect();
                info!("mean of {} updates (ms): {}", frame.updates, list.join(", "));
                frame.updates = 0;
                frame.since = Some(Instant::now());
            }
            if took > self.slow {
                let mut top: Vec<(String, Duration)> = spans.into_iter().filter(|(l, _)| l.starts_with("system")).collect();
                top.sort_by_key(|e| std::cmp::Reverse(e.1));
                let list: Vec<String> = top.iter().take(10).map(|(l, d)| format!("{:.1} {}", d.as_secs_f64() * 1000.0, l.trim_start_matches("system: "))).collect();
                info!("slow update {:.1} ms: {}", took.as_secs_f64() * 1000.0, list.join(", "));
            }
        }
    }
}

/// For [`LogPlugin::custom_layer`](bevy::log::LogPlugin::custom_layer).
pub fn layer(_: &mut App) -> Option<BoxedLayer> {
    let ms = crate::dev::config::config().profile_ms;
    Some(Box::new(Profile { slow: Duration::from_secs_f64(ms / 1000.0) }))
}
