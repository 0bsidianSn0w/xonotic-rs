#!/usr/bin/env python3
# spikes.py <samp.txt> <t0> <t1>  functions sampled (all threads) inside one time window, CLOCK_MONOTONIC seconds
# needs samp built with use_clockid (tools/samp.c) and an unstripped engine named *sym*
import sys, collections, importlib.util
spec = importlib.util.spec_from_file_location("sym", __file__.replace("spikes.py", "sym.py"))
t0, t1 = float(sys.argv[2]) * 1e9, float(sys.argv[3]) * 1e9
maps = []; S = []
for l in open(sys.argv[1]):
    p = l.split()
    if p[0] == 'M': maps.append((int(p[1], 16), int(p[2], 16), int(p[3], 16), p[4] if len(p) > 4 else '?'))
    elif p[0] == 'S' and t0 <= int(p[2]) <= t1: S.append((int(p[1]), [int(x, 16) for x in p[3:]]))
import bisect, subprocess
maps.sort(); st = [m[0] for m in maps]; syms = {}
def load(d):
    if d in syms: return syms[d]
    o = subprocess.run(['nm', '-nC', '--defined-only', d], capture_output=True, text=True).stdout
    r = [(int(x.split()[0], 16), x.split(None, 2)[2]) for x in o.splitlines() if len(x.split()) > 2 and x.split()[1] in 'tTwWiV']
    if not r:
        o = subprocess.run(['nm', '-nCD', '--defined-only', d], capture_output=True, text=True).stdout
        r = [(int(x.split()[0], 16), x.split(None, 2)[2]) for x in o.splitlines() if len(x.split()) > 2 and x.split()[1] in 'tTwWiV']
    ph = subprocess.run(['readelf', '-lW', d], capture_output=True, text=True).stdout
    seg = [x.split() for x in ph.splitlines() if ' LOAD ' in x and ' E ' in x]
    delta = int(seg[0][2], 16) - int(seg[0][1], 16) if seg else 0
    syms[d] = ([x[0] for x in r], r, delta); return syms[d]
def sym(ip):
    i = bisect.bisect_right(st, ip) - 1
    if i < 0: return '?'
    b, l, o, d = maps[i]
    if ip >= b + l or not d.startswith('/'): return '?'
    A, r, dl = load(d); j = bisect.bisect_right(A, ip - b + o + dl) - 1
    return d.split('/')[-1][:18] + ':' + (r[j][1][:60] if j >= 0 else '?')
self_ = collections.Counter(); incl = collections.Counter(); tids = collections.Counter()
for tid, ch in S:
    tids[tid] += 1; self_[sym(ch[0])] += 1
    for n in set(map(sym, ch)): incl[n] += 1
print('samples', len(S), 'per thread', dict(tids))
print('-- self'); [print(f'{c:5d} {n}') for n, c in self_.most_common(15)]
print('-- inclusive'); [print(f'{c:5d} {n}') for n, c in incl.most_common(30)]
