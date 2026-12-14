# ADR 0011 — Text drawn as outlines; minimum FFmpeg for audio

Status: accepted (2026-12-14, owner decision after the first CI run)

## Context
The first GitHub Actions run (macos-15 runner vs the developer's macOS 27, same arm64 architecture, same binary inputs) failed the pixel-exact goldens. Only the text fixtures differed: 38–128 pixels per frame, max channel delta 5–12. Every non-text golden matched. Typefaces came from the system font manager, which on macOS is CoreText. Glyph masks were therefore rasterized by CoreText, whose anti-aliasing changes between OS versions. Text output was not deterministic across macOS versions.

The same run showed that on Ubuntu 24.04 (FFmpeg 6.1.1), an audio track of 144000 samples decoded as 144384 samples (141 × 1024, one AAC frame of trailing padding not trimmed). Homebrew FFmpeg 9.x was exact.

## Decision
**Text.** After shaping (unchanged: Skia paragraph + HarfBuzz), each glyph's outline is taken once with `Font::get_path` (hinting off), offset to its shaped position, and drawn with `Canvas::draw_path` and an anti-aliased paint. Cluster ink bounds (pivots for per-cluster animation, layer bounds) come from `Path::compute_tight_bounds` of the same outlines, not from scaler metrics. Glyph coverage is thus computed by Skia's path rasterizer, as for every other shape.

**FFmpeg.** Sample-exact audio is verified with FFmpeg ≥ 9 (`MIN_VERIFIED_FFMPEG_MAJOR`). The CLI warns (does not fail) when rendering audio with an older parseable FFmpeg. Linux CI uses a pinned, checksum-verified static build (BtbN 9.1) instead of the distribution package. A CI probe with BtbN 8.1.4 failed the same way as 6.1 (144384 samples), so 9 is the minimum.

## Consequences
- Amended by ADR 0020: glyphs of color fonts (COLR, sbix, CBDT, SVG) are drawn by Skia's glyph renderer, because they have no single outline. Regular text is unchanged.
- Text goldens were regenerated (14 files: text, typography-*). Shapes and positions are unchanged; edges are slightly lighter at small sizes, because CoreText's darkening no longer applies.
- Glyph outlines still come from the platform scaler (CoreText on macOS, FreeType on Linux). The outlines are font data, so they are expected to be identical. Verified: the macos-15 CI job matches the goldens generated on macOS 27 pixel-exactly (run 49235161761; the same job failed on the text goldens before this change). If they ever differ, the fallback is skia-safe's `freetype-alongside-native` feature with `FontMgr::custom_empty()` (probably a source build of Skia).
- Speed (serial draw time, this machine): kinetic-typography 971 → 921 ms; fixture D 195 → about 265 ms per 300 frames. Paths are prepared once per shaped text, not per frame.
- Linux goldens still do not exist (x86_64 raster code paths differ from arm64); the golden test skips there loudly.

## Alternatives
- Per-OS-version goldens: rejected by the owner; it accepts that the same JSON renders differently across macOS versions.
- FreeType everywhere now: kept as the fallback above; the outline approach avoids a Skia source build.
