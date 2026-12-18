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
-24% another); sending a packet on every strafe key change; reordering entity fields so the most-used ones
share cache lines (measured per field, 50% of CSQC field reads hit 13 slots, yet packing them was 3% slower).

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

## Progress log

### 2026-12-18: native QuakeC (crates/qcjit, engine/prvm_native.c)
Every QC function compiled to x86-64 by Cranelift at program load, cached on disk (userdir/qcache, keyed by
SHA-256 of the program), exact interpreter semantics. Gates: HASH OK, defrag/physics-test.sh OK.
- Server (progs.dat, 13477 functions, ~46 MB code, 6 s first compile then cached): about 1.6x faster QC.
- Client CPU-only xdwc2026-5, medians of 3: C-only 1084 fps, interpreter 1086, native 1098 (+1.3%).
  CSQC time is entity field loads missing the cache (2640 fields x 4 B = 10.5 KB per entity), not dispatch.
- Real GPU, same demo: main thread ~76% busy; Mesa's two driver threads ~21%; gallium in the main thread ~5%.

Gate 2 built: tools/compare.sh (prvm_statehash, deterministic clock in that mode), statediff.py names what
differs. Native vs interpreter: identical on every frame of all 5 demos (dfwc2019-3 only its first 1029
frames, Mesa noop crashes); a one-cvar change (cl_bob) differs from frame 0, so the check is sensitive.

Frame-time hitches: each demo has one 18-20 ms frame ~0.4 s in, from lazy font glyph rendering (FreeType),
JPEG decode and zlib inflate on first use. Inside the hitch: FreeType ~25%, JPEG ~12%, driver texture upload
~15%, rest spread out, so a glyph/image cache would shorten the frame but not remove it. Not done yet.

Tools added: ftime.so/ftime.sh (per-frame swap and GPU times), frames.py (1%/0.1% lows, spikes),
spikes.py, qchot.py, progs.py (progs.dat reader), ab.sh (alternating A/B with medians).
