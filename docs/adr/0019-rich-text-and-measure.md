# ADR 0019 — Rich text runs, letter spacing, italic, and `fluxframe measure` (group B)

Status: accepted (2026-12-14, owner approval for all items of the HaelTech feature list)

## Context
HaelTech Short measured text with Pillow or Chrome to place highlights and karaoke captions. Those layouts drifted from FluxFrame's own shaping. Accent words also needed separate layers.

## Decisions
- **One paragraph, many spans.** A text layer has either `text` or `runs`, never both.
  - Each run sets its own `text`, and optionally `color`, `opacity`, `fontFamily`, `fontSize`, `fontStyle` and `letterSpacing`. Anything a run leaves unset inherits from the layer.
  - All runs are shaped together as one Skia paragraph, so line breaking, bidi and kerning work across run boundaries.
  - Layer `fallbackFamilies` apply after each run's family.
  - The strut (the `lineHeight` box) uses the first run's font.
  - Limits: 1–128 runs; the concatenated text counts against `maxTextChars`.
- **Animatable runs.**
  - `runs[i].color` is a color track, like `stops[i].color`.
  - `runs[i].opacity` is a 0..1 numeric track that multiplies the layer opacity and the cluster-animation opacity.
  - As for other properties, a static value and a track on the same run is an error.
  - Fonts, sizes and spacing are layout properties, so they are static; animating them would re-shape every frame.
- **Per-glyph paint.**
  - Every shaped glyph records the run it came from (by its UTF-8 start offset), and drawing picks that run's paint.
  - Cluster animation is unchanged: clusters are graphemes in visual order, and a cluster may span runs.
- **letterSpacing.** Implemented with Skia's `TextStyle::set_letter_spacing`, which adds the amount after each glyph. Measured line widths include it.
- **Italic.**
  - `fontStyle: "italic"` requests the italic style through the font matcher.
  - Fonts are registered by family, so a separately registered italic file under the same family is chosen when Skia's matcher finds it.
  - Otherwise each glyph outline is skewed by −0.25 (≈14°) about its baseline origin. The skew is decided per glyph run: if the matched typeface is not italic, the glyphs are slanted.
  - Synthetic italic changes ink, not advances, so neighbouring glyphs keep their spacing.
- **Measurement = rendering.**
  - `SkiaCpuRenderer::text_metrics(layer_id)` returns the layout box, ink bounds, lines (text, left, width, baseline, ascent, descent) and grapheme clusters (text, line, x, advance).
  - All of these come from the same `ShapedText` that is drawn.
  - `fluxframe measure` exposes this in three modes:
    - `--layer <id>`;
    - ad-hoc `--text/--font/--size [--max-width --line-height --letter-spacing --italic]`;
    - `--batch file.jsonl`, with one text-layer object per line.
  - Ad-hoc and batch requests become text layers in a temporary composition that keeps only the original font assets. They are therefore validated with the same rules, and errors name `request N: field`.
  - Whitespace at a soft line break has no glyph, so it is not a cluster.
- **Verification.**
  - The ink box from `text_metrics` is compared with the lit pixels of a rendered frame, within ±1 px. Cases: plain, spaced, synthetic-italic and mixed-size runs.
  - Cluster advances sum to the line width.
  - The cache equivalence test mutates only one run's color or opacity, and a mutation test confirms both are hashed.

## Not done
- Per-run font weight (register the bold face as its own family instead).
- Underline or strikethrough, per-run background, and animated font size or letter spacing.
- OpenType feature toggles.
