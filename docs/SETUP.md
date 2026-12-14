# Development setup

## macOS ARM64 (verified 2026-12-14, Apple M2, macOS 27.2.1)
- Rust stable ≥ 1.87 (verified: rustc/cargo 1.100.1 via Homebrew; rustup not required).
- Xcode Command Line Tools (verified: Apple clang 21.0.0) — needed to link Skia's static lib and libc++.
- FFmpeg + ffprobe on `PATH` (verified: 9.0.2 Homebrew, includes `libx264`). `brew install ffmpeg`. FFmpeg must include `libx264`; output color tagging relies on the `setparams` filter options `color_primaries`, `color_trc`, `colorspace`, `range` (verified: 9.0.2 locally, 9.1 in CI). **Audio needs FFmpeg ≥ 9:** FFmpeg 6.1 (Ubuntu 24.04's package) made audio one AAC frame longer than the video; the CLI warns on older versions (ADR 0011).
- Python 3 (standard library only) for fixture/example generators and benchmark summaries (`python3 -I`).
- Node ≥ 22.18 for the TypeScript SDK (verified: Node 24.18.1, npm 11.16.0). Its dev dependencies (`typescript` 5.9.3, `@types/node` 24.19.5) are installed locally in `packages/sdk` with `npm ci --ignore-scripts`; nothing is installed globally.
- Fonts are bundled in `examples/assets/fonts` (Inter, OFL); no system fonts are used.
- Network access on first build: skia-bindings downloads prebuilt Skia from GitHub releases.

```sh
cargo build --workspace
cargo test --workspace            # CLI integration tests need ffmpeg + ffprobe on PATH
cargo build --release -p fluxframe-cli
target/release/fluxframe render examples/m1_integration.json -o out/m1.mp4
sh benchmarks/run_m1.sh            # serial baseline; raw results in benchmarks/results/
WORKERS=4 RUN_PREFIX=m3 sh benchmarks/run_m1.sh bench-a-1080x1920-60fps-5s   # any fixture names
sh scripts/acceptance.sh           # full gate: generators, fmt, clippy, tests, SDK, renders
```

## Linux x86_64 / aarch64 (documented, NOT verified — no Linux machine or CI runner was available)
Per rust-skia documentation, expected prerequisites: Rust stable, a C/C++ toolchain (clang recommended), `pkg-config`, fontconfig and freetype development headers (e.g. Debian/Ubuntu: `build-essential clang pkg-config libfontconfig1-dev libfreetype-dev`), and FFmpeg with libx264 (`apt install ffmpeg`). Prebuilt Skia binaries are downloaded on first build; if none match the feature set/target, a source build needs Python 3 and Ninja. `.github/workflows/ci.yml` runs `scripts/acceptance.sh` on ubuntu-24.04 (pinned static FFmpeg 9.1 from BtbN, plus an experimental 8.1 job) and macos-15. On Ubuntu, install FFmpeg ≥ 9 from a static build rather than `apt install ffmpeg`. Linux goldens do not exist yet; the golden test skips loudly on platforms without a golden set (`FLUXFRAME_REQUIRE_GOLDEN=1` makes that a failure).

## Licensing notes
- skia-safe / skia-bindings: MIT; Skia: BSD-3-Clause (`LICENSE_SKIA` shipped with the binary).
- Homebrew FFmpeg is built with `--enable-gpl` (libx264). FluxFrame invokes it as an external binary; redistribution licensing must be reviewed before any distribution (PRD §3).
