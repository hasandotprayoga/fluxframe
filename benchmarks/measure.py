"""Run a command (argv, no shell) and record wall time plus peak RSS summed
over its whole process tree (sampled every 100 ms with `ps`), so browser
helper processes and FFmpeg children are included.

Usage: python3 -I benchmarks/measure.py OUT.json [--cwd DIR] -- CMD ARG...
"""
import json, subprocess, sys, time

def tree_rss_kib(root):
    out = subprocess.run(["ps", "-A", "-o", "pid=,ppid=,rss="], capture_output=True, text=True).stdout
    kids, rss = {}, {}
    for line in out.splitlines():
        parts = line.split()
        if len(parts) != 3:
            continue
        pid, ppid, r = map(int, parts)
        kids.setdefault(ppid, []).append(pid)
        rss[pid] = r
    total, stack, seen = 0, [root], set()
    while stack:
        p = stack.pop()
        if p in seen:
            continue
        seen.add(p)
        total += rss.get(p, 0)
        stack.extend(kids.get(p, []))
    return total, len(seen)

args = sys.argv[1:]
out_path = args.pop(0)
cwd = None
if args[0] == "--cwd":
    cwd = args[1]
    args = args[2:]
assert args[0] == "--"
cmd = args[1:]
log = open(out_path.replace(".json", ".log"), "w")
t0 = time.monotonic()
proc = subprocess.Popen(cmd, cwd=cwd, stdout=log, stderr=subprocess.STDOUT)
peak, peak_procs = 0, 0
while proc.poll() is None:
    kib, n = tree_rss_kib(proc.pid)
    if kib > peak:
        peak, peak_procs = kib, n
    time.sleep(0.1)
wall = time.monotonic() - t0
json.dump({"cmd": cmd, "cwd": cwd, "exit": proc.returncode, "wall_s": wall,
           "peak_tree_rss_mib": peak / 1024, "procs_at_peak": peak_procs}, open(out_path, "w"), indent=1)
sys.exit(proc.returncode)
