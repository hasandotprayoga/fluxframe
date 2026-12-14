# ADR 0012 — Color and gradient animation (P2.1)

Status: accepted (2026-12-14, part of the owner-approved P2 motion sub-gates)

## Context
Before P2.1 every animated property was a number (`Track` of `f64`). Fills, strokes, gradient stops and text could only change color by cross-fading two layers. P2 asks for color animation as a first-class property, without breaking random access or the raster cache.

## Decision
- **Properties.** `color` (solid `color`/`fill` of rect, ellipse, path; text `color`), `strokeColor` (requires `stroke`) and `stops[i].color` (gradient fill with a stop `i`, `i` < 64, canonical decimal). Keyframe `value` is a `#RRGGBB` or `#RRGGBBAA` string for these properties and a number for all others. A wrong value type is rejected at `…keyframes[k].value`. Color tracks are not accepted in `clusterAnimation`.
- **Static plus track.** For numeric properties, a static value and a track for the same property are rejected. For colors the static value stays required, because it declares the paint (solid, stroke or gradient stop). The track then replaces it. Tracks clamp to their first and last keyframes, so the static value is never drawn.
- **Interpolation.** `ColorTrack` holds four channel `Track`s (r, g, b, a in 0..=255) with shared times and easings. Channels interpolate in **unpremultiplied, gamma-encoded sRGB**, the same space colors are written in. After easing, each channel is rounded and clamped to 0..=255, so overshooting Bézier/spring easings saturate instead of wrapping. This is not perceptual (OKLab) interpolation; midpoints between saturated complementary colors look darker than in a perceptual space. Users can add a midpoint keyframe. Perceptual interpolation would be a new opt-in field, not a change to this default.
- **Rendering.** Paints sample their `ColorProp` at the frame time `t`. Random access is preserved: the color is a pure function of `t`.
- **Cache.** The raster-cache content signature hashes every *animated* sampled color (fill, each gradient stop, stroke, text). Static colors are covered by node identity, as before. A mutation test (color hashing disabled) makes `cache_tracks_every_subtree_change` fail, so the test covers this.

## Consequences
- `Fill::Solid`, `GradientStop::color`, `Stroke::color` and text `color` are `ColorProp` in the compiled tree. SVG nodes keep plain `Rgba8` (SVG content stays static).
- JSON Schema: keyframe `value` is `number | string`; the per-property `if/then` constrains it (numbers for numeric properties, the color pattern for color properties). Applicability (solid vs gradient, stop index in range) is checked by the Rust validator; schema/Rust parity fixtures cover both sides.
- SDK: `colorTrack(property, keyframes)` checks color strings locally (`bad_color`). The timing helpers (`sequence`, `repeat`, …) stay numeric.
- Existing goldens are unchanged. The new `color-animation` fixture adds three golden frames.
