# xonotic-rs

A faster Xonotic client engine. It starts from DarkPlaces (the Xonotic engine) and replaces it piece by piece
with Rust, the Ship of Theseus way, while playing exactly like the stock client on public servers.

- **Same game.** Physics and prediction are bit-exact with upstream, the network protocol is unchanged, and
  rendering is pixel-identical. There is no movement automation of any kind.
- **Faster.** QuakeC (the game logic) is compiled to native code with Cranelift and cached (`crates/qcjit`);
  hot engine code moves to Rust (`crates/xrs`) only where it is exact and not slower.
- **Checked.** Every Rust port has a differential test that runs the original C on the same random and edge
  case inputs and compares the results byte for byte. Each test is also checked to fail when one operation in
  the port is changed. The tools in `tools/` compare whole games: physics hashes against upstream, per-frame
  client state and screenshots from demos, and speed.

`engine/` is a git submodule: [xonotic-defrag](https://github.com/0bsidianSn0w/xonotic-defrag), the DarkPlaces
fork the Rust parts are linked into. `PLAN.md` has the plan, the port order and every measured result.

## What is in Rust so far

- QuakeC: native code for the client and menu VMs (x86-64 Linux, BSD and macOS; elsewhere it is interpreted as
  before).
- Collision: the BIH tree (build and trace walks), traces against brushes and triangles, box brushes, entity
  clips and their front-ends, the trace cache, building collision brushes at map load, and the client's traces
  through the world and entities.
- Dynamic meshes (text, HUD): vertex welding and triangles.

## Speed

In live play xonotic-rs runs about 28% faster than the stock client; see [BENCHMARKING.md](BENCHMARKING.md) for
the numbers, the method and how to run the benchmarks yourself.

## Downloads

Every push to `main` that builds is published as the
[latest pre-release](https://github.com/0bsidianSn0w/xonotic-rs/releases/tag/latest) (Linux, macOS, Windows).

## Building

You need git, a C compiler, make, Rust (stable, from [rustup](https://rustup.rs)), and SDL2, zlib and libjpeg
development files. Clone with the submodule:

```sh
git clone --recursive https://github.com/0bsidianSn0w/xonotic-rs.git
cd xonotic-rs
```

The result is `engine/bin/xonotic-defrag` (`.exe` on Windows). Set `PORTABLE=1` for a binary meant for other
machines; without it the C is tuned for your CPU (`-mtune=native`, which never changes results).

### Linux

```sh
sudo apt install build-essential libsdl2-dev libjpeg-dev zlib1g-dev   # Debian, Ubuntu
sudo pacman -S base-devel sdl2 libjpeg-turbo zlib                      # Arch
engine/defrag/build.sh
```

### macOS (Apple Silicon; Intel builds from source the same way)

```sh
xcode-select --install
brew install sdl2 jpeg-turbo
engine/defrag/build.sh
```

### Windows

Install [MSYS2](https://www.msys2.org) and [rustup](https://rustup.rs), then in the **MSYS2 MINGW64** shell:

```sh
pacman -S make mingw-w64-x86_64-gcc mingw-w64-x86_64-SDL2 mingw-w64-x86_64-zlib mingw-w64-x86_64-libjpeg-turbo
rustup target add x86_64-pc-windows-gnu
export PATH="$PATH:$(cygpath "$USERPROFILE")/.cargo/bin"
engine/defrag/build.sh
```

Copy `SDL2.dll` (and `libjpeg-8.dll`, `zlib1.dll`) from `C:\msys64\mingw64\bin` next to the `.exe`.

### Options

- `XRS_DIR= engine/defrag/build.sh` builds the plain C engine, without any Rust.
- `XRS_NOQC=1` keeps the Rust ports but interprets QuakeC.
- `engine/defrag/train.sh` records a profile for a profile-guided build (gcc only), then run `build.sh` again.

## Running

The binary uses the game data of an installed Xonotic. For example on Linux with the game in
`/usr/share/xonotic`:

```sh
engine/bin/xonotic-defrag -xonotic -basedir /usr/share/xonotic
```

On macOS and Windows, point `-basedir` at the folder that contains Xonotic's `data` folder. `engine/defrag/
xonotic-defrag` is a launcher that also sets a few input-lag settings (see `engine/DEFRAG.md`).

## Platform status

Linux x86-64 is where this is developed and where every gate runs. The macOS and Windows builds are compiled
by CI on every push but not yet tested in play. On Windows and Apple Silicon QuakeC is interpreted (its native
compiler emits x86-64 System V code only so far), so those builds run the Rust ports with the stock interpreter.

## Licence and credits

GPL version 2 or (at your option) any later version, as DarkPlaces (`LICENSE`).

xonotic-rs is a translation and derivative of **DarkPlaces** (Ashley Rose Hale (LadyHavoc), David Knapp
(Cloudwalk), Rudolf Polzer (divVerent) and the many contributors listed in
[engine/CREDITS.md](https://github.com/0bsidianSn0w/xonotic-defrag/blob/main/CREDITS.md)), which is in turn based
on the **Quake** engine by id Software (Copyright (C) 1996-1997 Id Software, Inc.). Translating that code to Rust
does not change who wrote it: every Rust file ported from the engine's C keeps the copyright notices of the C
files it was translated from, names those files, and is under the same licence. The engine's full history is in
its git log. The game itself, its QuakeC and its data are the work of the
[Xonotic](https://xonotic.org) team and are not part of this repository.
