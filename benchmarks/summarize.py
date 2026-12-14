"""Summarize a benchmarks/results/<run> directory: median and range of 3 measured trials.

Usage: python3 -I benchmarks/summarize.py benchmarks/results/<run>
"""
import json, pathlib, re, statistics, sys

run = pathlib.Path(sys.argv[1])
fixtures = sorted({p.name.rsplit("-", 1)[0] for p in run.glob("*-warmup.stats.json")})

def rss_mib(log):
    m = re.search(r"(\d+)\s+maximum resident set size", log.read_text())
    return int(m.group(1)) / (1024 * 1024) if m else float("nan")  # macOS reports bytes

def cpu_s(log):
    m = re.search(r"([\d.]+) real\s+([\d.]+) user\s+([\d.]+) sys", log.read_text())
    return (float(m.group(2)) + float(m.group(3))) if m else float("nan")

def fmt(vals, unit="", digits=1):
    med = statistics.median(vals)
    return f"{med:.{digits}f}{unit} ({min(vals):.{digits}f}–{max(vals):.{digits}f})"

print(f"# CPU benchmark — {run.name}\n")
print("Median (min–max) of 3 measured trials after 1 warm-up. Times in seconds unless noted.")
print("Peak RSS is from `/usr/bin/time -l` (max of fluxframe and its waited-for FFmpeg child, not summed).\n")
print("| Fixture | Frames | Wall s | End-to-end fps | Draw s | Readback s | Pipe write s | Encoder finish s | Render-only fps | CPU s (user+sys) | Peak RSS MiB | Output MB | Warm-up wall s |")
print("|---|---|---|---|---|---|---|---|---|---|---|---|---|")
for f in fixtures:
    trials = [json.loads((run / f"{f}-{t}.stats.json").read_text()) for t in ("1", "2", "3")]
    warm = json.loads((run / f"{f}-warmup.stats.json").read_text())
    logs = [run / f"{f}-{t}.log" for t in ("1", "2", "3")]
    T = lambda k: [s["timings"][k] / 1000 for s in trials]
    print("| " + " | ".join([
        f, str(trials[0]["frames"]),
        fmt(T("total_ms"), digits=2),
        fmt([s["end_to_end_fps"] for s in trials]),
        fmt(T("draw_ms"), digits=2), fmt(T("readback_ms"), digits=2),
        fmt(T("encode_write_ms"), digits=2), fmt(T("encode_finish_ms"), digits=2),
        fmt([s["render_fps"] for s in trials], digits=0),
        fmt([cpu_s(l) for l in logs], digits=1),
        fmt([rss_mib(l) for l in logs], digits=0),
        f"{statistics.median(s['output_bytes'] for s in trials) / 1e6:.2f}",
        f"{warm['timings']['total_ms'] / 1000:.2f}",
    ]) + " |")
print("\nWith workers > 1, Draw and Readback are summed over workers (CPU-ish time; they overlap), so Render-only fps is not a wall-clock rate.")
print("\nAll outputs validated by ffprobe inside the CLI (H.264, dimensions, exact frame count, duration within one frame, BT.709 tags).")
