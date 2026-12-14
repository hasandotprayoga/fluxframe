# ADR 0002 — Composition v1 (P0 subset) semantics

Status: accepted for M1 (2026-12-14). M2 adds JSON Schema parity, groups and golden fixtures.

## Decisions
- **Parsing**: JSON → `serde_json::Value`; `version` checked first (only `1`), then typed deserialization with `deny_unknown_fields` and `serde_path_to_error` so parse errors carry a JSON path (`$.layers[1].bogus`). Semantic validation collects *all* issues, each with a JSON path.
- **Layer model**: one struct with optional fields; type-specific presence is validated explicitly (`field 'asset' is not allowed on rect layers`). Types: `rect`, `image`, `text`.
- **Frame clock**: `N = ceil(snap(duration*fps))`, frame `i` sampled at `t = i/fps` (f64). `snap` rounds values within 1e-6 frames of an integer (so `0.1 s * 30 fps = 3`, not 4). Visibility `[start, end)` is compiled to integer frames `ceil(snap(start*fps)) .. ceil(snap(end*fps))`.
- **Animation**: properties `x`, `y`, `scale`, `opacity`. Clamp outside keyframes; easing on the outgoing keyframe (last keyframe's easing unused); strictly increasing times; one track per property; a property may have a static value *or* a track, not both. Easings: linear, easeInQuad, easeOutCubic, easeInOutCubic — all stay in [0,1], so no overshoot in P0.
- **Transform**: `translate(x,y) · scale(s) · translate(-anchor)`; anchor `top-left` (default) or `center` of local bounds. Rotation is not in P0.
- **Colors**: `#RRGGBB` / `#RRGGBBAA`, sRGB, non-premultiplied. Background must be opaque (MP4 output is opaque).
- **Opacity**: applied per leaf draw via paint alpha (equivalent to isolated compositing for single-draw leaves). Group opacity isolation is M2.
- **Fonts**: explicit registry via assets `{"type":"font","src":...,"family":...}`; `fontFamily` must match a registered family; duplicates rejected; **no system fallback**. Text containing a character without a glyph is rejected (`exit 2`), never rendered as tofu.
- **Text (P0)**: single line, no control characters. Drawn with Skia `drawSimpleText` — **no shaping, kerning or ligatures**. Local bounds: width = advance width, height = descent − ascent (font metrics), baseline at −ascent. Font settings fixed: antialias edging, no hinting, subpixel positioning, linear metrics, no embedded bitmaps. Multiline shaping is M2B.4 (prebuilt `textlayout` binaries verified to exist for macOS arm64 and Linux x86_64).
- **Images**: PNG and JPEG only (decoder allowlist), decoded once to RGBA8888 premul sRGB (ICC converted by Skia; EXIF orientation applied by the codec), mipmaps built at load; sampled bilinear + linear mipmaps. `fit`: contain (default, centered letterbox), cover (centered crop), stretch.
- **Assets**: local relative paths only; `:` (URLs/schemes), absolute paths and NUL rejected; canonicalized and must stay inside the composition directory (symlink escapes rejected). Limits: 64 MiB per file, 256 MiB decoded (base + 1/3 for mipmaps), checked before decoding.
- **Limits (defaults)**: dimensions ≤ 4096, ≤ 16M px, duration ≤ 300 s, fps 1–120, ≤ 1000 layers, ≤ 100k keyframes, ≤ 16384 chars/text, composition JSON ≤ 16 MiB, coordinates |v| ≤ 1e6, scale ≤ 1000, fontSize ≤ 4096.
