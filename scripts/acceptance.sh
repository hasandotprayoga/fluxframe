#!/bin/sh
# FluxFrame acceptance suite (M4). Runs every automated gate on this machine:
# formatting, lints, Rust tests (unit, schema parity, goldens, determinism,
# parallel/cache equivalence, CLI + audio), the TypeScript SDK checks, and an
# end-to-end render of every example scene validated by ffprobe.
# Usage: sh scripts/acceptance.sh   (needs cargo, ffmpeg, ffprobe, node >= 22.18)
set -eu
cd "$(dirname "$0")/.."

step() { printf '\n== %s\n' "$1"; }

step "tool versions"
rustc --version
cargo --version
ffmpeg -hide_banner -version | head -1
ffprobe -hide_banner -version | head -1
node --version

step "checked-in fixtures/examples equal generator output"
# No VCS is assumed: hash the generated trees, regenerate, and compare.
tree_hash() { python3 -I scripts/tree_hash.py packages/schema/fixtures examples; }
before=$(tree_hash)
python3 -I packages/schema/fixtures/generate.py >/dev/null
python3 -I benchmarks/make_fixtures.py >/dev/null
python3 -I examples/showcase.py >/dev/null
python3 -I examples/audio_demo.py >/dev/null
after=$(tree_hash)
[ "$before" = "$after" ] || { echo "generated files were stale; regenerated - review the changes"; exit 1; }

step "cargo fmt --check"
cargo fmt --all -- --check

step "cargo clippy (deny warnings)"
cargo clippy --workspace --all-targets -q -- -D warnings

step "cargo test --workspace"
cargo test --workspace -q

step "release build"
cargo build --release -q -p fluxframe-cli
BIN=target/release/fluxframe

step "TypeScript SDK"
(
  cd packages/sdk
  npm ci --ignore-scripts --no-audit --no-fund >/dev/null
  npm run -s typecheck
  npm test --silent
)

step "end-to-end renders (validated by ffprobe inside the CLI)"
OUT=$(mktemp -d "${TMPDIR:-/tmp}/fluxframe-accept.XXXXXX")
trap 'rm -rf "$OUT"' EXIT
for f in examples/m1_integration.json examples/showcase-*.json; do
  name=$(basename "$f" .json)
  "$BIN" validate "$f"
  "$BIN" render "$f" -o "$OUT/$name.mp4" --workers 4 --stats-json "$OUT/$name.json"
done
"$BIN" render examples/audio_demo.json -o "$OUT/audio_demo.mp4" --stats-json "$OUT/audio_demo.json"

step "workers 1 vs 4 produce byte-identical MP4"
"$BIN" render examples/showcase-ui-card-transition.json -o "$OUT/w1.mp4" --workers 1
cmp "$OUT/w1.mp4" "$OUT/showcase-ui-card-transition.mp4"

printf '\nACCEPTANCE PASSED\n'
