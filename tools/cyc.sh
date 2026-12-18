#!/bin/bash
# cyc.sh <rounds> <demo> "<engine A> [args]" "<engine B> [args]"  alternating CPU-only runs counted with tools/pstat:
# user-mode instructions and cycles of the whole run (load + timedemo). Much less sensitive to other programs
# on the machine than fps; compare the medians.
# Caveat: it counts the whole run, and loading dominates (a CPU-only timedemo of mv-xdwc2026-5 is under 2 s of a
# ~38 s run), so it shows load-time changes and hides frame-time ones. For frames use ab.sh on a quiet machine.
source "$(dirname "$0")/common.sh"
n=$1; d=$2; shift 2
for i in $(seq 1 "$n"); do
	k=0
	for e in "$@"; do
		read -r -a ea <<< "$e"
		PSTAT_OUT="$W/cyc-$k-$i.txt" PRE="$ROOT/tools/pstat" "$ROOT/tools/bench.sh" "${ea[0]}" "$d" "${ea[@]:1}" > /dev/null
		k=$((k + 1))
	done
done
k=0
for e in "$@"; do
	cat "$W"/cyc-$k-*.txt | awk -v e="$e" '{i[NR]=$1; c[NR]=$3} END {n=asort(i); asort(c); printf "median %.3f Ginstr %.3f Gcyc (min %.3f max %.3f)  %s\n", i[int((n+1)/2)], c[int((n+1)/2)], c[1], c[n], e}'
	rm -f "$W"/cyc-$k-*.txt
	k=$((k + 1))
done
