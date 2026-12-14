# ADR 0001 — Skia CPU raster via skia-safe, minimal workspace

Status: accepted for M0 (2026-12-14)

## Context
PRD §3 requires a Rust stable workspace with a Skia CPU raster renderer first, core independent of Skia/FFmpeg, pinned versions and a committed `Cargo.lock`.

## Decision
- Renderer uses `skia-safe = "=0.159.0"` (MIT; bundles Skia, BSD-3-Clause) with **default features** (`binary-cache`, `embed-icudtl`, `pdf`, `jpeg`). The build script downloads the matching prebuilt static library from `github.com/rust-skia/skia-binaries` (key `3efd44b091e3bab76a56-aarch64-apple-darwin-jpegd-jpege-pdf`), so no local Skia compile, Python or Ninja is needed on macOS ARM64.
- Workspace in M0 has only `crates/core` (no Skia dependency) and `crates/renderer`. `crates/encoder` and `crates/cli` are added in M1 when they have real content (PRD §4: avoid premature crates).
- Surface: `surfaces::raster` with explicit `RGBA8888 / Premul / sRGB`. Readback with explicit `RGBA8888 / Unpremul / sRGB`, tightly packed stride `width*4`. Never use native N32 order (PRD §6.3).
- PNG via `skia_safe::png_encoder::encode` with default options (no text chunks/timestamps), which makes output byte-deterministic.

## Consequences
- First build needs network access to GitHub releases; offline/air-gapped builds require pre-populating `SKIA_BINARIES_URL` or a full source build (Python 3, Ninja, clang) — not verified in M0.
- Changing feature flags (e.g. adding `textlayout` for M1 text) changes the binary-cache key. A prebuilt must exist for that combination or Skia is compiled from source. To be verified at the start of M1.
- Linux binaries must be verified separately (not run in M0).
