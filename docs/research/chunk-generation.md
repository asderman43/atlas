---
status: current
updated: 2026-12-25
---

# Where a chunk's generation time goes, and how to cut it

## Question

Where do the ~56 ms of one level-0 chunk's samples and trees go, and what makes it much faster? The samples must stay a pure function of world position, the same for every CPU, chunk and level.

## Answer

By reading the code, the sample fill (mostly 3D cave noise) is about 90% at level 0, the 2D columns 5-10%, trees under 1% (*estimated*). The split is not measured, and my noise count explains less than 56 ms. Time it first. Then: (1) try newer CPU targets, (2) write the same noise in AVX2, eight samples at once. Both keep every bit. A coarse noise lattice gains more but changes the world.

## Where the time goes

*Measured here*, one thread, an empty cache at the start of each run of up to eight chunks, samples+trees per chunk: L0 56.4 ms, L1 51.8, L2 37.2, L3 27.7, L5 14.9 (`object-visibility.md` on the unmerged `experiment/object-visibility`).

Counted from `crates/world/src/{generator,lod}.rs`; times *estimated*:

- **Columns.** 66 x 66 = 4,356 calls of `shape`, each 70 to 89 `perlin2` calls (fBm counted per octave). At 8-13 ns that is 3-5 ms at any level. A code comment says "about 4 ms a 64² block" (*reported*, conditions unknown).
- **Fill.** 262,144 samples. Air does no cave noise. Deep rock away from the start asks at least three `perlin3` (cavern, two tunnels), up to eight (second cavern octave, pillar, tunnel width, second tunnel noises), plus rock noise on cliffs. The slope-bound proofs skip some at step 1, probably few at coarse steps, where one sample moves the noise far. At 20-40 ns a call and 1-3 calls a sample: 5-30 ms. The measurement leaves about 50 ms. So calls cost more than guessed, the measured chunks are cave-heavy, or something is missing.
- **Why coarse chunks are cheaper** (inferred): they are tall, so more samples are air or below the cave floor.
- **Trees.** At most 100 `shape` calls at L0 (about 0.1 ms), 1,600 from L2 up (about 1.5 ms, 10% of L5).
- **Transition faces** (`lod::coarse_face`). 2,574 `shape` calls, 59% of a chunk's, but only 5,766 samples (2%): about 2-3 ms a node. The two y faces are 2,178 of the calls. The game times this as its own phase (`node: patches`). The figures above leave it out: that example runs only `node_buffer`, the mesher and `place` (`object_visibility/timing.rs`, checked). It also leaves out the seam patches, vertex packing and the trees' mesh, so **a build in the game takes longer than the 64 ms at L0**.

## Options

Gains are *estimated* unless said.

| Option | Gain | Exact, or changes the world | Effort |
|---|---|---|---|
| A. Build the same code for SSE4.1/AVX2 | 1.1-1.5x | Exact, check by digest | Very small |
| B. Own AVX2 `perlin2`/`perlin3`, eight lanes, runtime check | 1.5-2.5x overall | Exact if the same operations, no FMA | Medium to high |
| C. Skip dead column work | ~25% of columns, ~1 ms | Exact | Small |
| D. `coarse_face` reads the coarse node's cached columns | up to 2-3 ms a node | Exact | Small |
| E. Share `shape` between levels | at most a quarter of columns | Exact | Medium |
| F. Bound whole boxes, not one column | unknown, likely small | Exact | Medium to high |
| G. Cave noise on a 4-sample lattice, interpolated | 2-3x at L0 | **Changes the world** | Medium |
| H. A noise library | large | **Changes the world** | Medium |
| I. GPU | unknown | **Changes the world** | Very high |

**A.** On baseline x86-64, `floor` is a function call. With SSE4.1 it is one instruction ([rust#55107](https://github.com/rust-lang/rust/issues/55107), open). `perlin3` floors three times a call, `perlin2` twice. How much that costs here is not known. Culling gained only 2% from AVX2 (*measured here*, `culling-speed.md`), but that code is not noise.

**B.** Rust's intrinsics and runtime check work on stable ([core::arch](https://doc.rust-lang.org/core/arch/index.html)), as `fan/eight` does. Keep multiply and add separate: `mul_add` rounds once, so gives other bits ([std](https://doc.rust-lang.org/std/primitive.f32.html#method.mul_add)). Best shape: lanes are eight neighbouring columns at one height, each with its own proof. Scale of the gain: FastNoise2's AVX2 3D Perlin does 261 M points/s against 48 M for scalar FastNoise Lite, and 624 against 93 in 2D (*reported*, i7-7820X at 4.9 GHz, clang-cl, [README](https://github.com/Auburn/FastNoise2#readme)). Those are different codes and count no surrounding logic.

**C.** `climate` computes the same warp `shape` already has (6 calls). `local` (9) is zero beyond 260 from the window's centre. The mesa terrace (3) does nothing where `mesa` is 0. The ravine noises (5) are unused where `deep * land` is 0.

**D.** The face points are exactly the coarse node's columns (`coarse_faces_are_the_coarse_nodes_samples`). `coarse_face` does not use `ColumnCache`. It helps only when that block is cached.

**E.** The lattices nest: every sample sits at 2 + step x m, so a coarse point is a finer point. But `scale`, the top material and the whole fill depend on the step. Only `Shape` carries over, and the cache keeps a slimmer `Column`. Samples do not carry over.

**F.** The slope bound is too loose for a 4³ box at tunnel scale. Interval arithmetic would be tighter, as Keeter does over tiles ([MPR](https://www.mattkeeter.com/research/mpr/), project page only).

**G.** Minecraft 1.21.4 has cells of 4 x 8 x 4 blocks (`size_horizontal` 1, `size_vertical` 2, each times 4: [settings](https://raw.githubusercontent.com/misode/mcmeta/1.21.4-data/data/minecraft/worldgen/noise_settings/overworld.json), [wiki](https://minecraft.wiki/w/Density_function)). Its terrain, cheese and spaghetti caves and pillars are interpolated. Noodle caves, the thin ones, are outside the wrapper. For atlas: a world-fixed lattice at positions 2 + 4m. L0 and L1 interpolate. From L2 up every sample is a lattice point, so levels still agree. L0 asks 17³ points instead of 64³ for those noises. Crawlways (radius about 1-2 samples) and pillars would change shape. Saved chunks would meet new terrain with seams, and v1 saves, compared with the generator on load, would read wrong edits (`docs/memory/saves.md`).

**H.** Another library is another noise. [wide](https://github.com/Lokathor/wide) picks SIMD at build time only. [simdnoise](https://docs.rs/crate/simdnoise/latest) was last released May 2020 and uses FMA in AVX2. [noise-functions](https://docs.rs/crate/noise-functions/latest) 0.8.5 has SIMD on nightly only.

**I.** WGSL lets an implementation reassociate and fuse float operations ([spec](https://www.w3.org/TR/WGSL/#floating-point-evaluation)), so GPU samples need not match the CPU's. Bevy 0.16 readback is asynchronous, at least a frame late ([source](https://github.com/bevyengine/bevy/blob/v0.16.0/crates/bevy_render/src/gpu_readback.rs)). Culling, edits and picking need the samples on the CPU.

**A risk already there.** `shape` calls `powf`, `sin` and `tanh`. Microsoft's x64 math library switches to FMA3 versions on CPUs that have it, and says results may differ slightly ([docs](https://learn.microsoft.com/en-us/cpp/c-runtime-library/reference/get-fma3-enable-set-fma3-enable)). So two machines may already differ. Not tested.

## Measure first

1. Already there: `cargo test --release -p atlas-world timings -- --ignored --nocapture` prints columns, fill and `node_buffer` for six chunks (`golden.rs`).
2. Add to `golden::timings`: `foliage::place`, six `coarse_face` calls, and ns per `perlin2` and `perlin3`.
3. Temporary timers in `fill_proving`: `column_formations`, the `distances.extend` pass, the material loop.
4. Temporary counters: `perlin3` calls at each site (rock, shallow cave, cavern, pillar, tunnels, moss, formations) and proof hits, at L0 and L3.

## To try

1. **Newer target (A).** Gain 1.1-1.5x. Cheapest proof: run `cargo test --release -p atlas-world golden -- --ignored --nocapture` as is, then with `RUSTFLAGS="-C target-cpu=x86-64-v2"` and `x86-64-v3`. Compare digest and times. It could break: a changed digest; in the game, `target_feature` speeds only code inlined into the dispatched function.
2. **Eight-lane noise (B).** Gain 1.5-2.5x. Proof: write `perlin3` alone for eight points, compare bits over millions of positions (negative and huge ones too), and time it. Go on only at 3x or better per point. It could break: seams or saves from one differing bit, lost proof skips, `unsafe` code to maintain.
3. **Cave lattice (G), only if the user accepts a changed world.** Gain 2-3x at L0, less with B done. Proof: behind a switch, interpolate cavern and tunnel noises, time the fill, and show screenshots of the same caves. It could break: thin caves, saved worlds. The proofs would need rework.

## Not found

No measured split. Keeter's paper itself was not opened. No statement on FastNoise2's cross-level determinism.
