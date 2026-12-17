# sourced by the other tools
[ -n "${BASH_SOURCE[0]}" ] || { echo "tools/common.sh needs bash" >&2; return 1 2>/dev/null || exit 1; }
ROOT=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
W=$ROOT/work            # throwaway user dirs, never ~/.xonotic
T=$W/client; SRV=$W/server
ENGINE_DEFAULT=$ROOT/engine/bin/xonotic-defrag
setup_dirs() {
	mkdir -p "$T/data" "$SRV/data"
	for f in ~/.xonotic/data/*.pk3; do [ -e "$f" ] || continue
		ln -sfn "$f" "$T/data/"; ln -sfn "$f" "$SRV/data/"; done
	cp "$ROOT/tools/env/user-gfx.cfg" "$T/data/"; cp "$ROOT/tools/env/server.cfg" "$SRV/data/"
	for d in "$ROOT"/demos/*.dem; do [ -e "$d" ] && ln -sfn "$d" "$T/data/"; done
	[ -e "$ROOT/tools/samp" ] || gcc -O2 -o "$ROOT/tools/samp" "$ROOT/tools/samp.c"
	[ -e "$ROOT/tools/pstat" ] || gcc -O2 -o "$ROOT/tools/pstat" "$ROOT/tools/pstat.c"
	[ -e "$ROOT/tools/swapt.so" ] || gcc -shared -fPIC -O2 -o "$ROOT/tools/swapt.so" "$ROOT/tools/swapt.c" -ldl
}
# loopback-only network namespace: test clients must not reach the public key server
iso() { unshare -rn --map-current-user --keep-caps bash -c 'ip link set lo up || exit 99; exec "$@"' _ "$@"; }
setup_dirs
