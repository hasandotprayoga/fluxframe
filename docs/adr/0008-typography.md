# ADR 0008 — Typography: shaped paragraphs, explicit fallback, cluster animation (M2B.4)

Status: accepted (M2B.4)

## Context
MOTION_GRAPHICS.md requires Skia paragraph shaping, preserved grapheme clusters and ligatures, an explicit ordered font fallback with no system fallback, a documented missing-glyph policy, and per-cluster animation by shaped cluster in visual order. M1 drew single-line text with `Canvas::draw_str` (no shaping and no kerning).

## Decision
- **Shaping**: the `textlayout` feature of skia-safe 0.159 (skparagraph + HarfBuzz + ICU). ICU data is embedded in the binary (default `embed-icudtl`), so line breaking does not depend on system ICU.
- **Font collection**: `TypefaceFontProvider` holds only the composition's registered typefaces (by family). It is set as the asset font manager, the default font manager is unset, and `disable_font_fallback()` is called. The text style families are `[fontFamily, ...fallbackFamilies]`, in order.
- **Missing glyphs**: after layout, any `unresolved_codepoints()` → setup error (`SetupError::Content`, exit 2) at `$.layers[i].text`, listing up to 8 code points and the families tried. There is no `.notdef` rendering and no silent fallback. `validate` runs this check too.
- **Layout**: hinting is off and the rounding hack is off. `maxWidth` is the wrap width and box width. Without it, the paragraph is laid out again at `ceil(maxIntrinsicWidth)` so that `align` acts inside the box. `lineHeight` is a forced strut (`height = lineHeight/fontSize`, height override, half leading), so every line is exactly `lineHeight` px. `direction: auto` is resolved in core from the first strong character (simplified bidi P2/P3: Hebrew/Arabic/Syriac/Thaana/NKo/… blocks are RTL; any other alphabetic character is LTR; default LTR).
- **Drawing**: the paragraph is used only for layout. At setup, `Paragraph::visit` collects glyph runs (font, glyph ids, absolute positions). Each run font gets the deterministic settings used since M1 (antialias edging, no hinting, subpixel, linear metrics, no baseline snap, no embedded bitmaps). Frames draw the cached runs with `draw_glyphs_at`, so per-frame opacity and transforms never re-shape. This is the shaped-text cache required by MOTION_GRAPHICS.md (immutable for the job).
- **Clusters**: glyphs are grouped by grapheme. The key of each glyph is the grapheme start (`get_glyph_info_at_utf16_offset`) of its first UTF-8 offset. A base plus its combining marks is one cluster, and a ligature glyph is one cluster. Clusters are sorted by (line, leftmost glyph x), which is visual order. The pivot is the cluster's glyph-bounds center.
- **clusterAnimation**: a template of tracks (`x`, `y`, `scale`, `rotation`, `opacity`) compiled with the same validation as layer tracks (shared `compile_tracks`). Cluster `i` samples at `t − i·stagger`. The values are relative (offset; scale/rotation about the pivot; opacity multiplies the layer opacity). The sampling is a pure function of `(i, t)`, so random access holds.

## Consequences
- Old text goldens changed (fixture `text`: up to 1799 pixels, delta ≤ 183) because HarfBuzz applies kerning that `draw_str` did not. The glyphs and positions were reviewed side by side; the change is only a sub-pixel shift. The goldens were regenerated.
- RTL cluster order is visual (left to right), as the spec allows with documentation. A stagger reveals Arabic/Hebrew from the left edge.
- Animating Arabic clusters separately keeps their joined (contextual) forms; the glyphs are not re-shaped when a cluster moves.
- Bench A/B wall time is unchanged within noise (A 1.58–1.61 s, B 1.24 s vs 1.22 s baseline; on battery; no claim).

## Not supported (documented; rejected or not offered)
Rich text, justify, vertical text, text on path, tabs/control characters other than `\n` (rejected), font features and variations, hyphenation, and per-word animation (only clusters). Color emoji fonts are not tested, and embedded bitmaps are disabled. The simplified `auto` direction does not implement full UAX #9 paragraph detection beyond the first strong character. Line breaking follows ICU and Skia (a word wider than `maxWidth` breaks between graphemes), not CSS.

## Fonts
Test fonts are Noto Sans, Noto Sans Arabic and Noto Sans Hebrew (OFL 1.1), downloaded 2026-12-14 from notofonts.github.io. The URLs and SHA-256 hashes are in `packages/schema/fixtures/valid/assets/README.md`.
