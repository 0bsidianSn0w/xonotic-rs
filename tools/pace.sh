#!/bin/bash
# pace.sh <engine> <tag> [args]  live session via net.sh, logs the time of the first input poll after every swap
# (= when input is sampled), then prints frame interval stats. FPS env sets cl_maxfps.
source "$(dirname "$0")/common.sh"
e=$1; t=$2; shift 2
printf '#!/bin/bash\nexec env SWAPT=%s LD_PRELOAD=%s %s "$@"\n' "$W/pace-$t" "$ROOT/tools/swapt.so" "$e" > "$W/c-$t.sh"; chmod +x "$W/c-$t.sh"
"$ROOT/tools/net.sh" "$W/c-$t.sh" xdwc2026-5 pace$t 25 "$@" > /dev/null
python3 "$ROOT/tools/pace.py" "$W/pace-$t"
