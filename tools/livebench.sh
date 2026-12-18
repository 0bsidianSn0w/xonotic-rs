#!/bin/bash
# livebench.sh <outdir> <rounds> <seconds> "<map> ..." <label=engine [+cvar value ...]> ...
# Live play instead of demo playback: per run a fresh unmodified packaged dedicated server (XDF rules, loopback
# only) and the client under test, which joins and strafes in circles for <seconds> (same script as tools/net.sh).
# Client settings as tools/fullbench.sh: the user's config.cfg (fresh copy per run, user dir work/fb-ud-<label>),
# windowed 1920x1080 offscreen on the real GPU, vsync off, cl_maxfps 0, cl_minfps 0, sound on (dummy device).
# Frame log <label>-<map>-<round>.ftime; tools/fbstats.py --live measures the steady part of the play time.
# The path a run takes depends on timing, so live runs are less repeatable than demos; hence several rounds.
source "$(dirname "$0")/common.sh"
out=$1; rounds=$2; n=$3; read -r -a maps <<< "$4"; shift 4
mkdir -p "$out"
labels=(); declare -A spec
for s in "$@"; do l=${s%%=*}; labels+=("$l"); spec[$l]=${s#*=}
	ud=$W/fb-ud-$l; mkdir -p "$ud/data"
	for f in ~/.xonotic/data/*.pk3; do ln -sfn "$f" "$ud/data/"; done
done
run() { # label map tag
	local l=$1 m=$2 tag=$3 ud=$W/fb-ud-$1; local -a e; read -r -a e <<< "${spec[$l]}"
	cp ~/.xonotic/data/config.cfg "$ud/data/config.cfg"
	cat > "$ud/data/play.cfg" <<C
cl_autodemo 0
cl_welcome 0
cl_yawspeed 100
alias s1 "+forward; -moveleft; +moveright; -left; +right"
alias s2 "+forward; -moveright; +moveleft; -right; +left"
alias lp "s1; defer 0.7 s2; defer 1.4 lp"
alias go "cmd join; defer 1 \"+jump; lp\""
alias st "-jump; -forward; stop"
connect 127.0.0.1:26999
defer 10 go
defer $((n+10)) "st"
defer $((n+11)) "quit"
C
	local slog=$out/$l-$m-$tag.server.log
	iso bash -c '
	(sleep '$((n+45))'; echo quit) | timeout '$((n+50))' /usr/bin/xonotic-dedicated -xonotic -basedir /usr/share/xonotic -userdir '"$SRV"' -ip 127.0.0.1 +net_address_ipv6 ::1 -port 26999 +exec server.cfg +map '"$m"' > '"$slog"' 2>&1 &
	for i in $(seq 60); do grep -aq "Server spawned\\|listening on address" '"$slog"' && break; sleep 1; done; sleep 3
	env SDL_VIDEODRIVER=offscreen SDL_AUDIODRIVER=dummy vblank_mode=0 LD_PRELOAD='"$ROOT/tools/ftime.so"' FTIME='"$out/$l-$m-$tag.ftime"' FTIME_NOGPU=1 \
		timeout '$((n+60))' "$@" -xonotic -basedir /usr/share/xonotic -userdir '"$ud"' \
		+vid_fullscreen 0 +vid_width 1920 +vid_height 1080 +vid_vsync 0 +cl_maxfps 0 +cl_minfps 0 +exec play.cfg > '"$out/$l-$m-$tag.log"' 2>&1
	kill %1 2>/dev/null; wait' _ "${e[@]}"
	echo "$(date +%T) live $l $m $tag: $(wc -l < "$out/$l-$m-$tag.ftime" 2>/dev/null) frames logged"
}
nl=${#labels[@]}
for r in $(seq "$rounds"); do
	for m in "${maps[@]}"; do
		for i in $(seq 0 $((nl - 1))); do run "${labels[$(( (i + r) % nl ))]}" "$m" "r$r"; done
	done
done
echo done
