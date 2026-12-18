#!/bin/bash
# ftime.sh <engine> <demo> [engine args]  timedemo with a per-frame log (tools/ftime.so), prints frames.py stats
# env: PRE (wrapper, e.g. tools/samp <out>), XPRELOAD (more LD_PRELOAD libs, e.g. tools/slowcall.so), NOOP=1 (default, CPU only) or NOOP= (real GPU), OUT log path (default work/ftime-<demo>.txt)
source "$(dirname "$0")/common.sh"
[ -e "$ROOT/tools/ftime.so" ] || gcc -shared -fPIC -O2 -o "$ROOT/tools/ftime.so" "$ROOT/tools/ftime.c" -ldl
e=$1; d=$2; shift 2
o=${OUT:-$W/ftime-$d.txt}
l=$(PRE="${PRE:+$PRE }env LD_PRELOAD=$ROOT/tools/ftime.so${XPRELOAD:+:$XPRELOAD} FTIME=$o" "$ROOT/tools/bench.sh" "$e" "$d" "$@"); echo "$l"
python3 "$ROOT/tools/frames.py" "$o" "$(echo "$l" | awk '{print $1}')" ${SPIKES:+"$SPIKES"}
