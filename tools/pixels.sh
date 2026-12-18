#!/bin/bash
# pixels.sh <demo> "<engine A> [args]" "<engine B> [args]"  -> SAME or the frames whose pixels differ
# Gate 3 of PLAN.md. Plays the demo on the real GPU with each engine under prvm_statehash timing (deterministic)
# and saves frames FRAMES (default every 150th up to 2100) as TGA, then compares them byte for byte and with
# ImageMagick (AE = number of differing pixels). Shots stay in work/pixels-{0,1} until the next run.
source "$(dirname "$0")/common.sh"
d=$1; shift
frames=${FRAMES:-$(seq -s' ' 150 150 2100)}
i=0
for e in "$@"; do
	read -r -a ea <<< "$e"
	rm -rf "$T/data/shots" "$W/pixels-$i"
	NOOP= "$ROOT/tools/bench.sh" "${ea[0]}" "$d" "${ea[@]:1}" +prvm_statehash 1 +host_framerate 0.002 \
		+r_shotframes "$frames" > /dev/null 2>&1
	mv "$T/data/shots" "$W/pixels-$i" 2>/dev/null || { echo "no shots from $e"; exit 2; }
	i=$((i + 1))
done
n=0; bad=0
for a in "$W"/pixels-0/*.tga; do
	b="$W/pixels-1/$(basename "$a")"; n=$((n + 1))
	if [ ! -e "$b" ]; then echo "missing in B: $(basename "$a")"; bad=$((bad + 1)); continue; fi
	cmp -s "$a" "$b" && continue
	ae=$(magick compare -metric AE "$a" "$b" null: 2>&1)
	echo "$(basename "$a"): $ae pixels differ"; bad=$((bad + 1))
done
[ "$n" -gt 0 ] || { echo "no frames saved"; exit 2; }
[ "$bad" -eq 0 ] && { echo "SAME $n frames"; exit 0; }
echo "DIFFERENT: $bad of $n frames"; exit 1
