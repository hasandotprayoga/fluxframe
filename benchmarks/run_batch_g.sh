#!/bin/sh
# Fixture G (BENCHMARKS.md): 20 variants of the product template, 1080x1920,
# 30 fps, 5 s each (3000 frames total). Each tool uses its own batch mechanism:
#   FluxFrame: one CLI process per variant (sequential, or 4 concurrent processes)
#   HyperFrames: render --batch rows.json (variables; default concurrency 1)
#   Remotion: bundle once + renderMedia() per row with inputProps
# Total wall time and peak RSS of the whole process tree; 1 warm-up + 3 trials.
set -eu
cd "$(dirname "$0")/.."
ROOT=$(pwd)
export HYPERFRAMES_NO_TELEMETRY=1
cargo build --release -q -p fluxframe-cli
python3 -I benchmarks/make_fixtures.py >/dev/null
python3 -I benchmarks/competitors/gen.py --batch-g >/dev/null
ROWS="$ROOT/benchmarks/fixtures/g-rows.json"
OUT="$ROOT/benchmarks/results/batch-g-$(date +%Y%m%d-%H%M%S)"
mkdir -p "$OUT"
{ date; sysctl -n machdep.cpu.brand_string hw.memsize; pmset -g batt | tail -1; pmset -g | grep -i lowpowermode || true; } > "$OUT/env.txt" 2>&1

check() { # dir -> writes count of valid outputs
  n=0
  for f in "$1"/v*.mp4; do
    p=$(ffprobe -v error -select_streams v:0 -count_packets -show_entries stream=nb_read_packets,width,height -of csv=p=0 "$f")
    [ "$p" = "1080,1920,150" ] && n=$((n+1))
  done
  echo "$n"
}

for trial in warmup 1 2 3; do
  for cfg in fluxframe-seq-w1 fluxframe-seq-w4 fluxframe-par4-w1 remotion hyperframes; do
    d="$OUT/$cfg-$trial"; mkdir -p "$d"
    case $cfg in
      fluxframe-seq-w1) set -- --cwd "$ROOT" -- sh benchmarks/fluxframe_batch.sh "$d" 1 1 ;;
      fluxframe-seq-w4) set -- --cwd "$ROOT" -- sh benchmarks/fluxframe_batch.sh "$d" 4 1 ;;
      fluxframe-par4-w1) set -- --cwd "$ROOT" -- sh benchmarks/fluxframe_batch.sh "$d" 1 4 ;;
      remotion) set -- --cwd "$ROOT/benchmarks/competitors/remotion" -- node render-batch.mjs "$ROWS" "$d" ;;
      hyperframes) set -- --cwd "$ROOT/benchmarks/competitors/hyperframes/bench-g" -- "$ROOT/benchmarks/competitors/hyperframes/node_modules/.bin/hyperframes" render --batch "$ROWS" --strict-variables --crf 20 --fps 30 -o "$d/{name}.mp4" ;;
    esac
    python3 -I benchmarks/measure.py "$OUT/$cfg-$trial.json" "$@" || echo "FAILED $cfg $trial"
    valid=$(check "$d")
    bytes=$(cat "$d"/v*.mp4 | wc -c | tr -d ' ')
    echo "{\"valid_outputs\": $valid, \"total_bytes\": $bytes}" > "$OUT/$cfg-$trial.outputs.json"
    [ "$trial" = 1 ] || rm -rf "$d"
  done
  echo "trial $trial done"
done
echo "$OUT"
