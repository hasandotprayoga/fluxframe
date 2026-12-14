# ADR 0020 — Production needs, group C (transparency, rotationY, patterns, symbols, color emoji, preview)

Status: accepted (2026-12-14, owner approval for all items of the HaelTech feature list)

## Decisions
- **Transparent background.**
  - `"background": "transparent"` clears to alpha 0. Output stays unpremultiplied RGBA, so `fluxframe frame` writes RGBA PNGs (color type 6), and anti-aliased edges keep their own color.
  - `render` refuses it with exit 2, because H.264 MP4 has no alpha.
  - Alpha video (ProRes 4444, VP9 alpha) is not implemented: it needs its own encoder settings and verification path.
- **rotationY.**
  - Any layer may set `rotationY` (degrees, animatable) and `perspective` (viewer distance, default 1000 px).
  - The node matrix becomes `translate · rotate · T(0, c) · P · T(0, −c) · scale · translate(−anchor)`, with `P = [[cos θ, 0, 0], [0, 1, 0], [sin θ / d, 0, 1]]` and `c` the layer's vertical center relative to the anchor (scaled). This is a 2D projection of the plane turned about the vertical axis through the anchor, seen from the layer's vertical center; there is no z-buffer and no lighting.
  - Amended 2026-12-14 after owner feedback: at first the projection was centered on the anchor, so a `top-left` door kept a straight top edge and narrowed only at the bottom. Now both edges converge for any anchor. Center-anchored layers are unchanged.
  - Past 90° the layer shows mirrored, like a card's back. At exactly ±90° it is skipped, being seen edge-on.
  - Content whose projective depth `w` would be ≤ 0.05 (at or behind the viewer) is not drawn for that frame. This rule needs known content bounds, so groups with unknown bounds are drawn anyway.
  - The cache hashes `rotationY` and `perspective` with the other state.
- **Pattern fill.**
  - `fill: {type: "pattern", tile: <svg or image asset>, size: [w, h], offset?: [x, y]}`. The offset can be animated with `patternX` / `patternY`.
  - The tile shader is built once per layer:
    - an SVG tile is recorded as a picture (vector, rasterized by Skia at draw scale);
    - an image tile is sampled like image layers.
  - Each frame only shifts the shader's local matrix.
  - Deviation: the request proposed inline tile *layers*. Reusing assets keeps tiles static, validated and cheap, and SVG assets cover drawn patterns.
- **Symbols.**
  - `symbols: {name: layer}` at the root, and a `{"type": "use", "symbol": name}` layer.
  - The compiler expands an instance into a group whose child is a fresh copy of the symbol, so the renderer and cache need no new node kind.
  - Ids inside an instance are `<use id>/<layer id>`; group ids inside the symbol add nothing.
  - Times in the copy are shifted by the instance `start`, so symbol time 0 is the instance start.
  - `overrides` per layer id support `color` (solid layers, text), `opacity`, `text` (plain text) and `visible: false`. A key `"<use id>/<layer id>"` reaches into a nested instance. Overrides of animated properties are rejected.
  - Errors inside a symbol point into `$.symbols.<name>`.
  - Reference cycles are rejected at the symbol.
  - Expansion stops once the layer limit (10 000) is exceeded. A 2^24 doubling chain fails in well under a second (test).
  - Symbols are validated where they are used.
- **Color emoji.**
  - Glyphs from a font with COLR, sbix, CBDT or SVG tables are drawn with Skia's glyph renderer (`draw_glyphs_at`, embedded bitmaps on) instead of as outlines.
  - Ink bounds come from the font's glyph bounds.
  - Paint alpha (layer, run and cluster opacity) applies. COLR foreground layers use the text color.
  - This is the one exception to ADR 0011, because color glyphs have no single outline. It is scaler-dependent, which is why these goldens are not committed.
  - Fonts must still be registered. There is no system fallback, and a missing glyph is still an error that names the layer.
  - Apple Color Emoji (about 180 MB) exceeds the 64 MiB asset limit. Use Noto Color Emoji (OFL) instead.
  - Test: `typography::color_emoji_from_a_registered_font_draws_in_color` uses the platform's emoji font when installed. It is skipped otherwise; CI Linux installs `fonts-noto-color-emoji`.
- **Preview.**
  - `fluxframe preview comp.json [--port 8787]` runs a single-threaded HTTP/1.1 server bound to 127.0.0.1.
  - It serves a fixed page with a scrub slider and real-time playback that skips frames when rendering is slow, plus `/info`, `/version` and `/frame?i=N` (PNG).
  - It reloads when the JSON file's mtime or size changes. A failed reload shows the error and keeps the last good scene. Changes to asset files alone are not detected.
  - Security: only `GET` is accepted, and only fixed routes. Requests are limited to 8 KiB with a 5 s I/O timeout. The `Host` header must be the server's own address, as a DNS-rebinding guard. No files are served.
  - This is a preview tool, not the M6 studio: there is no editing, timeline UI or audio.
