"""Summarize a benchmarks/results/competitors-* run.

Usage: python3 -I benchmarks/summarize_competitors.py RUN_DIR [--psnr]
--psnr decodes sampled frames (first, middle, last) of every tool's trial-1
MP4 and compares them with FluxFrame's pre-encode PNG of the same frame (RGB
PSNR, dB). It measures similarity to FluxFrame's rendering, including both
renderer differences and encoding loss.
"""
import json, pathlib, statistics, subprocess, sys, tempfile

run = pathlib.Path(sys.argv[1])
do_psnr = "--psnr" in sys.argv
root = pathlib.Path(sys.argv[0]).resolve().parent.parent
TOOLS = ["fluxframe-w1", "fluxframe-w4", "remotion", "hyperframes", "hyperframes-cpu"]

fixtures = sorted({p.name[len("fluxframe-w1-"):-len("-warmup.json")] for p in run.glob("fluxframe-w1-*-warmup.json")})


def load(tool, f, t):
    p = run / f"{tool}-{f}-{t}.json"
    return json.loads(p.read_text()) if p.exists() else None


def probe(tool, f, t):
    p = run / f"{tool}-{f}-{t}.probe.json"
    return json.loads(p.read_text()) if p.exists() else None


def psnr(mp4, frame, ref_png):
    out = subprocess.run(
        ["ffmpeg", "-v", "error", "-i", str(mp4), "-i", str(ref_png), "-lavfi",
         f"[0:v]select=eq(n\\,{frame}),format=rgb24[a];[1:v]format=rgb24[b];[a][b]psnr=stats_file=-", "-f", "null", "-"],
        capture_output=True, text=True)
    for line in out.stdout.splitlines():
        for part in line.split():
            if part.startswith("psnr_avg:"):
                v = part.split(":")[1]
                return float("inf") if v == "inf" else float(v)
    return float("nan")


print(f"# Matched competitor benchmark — {run.name}\n")
print((run / "env.txt").read_text())
print("Median (min–max) of 3 measured trials after 1 warm-up; the warm-up run is reported as cold start. "
      "Peak RSS = maximum over 100 ms samples of the summed RSS of the whole process tree (browsers and FFmpeg included).\n")
print("| Fixture | Tool | Wall s | Cold (warm-up) s | Peak tree RSS MiB | Frames | Duration s | Output MB | Valid |")
print("|---|---|---|---|---|---|---|---|---|")
best = {}
for f in fixtures:
    comp = json.loads((root / "examples" / f"{f}.json").read_text())
    want_frames = round(comp["duration"] * comp["fps"])
    for tool in TOOLS:
        trials = [load(tool, f, t) for t in ("1", "2", "3")]
        warm = load(tool, f, "warmup")
        if not all(trials) or any(t["exit"] != 0 for t in trials):
            print(f"| {f} | {tool} | FAILED | | | | | | no |")
            continue
        walls = [t["wall_s"] for t in trials]
        rss = statistics.median(t["peak_tree_rss_mib"] for t in trials)
        pr = [probe(tool, f, t) for t in ("1", "2", "3")]
        frames = {int(p["streams"][0]["nb_read_packets"]) for p in pr}
        durs = {round(float(p["format"]["duration"]), 3) for p in pr}
        size = statistics.median(int(p["format"]["size"]) for p in pr) / 1e6
        ok = frames == {want_frames} and all(p["streams"][0]["width"] == comp["width"] and p["streams"][0]["height"] == comp["height"] for p in pr)
        med = statistics.median(walls)
        best.setdefault(f, {})[tool] = med
        print(f"| {f} | {tool} | {med:.2f} ({min(walls):.2f}–{max(walls):.2f}) | {warm['wall_s']:.2f} | {rss:.0f} | "
              f"{'/'.join(map(str, sorted(frames)))} | {'/'.join(map(str, sorted(durs)))} | {size:.2f} | {'yes' if ok else 'NO'} |")

def ratio_table(title, competitors):
    print(f"\n## {title}\n")
    print("| Fixture | Fastest competitor | Its wall s | FluxFrame w1 s | ratio w1 | FluxFrame w4 s | ratio w4 |")
    print("|---|---|---|---|---|---|---|")
    for f, b in best.items():
        comps = {k: v for k, v in b.items() if k in competitors}
        if not comps or "fluxframe-w1" not in b:
            continue
        name, cw = min(comps.items(), key=lambda kv: kv[1])
        print(f"| {f} | {name} | {cw:.2f} | {b['fluxframe-w1']:.2f} | {cw / b['fluxframe-w1']:.2f}× | "
              f"{b.get('fluxframe-w4', float('nan')):.2f} | {cw / b.get('fluxframe-w4', float('nan')):.2f}× |")


ratio_table("Ratios vs competitors' default configurations (median wall; >1 = FluxFrame faster). "
            "HyperFrames default uses the host GPU in Chrome; Remotion default lets Chrome choose its GL backend",
            ("remotion", "hyperframes"))
ratio_table("Ratios vs CPU-only browser rendering (HyperFrames --no-browser-gpu; FluxFrame is always CPU)",
            ("hyperframes-cpu",))

if do_psnr:
    print("\n## Visual similarity to FluxFrame pre-encode frames (RGB PSNR dB; first / middle / last frame)\n")
    print("| Fixture | fluxframe-w1 (encode loss only) | remotion | hyperframes | hyperframes-cpu |")
    print("|---|---|---|---|---|")
    with tempfile.TemporaryDirectory() as tmp:
        for f in fixtures:
            comp = json.loads((root / "examples" / f"{f}.json").read_text())
            n = round(comp["duration"] * comp["fps"])
            frames = [0, n // 2, n - 1]
            refs = []
            for fr in frames:
                ref = pathlib.Path(tmp) / f"{f}-{fr}.png"
                subprocess.run([str(root / "target/release/fluxframe"), "frame", str(root / "examples" / f"{f}.json"),
                                "--frame", str(fr), "-o", str(ref), "--force"], check=True, capture_output=True)
                refs.append(ref)
            cells = []
            for tool in ("fluxframe-w1", "remotion", "hyperframes", "hyperframes-cpu"):
                mp4 = run / f"{tool}-{f}-1.mp4"
                if not mp4.exists():
                    cells.append("n/a")
                    continue
                vals = [psnr(mp4, fr, ref) for fr, ref in zip(frames, refs)]
                cells.append(" / ".join("inf" if v == float("inf") else f"{v:.1f}" for v in vals))
            print(f"| {f} | " + " | ".join(cells) + " |")
