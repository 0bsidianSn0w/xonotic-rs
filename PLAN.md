# Plan: re-implement the Xonotic client engine in Rust, piece by piece

## Goal

An engine that plays exactly like DarkPlaces on public XDF/DeFrag servers but is built for speed: higher fps,
much better 1% lows, lower input lag. Internally everything may work differently. Externally it must be
indistinguishable: same protocol, same physics to the bit, same script (QuakeC) behaviour, same picture.

## Starting point (measured 2026-12-17, xonotic-defrag fork, Ryzen 4650U iGPU, 1080p)

| Moving demo | Stock fps (worst second) | xonotic-defrag fps (worst second) | CPU-only (GALLIUM_NOOP) |
|---|---|---|---|
| xdwc2026-5 | 529 (444) | 815 (692) | ~1200 |
| kool_longgrass | 413 (371) | 854 (663) | ~1280 |
| nood-4_den | 661 (480) | 905 (622) | ~1480 |
| dfwc2019-3 | 401 (276) | 670 (528) | n/a, Mesa noop crashes |

Main thread CPU profile on moving demos: QuakeC interpreter `CLVM_ExecuteProgram` 42-47%, `VM_CL_R_AddEntities`
7-8%, memcpy ~6% (mostly saving locals on QC calls), `R_View_WorldVisibility` 5-7%, BIH traces 1-3%, mesh/text
drawing ~5%, rest spread thin. Mesa's GL thread is the second busiest thread. Real-GPU fps is about 2/3 of
CPU-only, so the GPU or the driver thread is a cap, which one is NOT known yet.

Already tried without gain (don't repeat): entity field stride padding; transparent huge pages (+4% one map,
-24% another); sending a packet on every strafe key change.

## Method: Ship of Theseus

No big-bang rewrite. Each step replaces one subsystem of the running engine with a Rust implementation
(a `staticlib` crate linked into `engine/`, called through a thin C shim), and must pass every gate before
the next step starts. At every point there is a working, faster engine. When the last C subsystem is gone,
the C shell goes too and the binary is pure Rust.

### Gates (all automated, all in tools/)

1. `tools/hash.sh <engine>`: Xonotic CI's 32-bot match, must print HASH OK (server VM, physics, collision).
2. CSQC equivalence: replay every demo in demos/ with the old and new engine and compare a per-frame hash of the
   client VM's globals and entity fields (needs a debug cvar, built in phase 1). Must be identical.
3. Pixel equality: screenshots at fixed demo frames, old vs new, ImageMagick `compare -metric AE` = 0
   (rendering changes: AE 0, or a documented, reviewed reason).
4. Live: `tools/net.sh` against the unmodified packaged server; joins, authenticated ID, records a demo,
   no prediction errors (compare predicted vs server origin, debug cvar from phase 1).
5. Performance: `tools/bench.sh` on all moving demos, CPU-only and real GPU, plus 1% lows and frame-time
   spikes from phase 0's tooling. A step that doesn't improve something measurable gets reverted.

## Phases

### Phase 0: measure the ceiling (first, a few hours)
- GPU time per frame with GL timer queries (`tools/patches/latprobe.patch` has a working timer-query
  skeleton). Decide: is on-screen fps capped by the GPU itself or by the driver thread (CPU)?
- Per-frame time log (not one-second averages): real 1% and 0.1% lows, and attribute every spike > 2x median
  to its cause (QC GC, texture upload, shader compile, HUD, network burst).
- Output: a table in this file with the on-screen ceiling and the spike causes. It decides how much of the
  later phases is worth doing. Report it to the user before starting phase 2.

### Phase 1: harness (before any replacement)
- Debug cvars in engine/: per-frame CSQC state hash, prediction error log, screenshot every N timedemo frames.
- `tools/compare.sh old new`: runs gates 1-5 and prints one pass/fail table.

### Phase 2: QuakeC compiler (biggest win, ~45% of CPU frame)
- Rust crate `qcjit` using Cranelift: translates progs.dat functions to native code when a VM loads (menu, csqc,
  server), keeping exact f32 semantics (no FMA, no reassociation, same order), same globals/edict memory, same
  builtins called through the existing function table, runaway-loop and bounds checks kept.
- Fallback to the C interpreter for anything not supported, per function.
- Also replace local saving on calls (memcpy) with a cheaper frame scheme that is provably equivalent.
- Expected: QC portion 3-5x faster, CPU-only fps about +40-50%.

### Phase 3: frame-time spikes (1% lows)
- From phase 0's list: preload/precompile every shader permutation and texture at map load, remove allocations
  and garbage collection from the frame path, move uploads off the critical path.

### Phase 4: renderer (only if phase 0 shows CPU/driver bound)
- GPU-driven world rendering on GL 4.5 (persistent mapped buffers, multi-draw-indirect), batched HUD text and
  polygons, culling over a flat SIMD-friendly layout. Same shaders' maths, pixel-equal output.
- Optionally a Vulkan backend later (radeonsi vs RADV, measure first).

### Phase 5: everything else, one subsystem at a time
Network parsing and entity state, collision/BIH (bit-exact, same traversal order and epsilons), model and map
loading, sound mixing, console/cvars/commands, filesystem/pk3, menu, input. Each behind the same gates.
Finally replace the C main loop and drop the C code.

## Non-goals and hard rules
- No movement automation, no physics changes, no protocol changes, nothing that would differ on a server.
- No frame pipelining that adds input latency (it's how other engines gain fps, wrong trade for DeFrag).
- No -march=native, AVX, FMA or fast-math in anything that touches game logic.
- Don't touch ~/.xonotic or the installed package; tests stay in work/ and a loopback-only namespace.

## Estimates (from the profile, not measured)

| | Now | After phase 2 | After phase 4 | Full rewrite |
|---|---|---|---|---|
| CPU-only fps | ~1200 | ~1700-1800 | ~2000-2300 | ~2400-3000 |
| On screen | ~815 | ~900-1050 | ~950-1150 | about the same, GPU-capped |
| 1% lows | unknown | better | better | best (phase 3 + no C leftovers) |

Time: phases 0-2 about a week; full replacement several weeks, mostly verification.
