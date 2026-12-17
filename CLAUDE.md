# xonotic-rs

A from-scratch, faster re-implementation of the Xonotic client engine (DarkPlaces), done piece by piece in Rust
until nothing of the old engine is left. Read PLAN.md before doing anything. PROMPT.md is the brief that started it.

- `engine/` is a git submodule: our DarkPlaces fork xonotic-defrag (its own repo, own CLAUDE.md, DEFRAG.md). Rust
  parts are linked into it and replace C subsystems one at a time. Commit engine changes in the submodule, push
  it, then commit the new submodule pointer here.
- Hard rules: public server compatible, physics/prediction bit-exact with upstream, no movement automation.
  `tools/hash.sh` must print HASH OK after every change that can touch game logic.
- Tests only through `tools/` (loopback-only namespace, throwaway user dirs in `work/`). Never use or write
  `~/.xonotic` except to symlink its pk3 maps, never contact public servers.
- `demos/` holds local recordings (gitignored). If it's empty, make new ones with `tools/net.sh`.
- Machine: Ryzen 5 PRO 4650U, Renoir iGPU (radeonsi), 1080p60 panel, one busy core and 11 idle.
