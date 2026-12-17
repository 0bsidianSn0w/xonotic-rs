# Prompt for the session that does the work

Start a session in ~/workGeneral/projects/claude/xonotic-rs (so CLAUDE.md loads) and give it this:

---

You're re-implementing the Xonotic client engine (DarkPlaces) in Rust, piece by piece, so it plays exactly the
same on public XDF/DeFrag servers but runs faster: higher fps, better 1% lows, lower input lag.

Read CLAUDE.md, then PLAN.md (goal, measured starting point, gates, phases), then engine/DEFRAG.md and
engine/CLAUDE.md (the C fork you're building on and what was already tried).

Do phase 0 first: measure GPU time per frame and real per-frame 1% / 0.1% lows with the causes of spikes, on all
demos in demos/, for the current engine (engine/bin/xonotic-defrag, build it with engine/defrag/build.sh;
train it with engine/defrag/train.sh demos/*.dem for profile-guided optimisation). Write the results into PLAN.md
and report them to me with what they mean for phases 2-4 before going further.

Then phase 1 (harness) and phase 2 (Cranelift QuakeC compiler), each step passing every gate in PLAN.md.

Rules that can't bend:
- Must stay compatible with public servers and bit-exact with upstream physics: tools/hash.sh prints HASH OK.
- No movement automation or anything a server could see as different.
- Test only through tools/ (loopback-only namespace, throwaway dirs in work/). Never write ~/.xonotic.
- Commit small, signed steps; push engine/ changes to its own repo first, then the submodule pointer here.
- Tell me honestly what was verified and what wasn't. If a step doesn't measurably help, revert it and say so.

I'm often AFK: keep going on your own, and record and revert any system setting you change.
