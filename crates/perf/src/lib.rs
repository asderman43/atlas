//! Measuring the game, without the engine (`docs/perf-tooling.md`): what the
//! recorder (`src/dev/record.rs`) reads besides the game's own state.
//!
//! - [`alloc`]: a counting wrapper for the global allocator (the game's
//!   `perf` feature): allocations, frees and bytes, and the live heap.

pub mod alloc;
