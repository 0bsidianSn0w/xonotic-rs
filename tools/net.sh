#!/bin/bash
# net.sh <client engine> <map> <tag> <seconds> [client args]
# Unmodified packaged dedicated server (XDF rules, 127.0.0.1:26999) plus a client that joins and strafes in
# circles, recording work/client/data/<tag>.dem. Everything runs in a loopback-only namespace.
# env: SERVER (default /usr/bin/xonotic-dedicated), FPS (client cl_maxfps, default 300), NOOP, PRE
source "$(dirname "$0")/common.sh"
c=$1; m=$2; t=$3; n=$4; shift 4
cat > "$T/data/play.cfg" <<C
cl_autodemo 0
cl_welcome 0
cl_maxfps ${FPS:-300}
cl_netfps 300
alias s1 "+forward; -moveleft; +moveright; -left; +right"
alias s2 "+forward; -moveright; +moveleft; -right; +left"
alias lp "s1; defer 0.7 s2; defer 1.4 lp"
alias go "cmd join; defer 1 \"+jump; lp\""
alias st "-jump; -forward; stop"
cl_yawspeed 100
record $t
connect 127.0.0.1:26999
defer 10 go
defer $((n+10)) "st"
defer $((n+11)) "quit"
C
iso bash -c '
(sleep $(('$n'+35)); echo quit) | timeout $(('$n'+40)) nice '"${SERVER:-/usr/bin/xonotic-dedicated}"' -xonotic -basedir /usr/share/xonotic -userdir '"$SRV"' -ip 127.0.0.1 +net_address_ipv6 ::1 -port 26999 +exec server.cfg +map '"$m"' > '"$SRV/$t.log"' 2>&1 &
for i in $(seq 60); do grep -aq "Server spawned\\|listening on address" '"$SRV/$t.log"' && break; sleep 1; done; sleep 3
SDL_VIDEODRIVER=offscreen SDL_AUDIODRIVER=dummy GALLIUM_NOOP='"${NOOP-1}"' timeout $(('$n'+60)) nice '"$PRE"' "$@" -xonotic -basedir /usr/share/xonotic -userdir '"$T"' -nosound +exec user-gfx.cfg +exec play.cfg > '"$T/net-$t.log"' 2>&1
wait' _ "$c" "$@"
ls -la "$T/data/$t.dem"
