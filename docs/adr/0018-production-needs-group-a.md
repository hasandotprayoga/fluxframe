# ADR 0018 — Production needs, group A (mirror, path commands, dash, ellipse gradients, audio fades, limits, sheet)

Status: accepted (2026-12-14, owner approval for all items of the HaelTech feature list)

## Context
The owner's production (HaelTech Short) listed features it had to work around: Pillow/Chrome measurement, PNG baking, pre-mixed SFX. Group A collects the small, low-risk items.

## Decisions
- **Negative scale.** `scale`, `scaleX` and `scaleY` accept −1000…1000; a negative value mirrors the layer about its anchor. The renderer skips only a scale of exactly 0.
  - Compatibility rule: an eased overshoot (spring/back) below 0 is still clamped to 0, unless the author wrote a negative value (static, or any keyframe). Without this, existing compositions whose springs dip below 0 would suddenly flip. The `scale-axes-clamp` golden is unchanged.
- **Path data.** All SVG 1.1 commands are parsed:
  - `S`/`T` reflect the previous control point (or use the current point after a non-matching command);
  - `A` is converted to cubics of at most 90° each, using SVG implementation notes F.6.5/F.6.6;
  - radii that are too small are scaled up; a zero radius gives a line; identical endpoints give nothing;
  - flags are a single `0`/`1` and may be written without separators.
  This applies to paths, clip paths, masks, motion paths and SVG assets (one parser). Arc output is always cubics, so trim, motion paths and bounds need no arc case.
- **Dash.**
  - `stroke.dash` holds 1–16 non-negative lengths, not all 0. An odd list is repeated, as in SVG.
  - `stroke.dashOffset` can be static, or animated with a `dashOffset` track.
  - Skia's dash effect is composed after trim (`compose(dash, trim)`), so a dashed line can also "draw on".
  - The raster cache hashes the intervals and the sampled offset (verified by a mutation check).
- **Elliptical radial gradients.** `radius` is a number or `[rx, ry]`. Rendered as a circle of radius rx with a local matrix scaling y by ry/rx about the center.
- **Audio.**
  - Up to 64 tracks.
  - `fadeIn` / `fadeOut` are sample-exact linear `afade`s inside each track's chain, after the trim.
  - The fade-out ends where the clip stops playing: the minimum of `duration`, the probed source end and the composition end. The CLI computes this from ffprobe.
  - The core checks `fadeIn + fadeOut` against the duration-or-composition bound; the CLI checks it against the real length (exit 3).
  - Loudness normalization is not included (two-pass, separate decision).
- **Limits.** `max_nodes` is now 10,000. Measured on a 1080p60 2 s rig scene of 10-part groups, render end to end:
  - 1,000 layers: 1.00 s (w1), 0.74 s (w4);
  - 10,000 layers: 1.70 s (w1), 1.14 s (w4); validation uses 49 MB RSS.
- **Missing glyph errors** name the text layer id as well as the JSON path.
- **Contact sheet.**
  - `fluxframe sheet comp.json [--at t1,t2… | --every s | --count n] [--cols 5] [--width 384] -o sheet.png`.
  - Cells are scaled with mipmapped linear sampling on a neutral gutter; at most 200 cells.
  - Times map to frame `floor(t·fps)`, clamped to the last frame; stderr lists each cell's time.
  - No text labels: there is no system font, by design.

## Evidence
See docs/PROGRESS.md "Group A". Summary:
- fixtures: `mirror`, `path-arcs`, `dash`, `radial-ellipse` goldens, plus invalid/semantic fixtures;
- path-parser unit tests (reflection, arc geometry within 0.03% of the radius, compact flags, degenerate arcs);
- the scale-sign unit test;
- dash periodicity and a cache mutation check;
- an end-to-end audio fade envelope test;
- the CLI sheet test;
- the glyph-error id assertion.

## Consequences
- Fixtures that used arcs as "unsupported" examples now use invalid flags or unknown commands.
- Mirroring with `scaleX: -1` keeps the anchor point fixed. A top-left anchored layer therefore extends to the left of `x`, as in other tools.
