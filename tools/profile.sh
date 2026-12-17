#!/bin/bash
# profile.sh <engine> <demo>  sampling profile of the main thread (perf_event, no perf needed)
# Needs an unstripped engine (engine/defrag/build.sh with STRIP=:), else names are wrong.
# The engine file name must contain "sym" for sym.py to resolve its symbols, so it is copied.
source "$(dirname "$0")/common.sh"
cp "$1" "$W/engine-sym"
PRE="$ROOT/tools/samp $W/samp.txt" "$ROOT/tools/bench.sh" "$W/engine-sym" "$2" "${@:3}"
python3 "$ROOT/tools/sym.py" "$W/samp.txt" 2 | head -70
