#!/bin/bash
# maps.sh <engine A> <engine B> [map...]  -> SAME for each map, or the first differing line
# Plays a short deterministic bot match (as hash.sh does on finalrage) on every installed map, or on those given, with
# each engine and compares the event logs and what the map loader printed. Shows that maps load to the same collision
# data and entities. JOBS matches run at once (default 4), each game lasts MINUTES (default 0.5).
source "$(dirname "$0")/common.sh"
a=$1; b=$2; shift 2
DATA=/usr/share/xonotic/data
list_maps() {
	for p in "$DATA"/*maps*.pk3 ~/.xonotic/data/*.pk3; do unzip -Z1 "$p" 'maps/*.bsp' 2>/dev/null; done \
		| sed -n 's#^maps/\([^/_][^/]*\)\.bsp$#\1#p' | sort -u
}
play() { # engine map output
	local u pid i; u=$(mktemp -d -p "$W") || return
	mkdir -p "$u/data"
	for f in ~/.xonotic/data/*.pk3; do [ -e "$f" ] && ln -s "$f" "$u/data/"; done
	unzip -p "$DATA/xonotic-rsync-data.pk3" serverbench.cfg \
		| sed "s/^map .*/map $2/; s/^timelimit_override .*/timelimit_override ${MINUTES:-0.5}/; s/^\(maxplayers\|bot_number\) .*/\1 12/" > "$u/data/mapbench.cfg"
	iso "$1" -dedicated -xonotic -basedir /usr/share/xonotic -noconfig -userdir "$u" +sys_stdout_blocks 1 +exec mapbench.cfg > "$u/out" 2>&1 &
	pid=$!
	# after the match the server stays up for a long time, so it is stopped at its last message
	for ((i = 0; i < 600; i++)); do
		kill -0 $pid 2>/dev/null || break
		grep -aq '^Redirecting: 0 clients' "$u/out" && break
		sleep 0.2
	done
	pkill -KILL -P $pid; wait $pid 2>/dev/null
	sed 's/\x1b\[[0-9;]*m//g' "$u/out" | grep -aE '^:|Mod_|Collision|^Host_Error|rror:' | grep -avE '^:(gamestart|anticheat):' > "$3"
	rm -rf "${u:?}"
}
check() {
	local o; o=$(mktemp -d -p "$W") || return
	play "$1" "$3" "$o/a"; play "$2" "$3" "$o/b"
	local n; n=$(grep -ac '^:' "$o/a")
	if [ "$n" -eq 0 ]; then echo "$3: NO EVENTS (did not start)"
	elif cmp -s "$o/a" "$o/b"; then echo "$3: SAME $n events"
	else echo "$3: DIFFERENT"; diff "$o/a" "$o/b" | head -4; fi
	rm -rf "${o:?}"
}
export -f play check iso; export W DATA MINUTES
{ if [ $# -gt 0 ]; then printf '%s\n' "$@"; else list_maps; fi; } | xargs -P "${JOBS:-4}" -I{} bash -c 'check "$@"' _ "$a" "$b" {} | tee "$W/maps.txt"
! grep -qE 'DIFFERENT|NO EVENTS' "$W/maps.txt"
