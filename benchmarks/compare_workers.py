"""Compare benchmark runs that differ only in --workers (M3).

Usage: python3 -I benchmarks/compare_workers.py RUN_W1 RUN_W2 ... [--baseline NAME=RUN ...]
Prints, per fixture, the median (min–max) wall time of each run, the speedup of
the median versus the first run, peak RSS, and whether every trial's MP4 hash
is identical across runs (sha256.txt written by run_m1.sh).
"""
import json, pathlib, re, statistics, sys

args = sys.argv[1:]
baselines = {}
runs = []
i = 0
while i < len(args):
    if args[i] == "--baseline":
        name, path = args[i + 1].split("=", 1)
        baselines[name] = pathlib.Path(path)
        i += 2
    else:
        runs.append(pathlib.Path(args[i]))
        i += 1

def trials(run, f):
    out = []
    for t in ("1", "2", "3"):
        p = run / f"{f}-{t}.stats.json"
        if p.exists():
            out.append(json.loads(p.read_text()))
    return out

def rss(run, f):
    vals = []
    for t in ("1", "2", "3"):
        p = run / f"{f}-{t}.log"
        m = re.search(r"(\d+)\s+maximum resident set size", p.read_text()) if p.exists() else None
        if m:
            vals.append(int(m.group(1)) / 2**20)
    return statistics.median(vals) if vals else float("nan")

def hashes(run):
    p = run / "sha256.txt"
    if not p.exists():
        return {}
    return {name: h for h, name in (line.split() for line in p.read_text().splitlines() if line.strip())}

def wall(ts):
    v = [s["timings"]["total_ms"] / 1000 for s in ts]
    return statistics.median(v), min(v), max(v)

fixtures = sorted({p.name.rsplit("-", 1)[0] for p in runs[0].glob("*-warmup.stats.json")})
workers = [trials(r, fixtures[0])[0]["workers"] for r in runs]
hs = [hashes(r) for r in runs]

print("| Fixture | " + " | ".join(f"w{w} wall s" for w in workers) + " | " +
      " | ".join(f"w{w} speedup" for w in workers[1:]) + " | " +
      " | ".join(f"w{w} RSS MiB" for w in workers) + " | " +
      " | ".join(f"{n} wall s" for n in baselines) + " | MP4 identical |")
print("|" + "---|" * (1 + 3 * len(runs) - 1 + len(baselines) + 1))
for f in fixtures:
    ws = [wall(trials(r, f)) for r in runs]
    cells = [f"{m:.2f} ({lo:.2f}–{hi:.2f})" for m, lo, hi in ws]
    cells += [f"{ws[0][0] / m:.2f}×" for m, _, _ in ws[1:]]
    cells += [f"{rss(r, f):.0f}" for r in runs]
    for b in baselines.values():
        bt = trials(b, f)
        cells.append(f"{wall(bt)[0]:.2f}" if bt else "n/a")
    names = [f"{f}-{t}.mp4" for t in ("1", "2", "3")]
    ref = [hs[0].get(n) for n in names]
    same = all(h.get(n) == r0 for h in hs for n, r0 in zip(names, ref)) and None not in ref
    cells.append("yes" if same else ("n/a" if None in ref else "NO"))
    print(f"| {f} | " + " | ".join(cells) + " |")
