//! The GPU as the driver reports it: an `nvidia-smi` sidecar printing a line
//! every period (`-lms`), read on a thread of its own; [`GpuMonitor::latest`]
//! is the newest sample. Without `nvidia-smi` (no NVIDIA GPU, no driver) it
//! is simply `None`.
//!
//! VRAM is the whole GPU's (the desktop's included): `nvidia-smi` lists no
//! per-process use for graphics.

use std::{
    io::{BufRead, BufReader},
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex},
    time::Instant,
};

/// What `nvidia-smi` is asked for, in this order.
const QUERY: &str = "utilization.gpu,memory.used,temperature.gpu,clocks.sm,clocks.mem,power.draw,pstate,clocks_event_reasons.active";

/// One line from the sidecar.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GpuSample {
    /// Share of the last period the GPU was busy, percent.
    pub util: f32,
    pub vram_mb: f32,
    pub temp_c: f32,
    /// Shader and memory clocks, MHz.
    pub sm_mhz: f32,
    pub mem_mhz: f32,
    pub power_w: f32,
    /// Performance state: 0 fastest, 8 idle.
    pub pstate: u8,
    /// Why the clocks are below their maximum ([`reason_names`]).
    pub reasons: u64,
    pub at: Instant,
}

/// The sidecar. Killed when dropped.
pub struct GpuMonitor {
    child: Child,
    latest: Arc<Mutex<Option<GpuSample>>>,
}

impl GpuMonitor {
    /// Starts `nvidia-smi`, a sample every `period_ms` (at least 100).
    pub fn start(period_ms: u32) -> Option<Self> {
        let mut child = Command::new("nvidia-smi")
            .args([&format!("--query-gpu={QUERY}"), "--format=csv,noheader,nounits", "-lms", &period_ms.max(100).to_string()])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let out = child.stdout.take()?;
        let latest = Arc::new(Mutex::new(None));
        let into = latest.clone();
        std::thread::Builder::new()
            .name("perf gpu".into())
            .spawn(move || {
                for line in BufReader::new(out).lines() {
                    let Ok(line) = line else { break };
                    if let Some(s) = parse_line(&line, Instant::now()) {
                        *into.lock().unwrap() = Some(s);
                    }
                }
            })
            .ok()?;
        Some(GpuMonitor { child, latest })
    }

    /// The newest sample, if one has come.
    pub fn latest(&self) -> Option<GpuSample> {
        *self.latest.lock().unwrap()
    }
}

impl Drop for GpuMonitor {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// One `--format=csv,noheader,nounits` line of [`QUERY`].
pub fn parse_line(line: &str, at: Instant) -> Option<GpuSample> {
    let f: Vec<&str> = line.split(',').map(str::trim).collect();
    if f.len() != 8 {
        return None;
    }
    let num = |s: &str| s.parse::<f32>().unwrap_or(f32::NAN);
    Some(GpuSample {
        util: num(f[0]),
        vram_mb: num(f[1]),
        temp_c: num(f[2]),
        sm_mhz: num(f[3]),
        mem_mhz: num(f[4]),
        power_w: num(f[5]),
        pstate: f[6].trim_start_matches('P').parse().unwrap_or(u8::MAX),
        reasons: u64::from_str_radix(f[7].trim_start_matches("0x"), 16).unwrap_or(0),
        at,
    })
}

/// The names of the clock-event reasons set in `bits` (NVML's
/// `clocksEventReasons`).
pub fn reason_names(bits: u64) -> Vec<&'static str> {
    const NAMES: [(u64, &str); 9] = [
        (0x1, "idle"),
        (0x2, "app clocks"),
        (0x4, "power cap"),
        (0x8, "hw slowdown"),
        (0x10, "sync boost"),
        (0x20, "sw thermal"),
        (0x40, "hw thermal"),
        (0x80, "power brake"),
        (0x100, "display clocks"),
    ];
    NAMES.iter().filter(|(b, _)| bits & b != 0).map(|(_, n)| *n).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_parses() {
        let s = parse_line("7, 11, 41, 990, 5501, 9.04, P8, 0x0000000000000001", Instant::now()).unwrap();
        assert_eq!((s.util, s.vram_mb, s.temp_c, s.sm_mhz, s.pstate, s.reasons), (7.0, 11.0, 41.0, 990.0, 8, 1));
        assert!((s.power_w - 9.04).abs() < 1e-4);
        assert!(parse_line("7, 11", Instant::now()).is_none());
        // A field the GPU can't report.
        assert!(parse_line("7, 11, 41, 990, 5501, [N/A], P0, 0x0", Instant::now()).unwrap().power_w.is_nan());
        assert_eq!(reason_names(0x44), vec!["power cap", "hw thermal"]);
    }

    /// Needs an NVIDIA GPU: `cargo test -p atlas-perf -- --ignored`.
    #[test]
    #[ignore]
    fn the_sidecar_reports() {
        let m = GpuMonitor::start(100).expect("nvidia-smi");
        // The first sample can take over a second: the driver wakes an idle GPU.
        let t = Instant::now();
        while m.latest().is_none() && t.elapsed().as_secs() < 5 {
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        let s = m.latest().expect("a sample");
        assert!(s.temp_c > 0.0 && s.sm_mhz > 0.0, "{s:?}");
    }
}
