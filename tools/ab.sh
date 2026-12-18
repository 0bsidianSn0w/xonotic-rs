#!/bin/bash
# ab.sh <rounds> <demo> <engine A> [<engine B> ...]  -- alternates engines, prints median timedemo fps of each
# Engine may carry arguments: "path +cvar value". env as bench.sh (NOOP, W, H).
source "$(dirname "$0")/common.sh"
r=$1; d=$2; shift 2
declare -A res
for i in $(seq "$r"); do
	for e in "$@"; do
		read -r -a ea <<< "$e"   # "path +cvar value" -> path, then demo, then args
		f=$("$ROOT/tools/bench.sh" "${ea[0]}" "$d" "${ea[@]:1}" | awk '{print $5}')
		res[$e]+="$f "
	done
done
for e in "$@"; do
	echo "$(echo ${res[$e]} | tr ' ' '\n' | sort -g | awk '{a[NR]=$1} END {printf "median %7.1f  min %7.1f  max %7.1f", a[int((NR+1)/2)], a[1], a[NR]}')  $e"
done
