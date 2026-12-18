#!/bin/bash
# gltime.sh <engine> <demo> [engine args]  main-thread time per GL function over the timedemo frames only
# (tools/gltime.so, two runs: the first counts frames). Real GPU. Output: work/gltime-<demo>.txt
source "$(dirname "$0")/common.sh"
[ -e "$ROOT/tools/gltime.so" ] || gcc -shared -fPIC -O2 -o "$ROOT/tools/gltime.so" "$ROOT/tools/gltime.c" -ldl
e=$1; d=$2; shift 2
o=$W/gltime-$d.txt
l=$(NOOP= PRE="env LD_PRELOAD=$ROOT/tools/gltime.so" "$ROOT/tools/bench.sh" "$e" "$d" "$@")
total=$(grep -a 'gltime:' "$T/bench.out" | awk '{print $2}')
n=$(echo "$l" | awk '{print $1}')
NOOP= PRE="env LD_PRELOAD=$ROOT/tools/gltime.so GLTIME=$o GLTIME_LAST=$n GLTIME_TOTAL=$total" "$ROOT/tools/bench.sh" "$e" "$d" "$@"
echo "frames $n of $total presented; per frame:"
awk -v n="$n" 'NR>1 && NR<=26 {printf "%8.1f us/frame %7.1f calls/frame %8.3f us/call %-28s avg arg3 %s\n", $1*1000/n, $2/n, $3, $4, $5}' "$o"
