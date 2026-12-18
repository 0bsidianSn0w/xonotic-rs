#!/bin/bash
# compare.sh <demo> "<engine A> [args]" "<engine B> [args]"  -> SAME or first differing frame
# Plays the demo with each engine (CPU only) and compares the per-frame hash of the client VM's globals and
# entity fields (prvm_statehash), with frame time locked (host_framerate) so runs are deterministic. Gate 2 of PLAN.md: e.g. compare.sh d "bin +prvm_native 0" "bin +prvm_native 1"
source "$(dirname "$0")/common.sh"
d=$1; shift
i=0
for e in "$@"; do
	read -r -a ea <<< "$e"
	"$ROOT/tools/bench.sh" "${ea[0]}" "$d" "${ea[@]:1}" +prvm_statehash 1 +host_framerate 0.002 > /dev/null 2>&1
	sed 's/\x1b\[[0-9;]*m//g' "$T/bench.out" | grep -a '^statehash ' > "$W/statehash-$i.txt"
	i=$((i + 1))
done
a="$W/statehash-0.txt"; b="$W/statehash-1.txt"
na=$(wc -l < "$a"); nb=$(wc -l < "$b")
[ "$na" -gt 0 ] || { echo "no statehash lines (engine without prvm_statehash?)"; exit 2; }
if cmp -s "$a" "$b"; then echo "SAME $na frames"; exit 0; fi
echo "DIFFERENT ($na vs $nb frames), first difference:"; diff "$a" "$b" | head -4; exit 1
