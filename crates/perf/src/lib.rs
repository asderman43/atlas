//! Measuring the game, without the engine (`docs/guides/perf-tooling.md`): what the
//! recorder (`src/dev/record.rs`) reads besides the game's own state.
//!
//! - [`alloc`]: a counting wrapper for the global allocator (the game's
//!   `perf` feature): allocations, frees and bytes, and the live heap.
//! - [`os`]: what Linux says about the process: CPU time, page faults,
//!   context switches, memory, and per thread the time run and the time
//!   waited for a core (sampled on a thread of its own).
//! - [`gpu`]: an `nvidia-smi` sidecar: GPU use, VRAM, temperature, clocks,
//!   power, and why the clocks are held back.
//! - [`replay`]: a recording's camera path and keys, to play back.

pub mod alloc;
pub mod gpu;
pub mod os;
pub mod replay;
