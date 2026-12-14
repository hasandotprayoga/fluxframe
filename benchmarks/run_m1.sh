#!/bin/sh
# CPU benchmark. Usage: [RUN_PREFIX=name] [WORKERS=n] sh benchmarks/run_m1.sh [fixture-name ...]
# Runs 1 warm-up + 3 measured trials per fixture; stores raw logs and a summary.
set -eu
cd "$(dirname "$0")/.."
cargo build --release -q -p fluxframe-cli
BIN=target/release/fluxframe
WORKERS="${WORKERS:-1}"
OUT="benchmarks/results/${RUN_PREFIX:-m1}-w$WORKERS-$(date +%Y%m%d-%H%M%S)"
mkdir -p "$OUT"

{
  echo "date: $(date -u +%Y-%m-%dT%H:%M:%SZ)"
  echo "uname: $(uname -a)"
  sw_vers 2>/dev/null || true
  echo "cpu: $(sysctl -n machdep.cpu.brand_string 2>/dev/null || true)"
  echo "ncpu: $(sysctl -n hw.ncpu 2>/dev/null || true) (perf: $(sysctl -n hw.perflevel0.physicalcpu 2>/dev/null || echo ?), eff: $(sysctl -n hw.perflevel1.physicalcpu 2>/dev/null || echo ?))"
  echo "memsize: $(sysctl -n hw.memsize 2>/dev/null || true)"
  echo "--- pmset -g (power) ---"; pmset -g 2>/dev/null | grep -Ei "lowpowermode|powermode|AC Power|Battery Power" || true
  echo "--- pmset -g batt ---"; pmset -g batt 2>/dev/null || true
  echo "--- pmset -g therm ---"; pmset -g therm 2>/dev/null || true
  echo "rustc: $(rustc --version)"
  echo "ffmpeg: $(ffmpeg -version | head -1)"
  echo "fluxframe: $($BIN --version)"
  echo "settings: workers=$WORKERS preset=fast crf=20"
} > "$OUT/env.txt"

if [ "$#" -gt 0 ]; then FIXTURES="$*"; else
  FIXTURES="bench-a-1080x1920-60fps-5s bench-b-1080x1920-60fps-5s bench-a-1920x1080-60fps-5s bench-b-1920x1080-60fps-5s bench-a-1080x1920-30fps-5s bench-b-1080x1920-30fps-5s bench-a-1080x1920-60fps-30s bench-b-1080x1920-60fps-30s"
fi

for f in $FIXTURES; do
  for trial in warmup 1 2 3; do
    echo "running $f trial $trial" >&2
    /usr/bin/time -l "$BIN" render "examples/$f.json" -o "$OUT/$f-$trial.mp4" --workers "$WORKERS" \
      --stats-json "$OUT/$f-$trial.stats.json" 2> "$OUT/$f-$trial.log"
    shasum -a 256 "$OUT/$f-$trial.mp4" | sed "s|$OUT/||" >> "$OUT/sha256.txt"
    rm -f "$OUT/$f-$trial.mp4"   # sizes are kept in stats.json
  done
done
python3 -I benchmarks/summarize.py "$OUT" > "$OUT/summary.md"
echo "$OUT"
