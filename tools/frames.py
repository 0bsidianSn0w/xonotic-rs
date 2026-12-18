#!/usr/bin/env python3
# frames.py <ftime log> [last_n_frames] [spike_out]  per-frame statistics from tools/ftime.so output
# Frame time = interval between swap calls. 1% low = fps of the average of the slowest 1% of frames.
import sys
rows = [l.split() for l in open(sys.argv[1])]
last = int(sys.argv[2]) if len(sys.argv) > 2 else 0  # timedemo frame count: only the last N frames (no loading)
t = [float(r[0]) for r in rows]; sw = [float(r[1]) for r in rows]; g = [float(r[2]) for r in rows]
idx = list(range(max(1, len(t) - last) if last else 1, len(t)))
d = [(t[i] - t[i - 1]) * 1000 for i in idx]
ds = sorted(d); n = len(ds)
def low(frac):
    k = max(1, int(n * frac)); return 1000 / (sum(ds[-k:]) / k)
med = ds[n // 2]
gv = sorted(g[i] for i in idx if g[i] >= 0)
swv = sorted(sw[i] for i in idx)
cpu = sorted(max(0.0, d_ - s_) for d_, s_ in zip(d, (sw[i] for i in idx)))
q = lambda a, p: a[min(len(a) - 1, int(len(a) * p))] if a else float('nan')
spikes = sum(1 for x in d if x > 2 * med)
print(f"frames {n} avg {1000*n/sum(d):.0f}fps 1%low {low(.01):.0f} 0.1%low {low(.001):.0f} | frame ms p50 {med:.3f} p99 {q(ds,.99):.3f} p99.9 {q(ds,.999):.3f} max {ds[-1]:.2f} | spikes>2x {spikes}"
      f" | gpu ms p50 {q(gv,.5):.3f} p99 {q(gv,.99):.3f} | swap-block ms p50 {q(swv,.5):.3f} p99 {q(swv,.99):.3f} | cpu ms p50 {q(cpu,.5):.3f} p99 {q(cpu,.99):.3f}")
if len(sys.argv) > 3:  # dump spike frame times (start, ms) for attribution
    with open(sys.argv[3], 'w') as f:
        for i in idx:
            dt = (t[i] - t[i - 1]) * 1000
            if dt > 2 * med: f.write(f"{t[i-1]:.7f} {t[i]:.7f} {dt:.3f}\n")
