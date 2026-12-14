#!/bin/sh
# Render every fixture-G variant with the FluxFrame CLI.
# Usage: sh benchmarks/fluxframe_batch.sh OUT_DIR WORKERS_PER_RENDER CONCURRENT_RENDERS
set -eu
cd "$(dirname "$0")/.."
ls examples/bench-g/v*.json | xargs -P "$3" -I{} sh -c \
  'n=$(basename "$1" .json); exec target/release/fluxframe render "$1" -o "$2/$n.mp4" --preset faster --crf 20 --workers "$3" --force' \
  _ {} "$1" "$2"
