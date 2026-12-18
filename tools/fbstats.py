#!/usr/bin/env python3
# fbstats.py <fullbench outdir> [baseline label] [label ...]  markdown tables from tools/fullbench.sh results
# Per run: the demo's frames are the last N swap intervals before the final one (the final interval is shutdown);
# their sum must match the engine's own timedemo time (checked, max deviation printed).
# Average fps = N / sum, 1% / 0.1% low = fps of the mean of the slowest 1% / 0.1% intervals, p50/p99 frame time.
# Medians over rounds; p = exact two-sided Mann-Whitney U test of a label's average fps against the baseline's.
import sys, os, glob, itertools, math, statistics as st
d = sys.argv[1]; base = sys.argv[2] if len(sys.argv) > 2 else 'stock'
order = sys.argv[3:]
LIVE = float(os.environ.get('LIVE', 0))  # live mode: play seconds given to tools/livebench.sh
runs = {}  # (label, demo) -> list of metric dicts
dev = 0.0; bad = []
for f in sorted(glob.glob(os.path.join(d, '*-r*.ftime'))):
    name = os.path.basename(f)[:-6]
    stem, rnd = name.rsplit('-', 1)
    t = [float(l.split()[0]) for l in open(f)]
    if LIVE:  # live play: the steady part, from 3 s after play starts to 1.5 s before the client stops
        if len(t) < 100: bad.append(name); continue
        a, b = t[-1] - 1 - LIVE + 3, t[-1] - 1 - 1.5
        iv = [t[i] - t[i - 1] for i in range(1, len(t)) if a <= t[i - 1] and t[i] <= b]
        N, S = len(iv), sum(iv)
    else:
        res = open(f[:-6] + '.res').read().split()
        if not res: bad.append(name); continue
        N, S = int(res[0]), float(res[2])
        iv = [t[i] - t[i - 1] for i in range(1, len(t))][:-1][-N:]
        if len(iv) != N: bad.append(name); continue
        dev = max(dev, abs(sum(iv) - S))
    s = sorted(iv)
    low = lambda fr: 1 / (sum(s[-max(1, int(N * fr)):]) / max(1, int(N * fr)))
    m = dict(fps=N / S, low1=low(.01), low01=low(.001), p50=s[N // 2] * 1000, p99=s[min(N - 1, int(N * .99))] * 1000, frames=N)
    runs.setdefault(stem, []).append(m)
labels, demos = [], []
KNOWN = [a.split('=')[0] for a in os.environ.get('LABELS', 'stock c noqc xrs xrs-p0').split()]
for stem in runs:
    for l in sorted(KNOWN, key=len, reverse=True):
        if stem.startswith(l + '-'):
            if l not in labels: labels.append(l)
            dm = stem[len(l) + 1:]
            if dm not in demos: demos.append(dm)
            break
labels = [l for l in order if l in labels] + [l for l in labels if l not in order]
def R(l, dm): return runs.get(f'{l}-{dm}', [])
def mwu_p(a, b):
    """exact two-sided Mann-Whitney U: share of all relabellings at least as extreme as the observed one"""
    allv = list(a) + list(b); n = len(a); mean = n * len(b) / 2
    def U(ix):
        x = [allv[k] for k in ix]; y = [allv[k] for k in range(len(allv)) if k not in ix]
        return sum((i > j) + 0.5 * (i == j) for i in x for j in y)
    us = [U(set(ix)) for ix in itertools.combinations(range(len(allv)), n)]
    u0 = U(set(range(n)))
    return sum(abs(u - mean) >= abs(u0 - mean) - 1e-9 for u in us) / len(us)
print(f"Runs: {sum(len(v) for v in runs.values())}, rejected: {len(bad)} {bad if bad else ''}; "
      f"largest frame-log vs engine-timer difference: {dev*1000:.2f} ms\n")
if LIVE: print("Live play: frame counts differ by engine (same play time, different fps).\n")
frames = {dm: sorted(set(m['frames'] for l in labels for m in R(l, dm))) for dm in demos}
if not LIVE: print("Frames per demo (identical for every engine and run): " + ", ".join(f"{dm} {frames[dm]}" for dm in demos) + "\n")
def med(l, dm, k): v = [m[k] for m in R(l, dm)]; return st.median(v) if v else float('nan')
for dm in demos:
    print(f"### {dm}\n")
    print(f"| Engine | Avg fps (median) | min–max | vs {base} | p | 1% low | 0.1% low | p50 ms | p99 ms |")
    print("|---|---:|---:|---:|---:|---:|---:|---:|---:|")
    for l in labels:
        v = [m['fps'] for m in R(l, dm)]
        if not v: continue
        b = [m['fps'] for m in R(base, dm)]
        rel = (st.median(v) / st.median(b) - 1) * 100 if b and l != base else 0
        p = f"{mwu_p(v, b):.3f}" if b and l != base else "–"
        print(f"| {l} | {st.median(v):.0f} | {min(v):.0f}–{max(v):.0f} | {'–' if l == base else f'{rel:+.1f}%'} | {p} | "
              f"{med(l, dm, 'low1'):.0f} | {med(l, dm, 'low01'):.0f} | {med(l, dm, 'p50'):.3f} | {med(l, dm, 'p99'):.3f} |")
    print()
print(f"### All demos (geometric mean of the per-demo medians)\n")
print(f"| Engine | Avg fps | vs {base} | 1% low | vs {base} | 0.1% low | p99 ms |")
print("|---|---:|---:|---:|---:|---:|---:|")
def gm(l, k):
    v = [med(l, dm, k) for dm in demos]; return math.exp(sum(map(math.log, v)) / len(v))
for l in labels:
    print(f"| {l} | {gm(l,'fps'):.0f} | {'–' if l == base else f'{(gm(l,'fps')/gm(base,'fps')-1)*100:+.1f}%'} | {gm(l,'low1'):.0f} | "
          f"{'–' if l == base else f'{(gm(l,'low1')/gm(base,'low1')-1)*100:+.1f}%'} | {gm(l,'low01'):.0f} | {gm(l,'p99'):.3f} |")
