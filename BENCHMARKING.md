# Benchmarking

How xonotic-rs is benchmarked against the stock Xonotic client, and the latest results.

## Latest results (23 December 2026)

**With heavy graphics settings both our builds ran about 28% faster than the stock client, in demos and in live play,
and without its frequent stutters. The eleven ports of batches 7 and 8 made no measurable difference to fps.**

The player config now has reflective water, bloom, realtime world lighting, relief mapping and `gl_picmip -2`, so
fps are far below those of 18 December and the two sets can't be compared directly.
**main** is batch 6 (`02c709a`), **new** the same plus eleven ports (before `cmdcvar`). Tools as below,
engine order rotating.

| Test, heavy settings, 1080p | Stock | main | new | new vs stock |
|---|---:|---:|---:|---:|
| Demo mv-kool_longgrass (4 runs) | 371 | 484 | 474 | +28% (p 0.03) |
| Demo mv-xdwc2026-5 (4 runs) | 212 | 270 | 271 | +28% (p 0.11, stock varied 208-260) |
| Live play xdwc2026-5 (3 runs) | 205 | 261 | 261 | +28% (p 0.10, the smallest possible) |
| Live play, 1% low | 31 | 165 | 168 | |
| Live play, frames over 10 ms per run | 42-205 | 0-1 | 0 | |

With light settings (`tools/ab.sh`, 4 runs, median): mv-xdwc2026-5 570 stock, 795 main, 810 new (+42%);
mv-kool_longgrass 446 stock, 738 main, 737 new (+65%).

Limits: one live map; the laptop got very hot (highest sensor 102.5 C), which probably lowers all fps; the cause of
stock's stutters is not known.

## Results of 18 December 2026

**In live play xonotic-rs ran 28.5% faster than the stock client, with 24% higher 1% lows and 17% shorter p99
frames.** It was faster in every run, and in demo playback on every map.

### Live play

A fresh local dedicated server (the packaged stock one, XDF rules, loopback only) and the client under test,
which joins and strafe-jumps in circles for 45 s. The steady 40.5 s of play are measured; joining, loading and
shutdown are not. Map xdwc2026-5, engine order alternating between rounds.

| Engine | Run | Average fps | 1% low | 0.1% low | p99 frame time |
|---|---:|---:|---:|---:|---:|
| Stock | 1 | 603 | 395 | 294 | 2.27 ms |
| Stock | 2 | 600 | 441 | 376 | 2.13 ms |
| xonotic-rs | 1 | 787 | 535 | 469 | 1.76 ms |
| xonotic-rs | 2 | 758 | 502 | 450 | 1.88 ms |
| **Stock (median)** | | **601** | **418** | **335** | **2.20 ms** |
| **xonotic-rs (median)** | | **773** | **518** | **459** | **1.82 ms** |
| **Difference** | | **+28.5%** | **+24%** | **+37%** | **−17%** |

The slowest xonotic-rs run was 26% faster than the fastest stock run. Two runs per engine are too few for a
significance test (the smallest possible p is 0.33), but the 172 fps gap is many times the spread between runs
(3 fps for stock, 29 for xonotic-rs).

### Demo playback (one or two runs each, less certain)

Timedemo fps on the real GPU. Besides stock and the default build (**xrs**), three variants of it separate the
causes: **c** is the engine fork without any Rust (`XRS_DIR=`), **noqc** has the Rust ports but interprets QuakeC
(`XRS_NOQC=1`), **xrs-p0** is the default build with `r_bufferdata_persistent 0`.

| Demo | Stock | c | noqc | xrs | xrs-p0 |
|---|---:|---:|---:|---:|---:|
| mv-xdwc2026-5 | 636 | 945 | 936 | 876 | 817 |
| mv-stock | 624 | 894 | 960 | 822 | 816 |
| mv-kool_longgrass | 533 | 880 | 903 | 836 | 944 |
| mv-nood-4_den | 850 | 996 | 843 | 971 | 901 |
| mv-dfwc2019-3 | 546 | 884 | 737 | 692 | 664 |

- Every build is well ahead of stock (xrs +27% to +57% on four maps, +14% on nood-4_den). Most of that comes from
  the C engine fork itself: rendering, visibility and memory layout work.
- **Open question:** in demo playback, native QuakeC (xrs) is level with or slower than the interpreter (noqc, c)
  on most maps. Live play, which runs far more QuakeC per frame, is where the default build was measured at +28%;
  c and noqc were not measured live yet. This is being investigated.
- Persistently mapped buffers (`r_bufferdata_persistent`, AMD): turning them off was slower on three maps, faster
  on one. Other GPUs, NVIDIA in particular, have not been measured.

### Setup

- Ryzen 5 PRO 4650U, Radeon Renoir iGPU (radeonsi, Mesa 26.3.2), Linux 7.3.8-cachyos, AC power, performance profile.
- Stock: `xonotic-sdl` from `xonotic-autobuild 20261021-1`. xonotic-rs: revision `a2f920d` (engine `f9adfe91`),
  built with `engine/defrag/build.sh`, no profile-guided optimisation.
- Both engines use the same real player config (HUD, graphics, binds), copied fresh before every run into a
  throwaway user dir. Overrides only where a benchmark needs them: windowed 1920 × 1080 offscreen, `vid_vsync 0`,
  `cl_maxfps 0`, `cl_minfps 0` (otherwise detail drops whenever a frame is slow, and the engines render different
  work). Sound on (SDL dummy device, the mixer still runs).
- Limits: one map and two rounds for live play; the scripted movement depends on timing, so the two engines'
  paths are similar but not identical; offscreen rendering skips the compositor, so absolute fps in a real window
  differ (the ratio between engines should hold).

## Running it yourself

Linux, with an installed Xonotic in `/usr/share/xonotic` and xonotic-rs built (`engine/defrag/build.sh`). The tools
only use throwaway user dirs under `work/` and a loopback-only network namespace; they never touch `~/.xonotic`
apart from reading `config.cfg` and linking its map packs.

Live play, stock against xonotic-rs (2 rounds of 45 s on xdwc2026-5, about 5 minutes):

```sh
tools/livebench.sh work/lb 2 45 "xdwc2026-5" stock=/usr/bin/xonotic-sdl xrs=$PWD/engine/bin/xonotic-defrag
LIVE=45 LABELS="stock xrs" python3 tools/fbstats.py work/lb stock stock xrs
```

Demo playback, any number of engines and variants (each `label=binary [+cvar value ...]`), real GPU (`gpu`) or
CPU cost only (`cpu`, Mesa's no-op driver), with a warm-up run and rotating order:

```sh
tools/fullbench.sh work/fb 5 gpu "mv-xdwc2026-5 mv-kool_longgrass" stock=/usr/bin/xonotic-sdl xrs=$PWD/engine/bin/xonotic-defrag
python3 tools/fbstats.py work/fb stock stock xrs
```

`fbstats.py` checks every run (the frame log must match the engine's own timer) and prints per-demo medians,
spreads, exact Mann-Whitney p-values against the baseline, and a geometric mean over all demos.

How numbers are measured: `tools/ftime.so` logs the start of every buffer swap (no GPU queries, so it adds no GL
work). Average fps = frames ÷ time; 1% / 0.1% low = fps of the mean of the slowest 1% / 0.1% of frame intervals;
p99 = 99th percentile frame time.
