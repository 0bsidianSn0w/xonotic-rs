#!/usr/bin/env python3
# hotins.py <samp.txt> <engine-sym binary> <function> [n]  hottest instructions of one engine function, with
# neighbouring disassembly (main thread, last 2 s). For builds without debug line info.
import collections, subprocess, sys, importlib.util
samp, binary, fn = sys.argv[1], sys.argv[2], sys.argv[3]
n = int(sys.argv[4]) if len(sys.argv) > 4 else 12
spec = importlib.util.spec_from_file_location("sym", __file__.replace("hotins.py", "sym.py"))
sys.argv = ['sym.py', samp, '2']
src = open(spec.origin).read(); src = src[:src.index("th=collections")] if "th=collections" in src else src
g = {}; exec(src, g); S, sym, maps = g['S'], g['sym'], g['maps']
m = [x for x in maps if x[3] == binary or x[3].endswith('/' + binary.split('/')[-1])]
b0 = min(x[0] - x[2] for x in m); dl = g['load'](m[0][3])[2]
ips = collections.Counter(s[2][0] - b0 + dl for s in S if sym(s[2][0]) == fn)
print(fn, 'samples', sum(ips.values()))
lo, hi = min(ips), max(ips)
dis = subprocess.run(['objdump', '-d', '--no-show-raw-insn', '--start-address=%#x' % (lo - 0x40), '--stop-address=%#x' % (hi + 8), binary], capture_output=True, text=True).stdout.splitlines()
top = [a for a, c in ips.most_common(n)]
for l in dis:
    p = l.strip().split(':')[0]
    try: a = int(p, 16)
    except ValueError: continue
    if any(0 <= t - a < 24 or 0 <= a - t < 8 for t in top):
        print('%4s %s' % (ips.get(a, '') or '', l.strip()[:100]))
