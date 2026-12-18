#!/bin/bash
# fullbench.sh <outdir> <rounds> <gpu|cpu> "<demo> ..." <label=engine [+cvar value ...]> ...
# Full A/B benchmark with the user's own settings:
# - every engine gets its own throwaway user dir (work/fb-ud-<label>) holding a fresh copy of
#   ~/.xonotic/data/config.cfg before every run (read only; nothing is written back to ~/.xonotic)
# - the only overrides are what a benchmark needs: windowed 1920x1080 offscreen, vsync off, fps uncapped,
#   cl_minfps 0 (the user's 400 would lower detail whenever a frame is slow, so engines would render different work)
# - sound on (SDL dummy device, the mixer still runs), loopback-only namespace
# - one unrecorded warm-up run per engine and demo (disk cache, native QuakeC cache), then <rounds> rounds;
#   within a round the engine order rotates so no engine always runs first or last
# - per-frame times from tools/ftime.so without GPU queries; per run: <label>-<demo>-<round>.{ftime,res}
# gpu = the real GPU (radeonsi), cpu = GALLIUM_NOOP (no GPU work at all: CPU cost only)
source "$(dirname "$0")/common.sh"
out=$1; rounds=$2; mode=$3; read -r -a demos <<< "$4"; shift 4
mkdir -p "$out"
[ -e "$ROOT/tools/ftime.so" ] || gcc -shared -fPIC -O2 -o "$ROOT/tools/ftime.so" "$ROOT/tools/ftime.c" -ldl
labels=(); declare -A spec
for s in "$@"; do l=${s%%=*}; labels+=("$l"); spec[$l]=${s#*=}
	ud=$W/fb-ud-$l; mkdir -p "$ud/data"
	for f in ~/.xonotic/data/*.pk3; do ln -sfn "$f" "$ud/data/"; done
	for d in "$ROOT"/demos/*.dem; do ln -sfn "$d" "$ud/data/"; done
done
noop=; [ "$mode" = cpu ] && noop=1
run() { # label demo tag
	local l=$1 d=$2 tag=$3 ud=$W/fb-ud-$1; local -a e; read -r -a e <<< "${spec[$l]}"
	cp ~/.xonotic/data/config.cfg "$ud/data/config.cfg"
	rm -f "$ud/data/benchmark.log"
	iso env SDL_VIDEODRIVER=offscreen SDL_AUDIODRIVER=dummy vblank_mode=0 ${noop:+GALLIUM_NOOP=1} \
		LD_PRELOAD="$ROOT/tools/ftime.so" FTIME="$out/$l-$d-$tag.ftime" FTIME_NOGPU=1 \
		timeout 900 "${e[0]}" -xonotic -basedir /usr/share/xonotic -userdir "$ud" \
		+vid_fullscreen 0 +vid_width 1920 +vid_height 1080 +vid_vsync 0 +cl_maxfps 0 +cl_minfps 0 \
		"${e[@]:1}" -benchmark "$d" > "$out/$l-$d-$tag.log" 2>&1
	grep -ahE 'frames.*seconds' "$ud/data/benchmark.log" "$out/$l-$d-$tag.log" 2>/dev/null | sed 's/\x1b\[[0-9;]*m//g' | tail -1 > "$out/$l-$d-$tag.res"
	echo "$(date +%T) $mode $l $d $tag: $(cat "$out/$l-$d-$tag.res")"
}
n=${#labels[@]}
for d in "${demos[@]}"; do for l in "${labels[@]}"; do run "$l" "$d" warm; done; done
for r in $(seq "$rounds"); do
	for d in "${demos[@]}"; do
		for i in $(seq 0 $((n - 1))); do run "${labels[$(( (i + r) % n ))]}" "$d" "r$r"; done
	done
done
echo done
