# ADR 0017 — `blurQuality`: optional fast blur

Status: accepted (2026-12-14, owner approval)

## Context
On CPU, large-sigma blur and drop shadows are the main cost in effect-heavy scenes (see "CPU blur investigation" in docs/PROGRESS.md). No pixel-identical speedup was found. A downsampled blur was measured as 1.6–3× faster with small differences. Adopting it silently would break the pixel-exact contract, so the owner chose an explicit option.

## Decision
- Root field `"blurQuality": "exact" | "fast"`, default `"exact"`. It lives in the composition, not in a CLI flag: JSON is canonical, so the same file always renders the same pixels.
- `"fast"` applies to blur and shadow effects with sigma ≥ 10. They are computed as: scale by 1/k (linear sampling), blur with sigma/k, scale by k. k = 2 for sigma below 24, else 4, so the reduced sigma is always ≥ 5. Below that, Skia's three-box approximation is coarse; a first version with thresholds 4/16 measured 38–39 dB at those boundaries. Shadows use `drop_shadow_only` on the reduced blur, merged under the sharp input, so the layer itself stays exact. Smaller sigmas are byte-identical to `"exact"`.
- Layer padding grows by k pixels in fast mode, for the spread of linear resampling.
- A variance compensation for the resampling (sqrt(σ² − k²/4)) was measured, made no difference (box widths are integers), and was not kept.

## Evidence
- `crates/renderer/tests/blur_quality.rs`:
  - the default equals `"exact"`;
  - factor thresholds;
  - sigma 9 is byte-identical;
  - a white disc on black (worst case), at sigma 10/16/24/50: PSNR > 44 dB, max delta ≤ 8, ink within 2% (measured ≥ 46 dB, delta ≤ 6);
  - a fast shadow leaves the layer's interior byte-identical.
- Fixture `blur-fast` (golden, 3 frames); the fixture-wide tests cover worker, cache and random-access equality for it.
- End to end, M2 MacBook Air, default workers, exact → fast, 2 interleaved trials:
  - bench E 1080p60 5 s: 6.91/7.10 s → 4.93/5.18 s (≈ 1.4×);
  - showcase product-ad: 2.58/2.65 s → 1.42/1.49 s (≈ 1.8×);
  - brand film: no measurable gain. Timings were noisy: thermal throttling doubled run times during the trials.
- Video PSNR, fast vs exact: E 55.1 dB average; product-ad 49.9; brand film 47.5 (worst frame 44.8, compared side by side and indistinguishable).

## Consequences
- `"fast"` output is deterministic for a given platform, but it is a different reference. Goldens for fast scenes are separate fixtures.
- No CLI override. A draft or preview flag could be added later as an explicit, documented exception.
