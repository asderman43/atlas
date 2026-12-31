# gpu-allocator 0.28.0, with one change

From crates.io (MIT or Apache-2.0, the licences are here), used through `[patch.crates-io]` in
atlas's `Cargo.toml`. Left out: its README, the examples, and what only they need in `Cargo.toml`.

**The change**, in `src/vulkan/mod.rs`, `Allocator::allocate`: `MemoryLocation::CpuToGpu` no longer asks for
`DEVICE_LOCAL`. Bevy writes meshes into staging buffers a few bytes at a time; in the graphics card's own memory
each write crosses the bus, and frames that put chunks in took 6 to 14 ms. Why and the numbers:
`docs/decisions/2026-12-26-bevy-0-20.md`.

**When Bevy is updated:** if `wgpu-hal` asks for another version of this crate, cargo warns that the patch
is unused and the slow frames are back. Make the change in the new version, or drop this folder if
`gpu-allocator`, `wgpu` or Bevy no longer needs it.
