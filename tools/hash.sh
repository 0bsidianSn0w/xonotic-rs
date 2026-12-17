#!/bin/bash
# hash.sh [engine] [-dedicated]  Xonotic CI's deterministic 32-bot match, hash of the event log.
# Expected for the installed data = upstream CI EXPECT (cc6cea06...). The packaged autobuild dedicated server does NOT match.
source "$(dirname "$0")/common.sh"
e=${1:-$ENGINE_DEFAULT}; shift
EXPECT=${EXPECT:-cc6cea068237302dc401a12c9c724c8abe4d10b1594cfb9a703a4bf7c948016e492efa4256fadc93e8771b2a8c2e9f407b87801399d2f6d042fd01ec142e50a5}
u=$(mktemp -d -p "$W"); trap 'rm -rf "$u"' EXIT
h=$(iso timeout 300 "$e" "${@:--dedicated}" -xonotic -basedir /usr/share/xonotic -noconfig -userdir "$u" +sys_stdout_blocks 1 +exec serverbench.cfg 2>&1 \
	| grep -a '^:' | grep -av '^:gamestart:' | grep -av '^:anticheat:' | sha512sum | cut -d' ' -f1)
[ "$h" = "$EXPECT" ] && echo "HASH OK" || { echo "HASH MISMATCH $h"; exit 1; }
