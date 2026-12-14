#!/bin/sh
# Matched competitor benchmark (BENCHMARKS.md). Same scenes (generated from the
# canonical JSON by benchmarks/competitors/gen.py), 1080x1920, matched encoder:
# libx264 preset faster, CRF 20, yuv420p, BT.709. Each tool in its default
# local configuration otherwise (documented in the summary).
# Usage: sh benchmarks/run_competitors.sh [fixture ...]
set -eu
cd "$(dirname "$0")/.."
ROOT=$(pwd)
export HYPERFRAMES_NO_TELEMETRY=1
cargo build --release -q -p fluxframe-cli
FIXTURES=${*:-"bench-a-1080x1920-60fps-5s bench-b-1080x1920-60fps-5s bench-c-1080x1920-60fps-5s bench-d-1080x1920-60fps-5s bench-e-1080x1920-60fps-5s bench-a-1080x1920-60fps-30s bench-b-1080x1920-60fps-30s"}
python3 -I benchmarks/competitors/gen.py $FIXTURES >/dev/null
OUT="$ROOT/benchmarks/results/competitors-$(date +%Y%m%d-%H%M%S)"
mkdir -p "$OUT"
{
  date; uname -a; sw_vers; sysctl -n machdep.cpu.brand_string hw.memsize hw.perflevel0.physicalcpu hw.perflevel1.physicalcpu
  pmset -g batt | tail -1; pmset -g | grep -i lowpowermode || true
  ffmpeg -version | head -1; node --version
  echo "fluxframe $(target/release/fluxframe --version)"
  echo "remotion $(cd benchmarks/competitors/remotion && node -p 'require("remotion/package.json").version')"
  echo "hyperframes $(cd benchmarks/competitors/hyperframes && node -p 'require("hyperframes/package.json").version')"
} > "$OUT/env.txt" 2>&1
RM="$ROOT/benchmarks/competitors/remotion"
HF="$ROOT/benchmarks/competitors/hyperframes"

run() { # tool fixture trial dir -- cmd...
  tool=$1; f=$2; trial=$3; dir=$4; shift 5
  mp4="$OUT/$tool-$f-$trial.mp4"
  python3 -I benchmarks/measure.py "$OUT/$tool-$f-$trial.json" --cwd "$dir" -- "$@" || { echo "FAILED $tool $f $trial (see $OUT/$tool-$f-$trial.log)"; return 0; }
  ffprobe -v error -select_streams v:0 -count_packets -show_entries stream=codec_name,width,height,pix_fmt,nb_read_packets,color_space:format=duration,size -of json "$mp4" > "$OUT/$tool-$f-$trial.probe.json"
  shasum -a 256 "$mp4" | sed "s|$OUT/||" >> "$OUT/sha256.txt"
  if [ "$trial" != 1 ]; then rm -f "$mp4"; fi
}

for f in $FIXTURES; do
  fps=$(python3 -I -c "import json,sys; print(json.load(open(sys.argv[1]))['fps'])" "examples/$f.json")
  for trial in warmup 1 2 3; do
    for w in 1 4; do
      run "fluxframe-w$w" "$f" "$trial" "$ROOT" -- "$ROOT/target/release/fluxframe" render "examples/$f.json" -o "$OUT/fluxframe-w$w-$f-$trial.mp4" --preset faster --crf 20 --workers "$w"
    done
    run remotion "$f" "$trial" "$RM" -- "$RM/node_modules/.bin/remotion" render src/index.ts "$f" "$OUT/remotion-$f-$trial.mp4" --codec=h264 --crf=20 --x264-preset=faster --pixel-format=yuv420p --color-space=bt709
    run hyperframes "$f" "$trial" "$HF/$f" -- "$HF/node_modules/.bin/hyperframes" render --crf 20 --fps "$fps" -o "$OUT/hyperframes-$f-$trial.mp4"
  done
  echo "done $f"
done
echo "$OUT"
