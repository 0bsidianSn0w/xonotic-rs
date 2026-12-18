# Prompt for the session that does the work

Start a session in ~/workGeneral/projects/claude/xonotic-rs (so CLAUDE.md loads) and give it this:

---

You're re-implementing the Xonotic client engine (DarkPlaces) in Rust, piece by piece, so it plays exactly the
same on public servers (especially DeFrag / exe.pub) but runs faster: higher fps, better 1% lows, lower input lag.

Read CLAUDE.md, then PLAN.md (goal, measured starting point, gates, phases), then engine/DEFRAG.md and
engine/CLAUDE.md (the C fork you're building on and what was already tried).

Rules that can't bend:
- Must stay compatible with public servers and bit-exact with upstream physics: tools/hash.sh prints HASH OK.
- No movement automation or anything a server could see as different.
- Test only through tools/ (loopback-only namespace, throwaway dirs in work/). Never write ~/.xonotic.
- Commit small, signed steps; push engine/ changes to its own repo first, then the submodule pointer here.
- Tell me honestly what was verified and what wasn't. If a step doesn't measurably help, revert it and say so.

I'm often AFK: keep going on your own, and record and revert any system setting you change.

Okay, all that above is roughly right, just wanted to put it in my (human) words.
I want xonotic to run faster than every, taking advantage of any resources it can use to maximise FPS and minimise 1% lows, ping, input latency, etc.
as long as it has the same outcome, you do not need to do things internally the same at all! do what is most efficient. It must, on the outside, appear exactly, and I mean exactly, the same as the base xonotic client.
You may change it to say xonotic-rs or whatever on the homescreen as an indicator, but other than that, remove the rest. You may use referance materials from /home/awkgnu/workGeneral/projects/claude/xonotic-defrag/

Any questions?
