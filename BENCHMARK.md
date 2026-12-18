# Benchmark: stock Xonotic vs xonotic-rs

18 December 2026 · Linux · 1920 × 1080 · the real GPU · your own config

**In live play, xonotic-rs ran 28.5% faster than the stock client from your package manager.** Its 1% lows were
24% higher, and its slowest frames (p99) were 17% shorter. xonotic-rs was faster in every run. Demo playback
agrees: +27% to +57% on four of five maps, and +14% on the fifth (nood-4_den).

## Live play (the main test)

Each run starts a fresh local dedicated server: the packaged stock one, XDF rules, loopback only. The client joins
and strafe-jumps in circles for 45 s. The measurement covers the 40.5 s of steady play in each run and excludes
joining, loading and shutdown. Map: xdwc2026-5. The order of the two engines alternated between rounds.

| Engine | Run | Average fps | 1% low | 0.1% low | p99 frame time |
|---|---:|---:|---:|---:|---:|
| Stock | 1 | 603 | 395 | 294 | 2.27 ms |
| Stock | 2 | 600 | 441 | 376 | 2.13 ms |
| xonotic-rs | 1 | 787 | 535 | 469 | 1.76 ms |
| xonotic-rs | 2 | 758 | 502 | 450 | 1.88 ms |
| **Stock (median)** | | **601** | **418** | **335** | **2.20 ms** |
| **xonotic-rs (median)** | | **773** | **518** | **459** | **1.82 ms** |
| **Difference** | | **+28.5%** | **+24%** | **+37%** | **−17%** |

The slowest xonotic-rs run was still 26% faster than the fastest stock run. Stock was very consistent: 600 and
603 fps. With two runs per engine no statistical test can give significance (the smallest possible p is 0.33),
but the gap (172 fps) is many times the spread between runs (3 fps for stock, 29 for xonotic-rs).

## Demo playback (supporting, incomplete)

These numbers come from the longer test that was stopped at your request. Each is the timedemo fps of one or two
runs on the real GPU. They are less certain than the live numbers. Variants:

- **c**: our engine fork with no Rust (`XRS_DIR=`).
- **noqc**: the Rust ports, with QuakeC interpreted as in stock.
- **xrs**: the default build (the Rust ports plus native QuakeC).
- **xrs-p0**: the default build with `r_bufferdata_persistent 0`.

| Demo | Stock | c | noqc | xrs | xrs-p0 |
|---|---:|---:|---:|---:|---:|
| mv-xdwc2026-5 | 636 | 945 | 936 | 876 | 817 |
| mv-stock | 624 | 894 | 960 | 822 | 816 |
| mv-kool_longgrass | 533 | 880 | 903 | 836 | 944 |
| mv-nood-4_den | 850 | 996 | 843 | 971 | 901 |
| mv-dfwc2019-3 | 546 | 884 | 737 | 692 | 664 |

What this shows, with the caveat of one or two runs each:

- **All of our builds beat stock by a wide margin** on four of the five maps. Most of the gain is in the C engine
  fork (rendering, visibility and memory-layout work). The plain C build is already ahead of stock.
- **In demo playback, native QuakeC does not beat the interpreter here:** xrs is level with or below noqc and c
  on most maps. This is a real finding, and it has to be checked properly before anyone claims a QuakeC speed-up
  on this machine. Live play, which runs much more QuakeC per frame (prediction, HUD), is where the default build
  showed its +28%. This session did not measure live play for c and noqc.
- **Persistent buffers** (`r_bufferdata_persistent`) on this AMD GPU: turning them off was slower on three maps and
  faster on one. Your friend's NVIDIA result can't be judged from this machine.

## About your friend's result

His test compared xonotic-rs with an older autobuild of a different engine revision, on NVIDIA at 1440p. Here,
on AMD, the same comparison (against your packaged stock) favours xonotic-rs clearly. He also saw higher fps for
xonotic-rs in live play. So the most likely explanations for his demo result are:

- an NVIDIA-specific cost, most likely the persistently mapped buffers;
- native QuakeC not helping in demo playback, as above.

One run of his demo with `+r_bufferdata_persistent 0` would test the first.

## Setup

- **Machine:** Ryzen 5 PRO 4650U, Radeon Renoir iGPU (radeonsi, Mesa 26.3.2), kernel 7.3.8-cachyos, on AC power
  with the performance power profile. No system settings were changed.
- **Stock:** `/usr/bin/xonotic-sdl` from `xonotic-autobuild 20261021-1`.
- **xonotic-rs:** revision `a2f920d` (engine `f9adfe91`), built with `engine/defrag/build.sh`, no profile-guided
  optimisation.
- **Settings:**
  - Both engines read the same copy of your `~/.xonotic/data/config.cfg`, recopied before every run into a
    throwaway user dir (`work/fb-ud-*`). Nothing was written to `~/.xonotic`.
  - Overrides, applied only where a benchmark needs them: windowed 1920 × 1080 offscreen, `vid_vsync 0`,
    `cl_maxfps 0`, and `cl_minfps 0`. Your `cl_minfps 400` lowers detail whenever a frame is slow, so each engine
    would otherwise render different work.
  - Sound on (SDL dummy device; the mixer still runs). Loopback-only network namespace.
- **Frame timing:** `tools/ftime.so` logs the start of every buffer swap, with GPU queries off (`FTIME_NOGPU=1`) so
  the logger adds no GL work. In demo runs, the logged frames match the engine's own timer to within 0.04 ms.
- **Metrics:**
  - Average fps = frames ÷ time.
  - 1% and 0.1% low = fps of the mean of the slowest 1% and 0.1% of frame intervals.
  - p99 = 99th percentile frame time.
- **Limits:**
  - One map and two rounds per engine for live play.
  - The scripted movement depends on timing, so the paths in the two engines are similar but not identical.
  - Offscreen rendering skips the compositor, so absolute fps in a real fullscreen window will differ. The ratio
    between engines should hold.

## Reproduce

```bash
tools/livebench.sh work/lb 2 45 "xdwc2026-5" stock=/usr/bin/xonotic-sdl xrs=$PWD/engine/bin/xonotic-defrag
```

```bash
LIVE=45 LABELS="stock xrs" python3 tools/fbstats.py work/lb stock stock xrs
```

`tools/fullbench.sh` runs the full demo test: every engine variant, real GPU and CPU-only, rotating order, with a
warm-up run.
