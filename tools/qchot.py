#!/usr/bin/env python3
# qchot.py <samp.txt> <file.qcn> [n]  hottest native QuakeC functions (samples in the executable anon mapping
# whose size matches the .qcn code), with self samples; prints "fi offset size samples"
import sys, struct, collections
samp, qcn = sys.argv[1], sys.argv[2]; top = int(sys.argv[3]) if len(sys.argv) > 3 else 25
d = open(qcn, 'rb').read()
n, clen = struct.unpack_from('<IQ', d, 8)
offs = struct.unpack_from('<%dI' % n, d, 20)
code_start = 20 + 4 * n
funcs = sorted((o, i) for i, o in enumerate(offs) if o != 0xffffffff)
ends = {funcs[k][1]: (funcs[k + 1][0] if k + 1 < len(funcs) else clen) for k in range(len(funcs))}
maps = []; S = []
for l in open(samp):
    p = l.split()
    if p[0] == 'M': maps.append((int(p[1], 16), int(p[2], 16), p[4] if len(p) > 4 else ''))
    elif p[0] == 'S': S.append(int(p[3], 16))
cand = [(b, ln) for b, ln, name in maps if '//anon' in name or name == '']
best = None
for b, ln in cand:  # mapping whose length is the code size rounded up to pages
    if ln >= clen and ln - clen < 4096: best = b
if best is None: print('mapping not found; anon maps:', [(hex(b), ln) for b, ln in cand][:10], 'code', clen); sys.exit(1)
import bisect
starts = [o for o, i in funcs]
cnt = collections.Counter(); total = 0
for ip in S:
    o = ip - best
    if 0 <= o < clen:
        total += 1; k = bisect.bisect_right(starts, o) - 1; cnt[funcs[k][1]] += 1
print('native samples', total)
for fi, c in cnt.most_common(top):
    print(fi, offs[fi], ends[fi] - offs[fi], c)
