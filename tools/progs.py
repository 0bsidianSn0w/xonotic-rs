#!/usr/bin/env python3
"""progs.py: minimal reader for QuakeC progs.dat (version 6/7, 16- and 32-bit statements) used by analysis tools.
Usage as a script: progs.py <progs.dat> fieldmath  -> lists statements that do arithmetic on field references."""
import struct, sys

class Progs:
    def __init__(self, path):
        d = open(path, 'rb').read(); self.d = d
        h = struct.unpack_from('<15i', d, 0)
        self.version, self.crc = h[0], h[1]
        ofs_st, n_st, ofs_gd, n_gd, ofs_fd, n_fd, ofs_fn, n_fn, ofs_str, n_str, ofs_g, n_g, self.entityfields = h[2:15]
        wide = self.version == 7 and struct.unpack_from('<i', d, 60)[0] == struct.unpack('<i', b'MOAR')[0] if len(d) > 64 else False
        sec = struct.unpack_from('<i', d, 60)[0] if len(d) >= 64 else 0
        self.wide = sec == 0x4C2B5446 or sec == struct.unpack('<I', b'FTE2')[0] and False
        # DarkPlaces: PROG_SECONDARYVERSION32 = ('1'<<0)|('F'<<8)|('T'<<16)|('E'<<24)? fall back: guess by size
        st_size = (ofs_gd - ofs_st) // max(1, n_st) if ofs_gd > ofs_st else 8
        self.wide = st_size >= 16
        self.strings = d[ofs_str:ofs_str + n_str]
        if self.wide:
            self.statements = [struct.unpack_from('<I3i', d, ofs_st + 16 * i) for i in range(n_st)]
            defs = lambda o, n: [struct.unpack_from('<IIi', d, o + 12 * i) for i in range(n)]
        else:
            self.statements = [struct.unpack_from('<H3h', d, ofs_st + 8 * i) for i in range(n_st)]
            self.statements = [(op, a & 0xffff, b & 0xffff, c & 0xffff) for op, a, b, c in self.statements]
            defs = lambda o, n: [struct.unpack_from('<HHi', d, o + 8 * i) for i in range(n)]
        self.globaldefs = defs(ofs_gd, n_gd)
        self.fielddefs = defs(ofs_fd, n_fd)
        self.functions = [struct.unpack_from('<7i8B', d, ofs_fn + 36 * i) for i in range(n_fn)]
        self.globals = d[ofs_g:ofs_g + 4 * n_g]
        self.numglobals = n_g
    def s(self, o):
        e = self.strings.index(b'\0', o); return self.strings[o:e].decode('latin1')
    def gint(self, i):
        return struct.unpack_from('<i', self.globals, 4 * i)[0]

LOADS = set(range(24, 30)) | {30, 126, 153}
STORES_FIELD = {31, 32, 33, 34, 35, 36, 113, 152, 37, 38, 39, 40, 41, 42}
COMPARE = {10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 134, 135, 44, 45, 46, 47, 48, 138, 49, 50, 62, 63}
if __name__ == '__main__':
    p = Progs(sys.argv[1])
    fieldglobals = {g[1]: p.s(g[2]) for g in p.globaldefs if (g[0] & 0x7fff) == 5}
    print('wide', p.wide, 'statements', len(p.statements), 'field globals', len(fieldglobals), 'entityfields', p.entityfields)
    bad = {}
    for i, (op, a, b, c) in enumerate(p.statements):
        for k, g in enumerate((a, b, c)):
            if g in fieldglobals:
                ok = (op in LOADS and k == 1) or (op in STORES_FIELD and k in (0, 1)) or (op in COMPARE) or (51 <= op <= 59 and k == 0 and False)
                if 51 <= op <= 59: ok = False  # function call through a field value? report
                if not ok:
                    bad.setdefault((op, k), []).append(fieldglobals[g])
    for (op, k), names in sorted(bad.items()):
        print('op', op, 'operand', k, len(names), sorted(set(names))[:8])
