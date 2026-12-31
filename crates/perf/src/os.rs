//! What Linux says about the process.
//!
//! - [`usage`]: `getrusage(RUSAGE_SELF)`, one system call (about a
//!   microsecond): user and system CPU time to the microsecond, page faults,
//!   voluntary context switches (a thread waited: for a lock, I/O, a task)
//!   and involuntary ones (preempted: more runnable threads than cores).
//! - [`memory`]: resident and peak resident memory (`/proc/self/status`).
//! - [`ThreadSampler`]: on a thread of its own, every thread's
//!   `/proc/self/task/<tid>/schedstat` (nanoseconds run, nanoseconds spent
//!   runnable but waiting for a core, timeslices) and name, as deltas per
//!   interval. Waiting for a core is the direct sign of an oversubscribed
//!   CPU.
//!
//! Linux only: elsewhere every function answers `None` or nothing.

use std::{
    sync::{
        atomic::{AtomicBool, Ordering::Relaxed},
        mpsc, Arc, Mutex,
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

/// The process's resource use since it started ([`usage`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Usage {
    pub user_us: u64,
    pub system_us: u64,
    /// Page faults served without I/O, and with it (swapping, mapping files).
    pub minor_faults: u64,
    pub major_faults: u64,
    /// Context switches: a thread gave up the CPU (waiting), or was
    /// preempted.
    pub voluntary: u64,
    pub involuntary: u64,
}

impl Usage {
    /// What happened between `earlier` and `self`.
    pub fn since(self, earlier: Usage) -> Usage {
        Usage {
            user_us: self.user_us.saturating_sub(earlier.user_us),
            system_us: self.system_us.saturating_sub(earlier.system_us),
            minor_faults: self.minor_faults.saturating_sub(earlier.minor_faults),
            major_faults: self.major_faults.saturating_sub(earlier.major_faults),
            voluntary: self.voluntary.saturating_sub(earlier.voluntary),
            involuntary: self.involuntary.saturating_sub(earlier.involuntary),
        }
    }
}

/// The process's resource use so far, every thread together.
pub fn usage() -> Option<Usage> {
    #[cfg(target_os = "linux")]
    {
        let mut r: libc::rusage = unsafe { std::mem::zeroed() };
        if unsafe { libc::getrusage(libc::RUSAGE_SELF, &mut r) } != 0 {
            return None;
        }
        let us = |t: libc::timeval| t.tv_sec as u64 * 1_000_000 + t.tv_usec as u64;
        Some(Usage {
            user_us: us(r.ru_utime),
            system_us: us(r.ru_stime),
            minor_faults: r.ru_minflt as u64,
            major_faults: r.ru_majflt as u64,
            voluntary: r.ru_nvcsw as u64,
            involuntary: r.ru_nivcsw as u64,
        })
    }
    #[cfg(not(target_os = "linux"))]
    None
}

/// Resident and peak resident memory, MB.
pub fn memory() -> Option<(f32, f32)> {
    parse_status(&std::fs::read_to_string("/proc/self/status").ok()?)
}

/// `VmRSS` and `VmHWM` from a `/proc/<pid>/status`, MB.
pub fn parse_status(status: &str) -> Option<(f32, f32)> {
    let field = |name: &str| -> Option<f32> {
        let line = status.lines().find(|l| l.starts_with(name))?;
        let kb: f32 = line[name.len()..].trim().trim_end_matches("kB").trim().parse().ok()?;
        Some(kb / 1024.0)
    };
    Some((field("VmRSS:")?, field("VmHWM:")?))
}

/// Nanoseconds run, nanoseconds waited for a core, timeslices: a
/// `schedstat` file's three numbers.
pub fn parse_schedstat(s: &str) -> Option<(u64, u64, u64)> {
    let mut it = s.split_whitespace().map(|v| v.parse::<u64>().ok());
    Some((it.next()??, it.next()??, it.next()??))
}

/// One thread over one interval of a [`ThreadSampler`].
#[derive(Clone, Debug, PartialEq)]
pub struct ThreadInterval {
    pub tid: u32,
    /// Its name as Linux keeps it (15 bytes: "Async Compute T", "Compute Task
    /// Po", "IO Task Pool (0").
    pub name: String,
    /// Milliseconds it ran, and waited runnable for a core.
    pub run_ms: f64,
    pub wait_ms: f64,
    pub slices: u64,
}

/// One interval: when it ended (since the sampler started), how long it
/// was, and every thread alive at both ends.
#[derive(Clone, Debug)]
pub struct ThreadSample {
    pub at: Instant,
    pub span: Duration,
    pub threads: Vec<ThreadInterval>,
}

/// Samples every thread's scheduler stats every `period`, on a thread of
/// its own (reading ~60 small files costs a few hundred microseconds: kept
/// off the frame). Stops when dropped.
pub struct ThreadSampler {
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
    rx: Mutex<mpsc::Receiver<ThreadSample>>, // a Mutex so the sampler is Sync (an ECS resource)
}

impl ThreadSampler {
    /// `None` where there is no `/proc/self/task/*/schedstat`.
    pub fn start(period: Duration) -> Option<Self> {
        if !std::path::Path::new("/proc/thread-self/schedstat").exists() {
            return None;
        }
        let stop = Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::channel();
        let flag = stop.clone();
        let handle = std::thread::Builder::new()
            .name("perf sampler".into())
            .spawn(move || {
                let mut last = read_threads();
                let mut at = Instant::now();
                while !flag.load(Relaxed) {
                    std::thread::sleep(period);
                    let now = read_threads();
                    let t = Instant::now();
                    let threads = now
                        .iter()
                        .filter_map(|(tid, name, run, wait, slices)| {
                            let (_, _, r0, w0, s0) = last.iter().find(|l| l.0 == *tid)?;
                            Some(ThreadInterval {
                                tid: *tid,
                                name: name.clone(),
                                run_ms: run.saturating_sub(*r0) as f64 / 1e6,
                                wait_ms: wait.saturating_sub(*w0) as f64 / 1e6,
                                slices: slices.saturating_sub(*s0),
                            })
                        })
                        .collect();
                    if tx.send(ThreadSample { at: t, span: t - at, threads }).is_err() {
                        break;
                    }
                    (last, at) = (now, t);
                }
            })
            .ok()?;
        Some(ThreadSampler { stop, handle: Some(handle), rx: Mutex::new(rx) })
    }

    /// The intervals finished since last asked.
    pub fn take(&self) -> Vec<ThreadSample> {
        self.rx.lock().map(|rx| rx.try_iter().collect()).unwrap_or_default()
    }
}

impl Drop for ThreadSampler {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

/// Every thread of the process: tid, name, run ns, wait ns, timeslices.
fn read_threads() -> Vec<(u32, String, u64, u64, u64)> {
    let Ok(dir) = std::fs::read_dir("/proc/self/task") else { return Vec::new() };
    dir.filter_map(|e| {
        let e = e.ok()?;
        let tid: u32 = e.file_name().to_str()?.parse().ok()?;
        let (run, wait, slices) = parse_schedstat(&std::fs::read_to_string(e.path().join("schedstat")).ok()?)?;
        let name = std::fs::read_to_string(e.path().join("comm")).ok()?.trim_end().to_string();
        Some((tid, name, run, wait, slices))
    })
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proc_files_parse() {
        assert_eq!(parse_schedstat("1386216 4287 2\n"), Some((1386216, 4287, 2)));
        assert_eq!(parse_schedstat("12 x 3"), None);
        let status = "Name:\tatlas\nVmHWM:\t  2048 kB\nVmRSS:\t  1024 kB\nThreads:\t40\n";
        assert_eq!(parse_status(status), Some((1.0, 2.0)));
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn usage_counts_cpu_time() {
        let a = usage().unwrap();
        let t = Instant::now();
        let mut x = 0u64;
        while t.elapsed() < Duration::from_millis(30) {
            x = x.wrapping_mul(6364136223846793005).wrapping_add(1);
        }
        std::hint::black_box(x);
        let d = usage().unwrap().since(a);
        assert!(d.user_us + d.system_us >= 15_000, "{d:?}");
        assert!(memory().is_some_and(|(rss, peak)| rss > 0.0 && peak >= rss));
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn the_sampler_sees_a_busy_thread() {
        let Some(sampler) = ThreadSampler::start(Duration::from_millis(40)) else { return };
        let busy = std::thread::Builder::new()
            .name("busy test".into())
            .spawn(|| {
                let t = Instant::now();
                let mut x = 0u64;
                while t.elapsed() < Duration::from_millis(200) {
                    x = x.wrapping_add(1);
                }
                std::hint::black_box(x);
            })
            .unwrap();
        busy.join().unwrap();
        std::thread::sleep(Duration::from_millis(60));
        let ran: f64 = sampler.take().iter().flat_map(|s| s.threads.iter()).filter(|t| t.name == "busy test").map(|t| t.run_ms).sum();
        assert!(ran > 50.0, "{ran}");
    }
}
