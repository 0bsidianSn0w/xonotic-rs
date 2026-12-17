#!/bin/bash
# bench.sh <engine> <demo> [engine args]  -> timedemo summary line
# env: NOOP=1 (default) CPU only via GALLIUM_NOOP (crashes inside Mesa on mv-dfwc2019-3), NOOP= real GPU offscreen
#      PRE="cmd" prefix (e.g. tools/samp out.txt), W/H resolution
source "$(dirname "$0")/common.sh"
e=$1; d=$2; shift 2
rm -f "$T/data/benchmark.log"
SDL_VIDEODRIVER=offscreen SDL_AUDIODRIVER=dummy GALLIUM_NOOP=${NOOP-1} vblank_mode=0 iso timeout 300 nice -n 10 $PRE "$e" \
	-xonotic -basedir /usr/share/xonotic -userdir "$T" -nosound +exec user-gfx.cfg +vid_fullscreen 0 \
	+vid_width ${W:-1920} +vid_height ${H:-1080} +cl_minfps 0 +cl_allow_uid2name 1 "$@" -benchmark "$d" > "$T/bench.out" 2>&1
grep -ahE 'frames.*seconds' "$T/data/benchmark.log" "$T/bench.out" | sed 's/\x1b\[[0-9;]*m//g' | tail -1
