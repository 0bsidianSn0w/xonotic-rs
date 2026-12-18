#!/usr/bin/env python3
"""statediff.py <dumpA> <dumpB> <csprogs.dat>: names the globals and entity fields that differ between two
prvm_statehash 2 dumps (work/client/data/statedump-N.bin)."""
import struct, sys, collections
sys.path.insert(0, __file__.rsplit('/', 1)[0])
from progs import Progs
def load(path):
    d = open(path, 'rb').read(); ng, nf, ne = struct.unpack_from('<3i', d, 0); o = 12
    g = struct.unpack_from(f'<{ng}i', d, o); o += 4 * ng; eds = []
    for i in range(ne):
        fr = struct.unpack_from('<i', d, o)[0]; o += 4
        eds.append((fr, struct.unpack_from(f'<{nf}i', d, o))); o += 4 * nf
    return g, eds
p = Progs(sys.argv[3])
gname = {}
for t, ofs, s in p.globaldefs: gname.setdefault(ofs, p.s(s))
fname = {}
for t, ofs, s in p.fielddefs: fname.setdefault(ofs, p.s(s))
def near(names, i):
    for k in range(i, max(-1, i - 3), -1):
        if k in names: return names[k] + ('' if k == i else f'+{i-k}')
    return f'#{i}'
ga, ea = load(sys.argv[1]); gb, eb = load(sys.argv[2])
dg = [i for i in range(min(len(ga), len(gb))) if ga[i] != gb[i]]
print('globals differ:', len(dg)); print('  ', [near(gname, i) for i in dg[:60]])
print('edicts', len(ea), len(eb))
fc = collections.Counter()
for i in range(min(len(ea), len(eb))):
    if ea[i][0] != eb[i][0]: fc['<free flag>'] += 1; continue
    for k in range(len(ea[i][1])):
        if ea[i][1][k] != eb[i][1][k]: fc[near(fname, k)] += 1
print('fields differ (field: entities):', fc.most_common(40))
