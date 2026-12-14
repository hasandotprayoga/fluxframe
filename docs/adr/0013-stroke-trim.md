# ADR 0013 — Stroke trim (P2.2)

Status: accepted (2026-12-14, part of the owner-approved P2 motion sub-gates)

## Context
"Draw-on" lines, progress rings and spinners need part of a stroke to be visible, animated over time. Before P2.2 this could only be faked with masks.

## Decision
- **Fields.** `stroke.trimStart` (default 0), `stroke.trimEnd` (default 1), `stroke.trimOffset` (default 0), on rect, ellipse and path layers. All three are animatable as `trimStart`, `trimEnd`, `trimOffset`. They need a `stroke`, follow the "static or track, not both" rule, and are not allowed in `clusterAnimation`.
- **Semantics.** The values are fractions of the total path length. Every contour counts, in path order. This is Skia's `SkTrimPathEffect` measure: one logical segment can span contours. Sampling clamps start and end to [0, 1]. The visible length is `max(0, end - start)`. The segment starts at `start + offset`, taken modulo 1, and a segment that runs past the end wraps to the beginning (Skia's inverted mode draws `from..1` and `0..to-1`). Length 0 draws nothing, not even round caps. Length 1 draws the full stroke with no path effect.
- **Stroke only.** Trim never changes the fill. A filled shape keeps its whole fill.
- **Start points.** Built-in shapes are drawn as explicit contours when trimmed, so the start does not depend on Skia's per-shape defaults. All run clockwise:
  - rect: the top-left corner;
  - rounded rect: where the top edge begins, after the top-left arc;
  - ellipse: 12 o'clock.

  Path layers follow their own `d` order. These start points were checked on skia-safe 0.159 (`Path::*_with_start_index`) and are pinned by the `trim-paths` golden.
- **Cache.** The trim props are hashed into the content signature. A mutation test (trim hashing disabled) makes `cache_tracks_every_subtree_change` fail.

## Consequences
- `Stroke` gains `trim: Option<Trim>` (`None` when no trim field or track is present, so untrimmed strokes take the old path and existing goldens are byte-identical).
- Path-effect strokes on rect/ellipse go through `draw_path` instead of `draw_rect`/`draw_oval`. Only trimmed strokes are affected.
- Not compatibility-tested against other tools' trim implementations. The convention resembles common motion-graphics tools, but no compatibility is claimed.
