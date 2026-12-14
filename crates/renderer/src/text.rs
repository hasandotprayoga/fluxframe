//! Shaped text via Skia textlayout (HarfBuzz + ICU), drawn as positioned glyph
//! runs so opacity and per-cluster transforms apply without re-shaping.

use fluxframe_core::{TextAlign, TextDirection};
use skia_safe::{
    font::Edging,
    textlayout::{
        FontCollection, ParagraphBuilder, ParagraphStyle, StrutStyle, TextAlign as SkAlign,
        TextDirection as SkDirection, TextStyle, TypefaceFontProvider,
    },
    Canvas, Color, Font, FontHinting, FontMgr, FontStyle, GlyphId, Matrix, Paint, Path, Point,
    Rect, Typeface,
};

/// Horizontal skew of a synthetic italic (about 14°, like CSS `oblique`).
const SYNTHETIC_ITALIC_SKEW: f32 = -0.25;

/// Glyphs of one shaped run with absolute positions in the layout box.
pub(crate) struct GlyphRun {
    /// Glyph outlines, already offset to their shaped positions. Text is
    /// drawn as paths by Skia's own rasterizer rather than through the
    /// platform glyph rasterizer (CoreText on macOS), whose anti-aliasing
    /// differs between OS versions. `None` for glyphs without an outline
    /// (spaces).
    paths: Vec<Option<Path>>,
    positions: Vec<Point>,
    /// Span index of every glyph (its paint).
    spans: Vec<u16>,
    /// Advance of every glyph including letter spacing (pixels).
    advances: Vec<f32>,
    /// Ink bounds of every glyph in layout coordinates.
    bounds: Vec<Rect>,
    /// Set when the run's font is a color font (COLR, sbix, CBDT): its
    /// glyphs are drawn by Skia's glyph renderer instead of as outlines.
    color: Option<ColorGlyphs>,
}

struct ColorGlyphs {
    font: Font,
    glyphs: Vec<GlyphId>,
    /// Per glyph: synthetic italic (the span asked for italic).
    slanted: Vec<bool>,
}

/// OpenType tables that carry color glyphs.
const COLOR_TABLES: [&[u8; 4]; 4] = [b"COLR", b"sbix", b"CBDT", b"SVG "];

fn is_color_font(tf: &Typeface) -> bool {
    tf.read_table_tags().is_some_and(|tags| {
        tags.iter()
            .any(|t| COLOR_TABLES.iter().any(|c| u32::from_be_bytes(**c) == *t))
    })
}

/// A shaped cluster: consecutive glyphs of one run sharing a HarfBuzz cluster
/// (a ligature, or a base with its combining marks, is one cluster).
pub(crate) struct Cluster {
    run: usize,
    start: usize,
    end: usize,
    /// Bounds center in layout coordinates (pivot for scale/rotation).
    center: Point,
    /// Visual line (0-based).
    pub line: usize,
    /// Left edge and advance width in layout coordinates.
    pub x: f32,
    pub advance: f32,
    /// UTF-8 byte range of the grapheme cluster in the layer text.
    pub text_range: (usize, usize),
}

/// Metrics of one laid-out line.
pub(crate) struct LineInfo {
    pub left: f32,
    pub width: f32,
    pub baseline: f32,
    pub ascent: f32,
    pub descent: f32,
    /// UTF-8 byte range of the line's text (without the trailing newline).
    pub text_range: (usize, usize),
}

pub(crate) struct ShapedText {
    /// Layout box: `maxWidth` when set, else ceil(max intrinsic width).
    pub width: f32,
    pub height: f32,
    runs: Vec<GlyphRun>,
    /// Union of glyph bounds in layout coordinates (conservative ink box).
    pub ink: Rect,
    /// In visual order: lines top to bottom, left to right.
    pub clusters: Vec<Cluster>,
    pub lines: Vec<LineInfo>,
}

/// One styled span; the layer text is the concatenation of all spans.
pub(crate) struct SpanOptions<'a> {
    pub text: &'a str,
    /// Primary family first, then the layer's fallbacks, in order.
    pub families: Vec<&'a str>,
    pub font_size: f32,
    pub italic: bool,
    pub letter_spacing: f32,
}

pub(crate) struct TextOptions<'a> {
    /// Never empty.
    pub spans: Vec<SpanOptions<'a>>,
    pub max_width: Option<f32>,
    pub line_height: Option<f32>,
    pub align: TextAlign,
    pub direction: TextDirection,
}

/// Font collection with only the registered typefaces: no system fonts and
/// no automatic fallback (characters must be covered by the listed families).
pub(crate) fn font_collection(fonts: &[(Typeface, &str)]) -> FontCollection {
    let mut provider = TypefaceFontProvider::new();
    for (tf, family) in fonts {
        provider.register_typeface(tf.clone(), Some(*family));
    }
    let mut fc = FontCollection::new();
    fc.set_asset_font_manager(Some(FontMgr::from(provider)));
    fc.set_default_font_manager(None, None);
    fc.disable_font_fallback();
    fc
}

/// Shape and lay out `o`. Errors describe uncovered characters.
pub(crate) fn shape(fc: &FontCollection, o: &TextOptions) -> Result<ShapedText, String> {
    let first = o.spans.first().ok_or("text has no spans")?;
    let style = |sp: &SpanOptions| {
        let mut ts = TextStyle::new();
        ts.set_font_families(&sp.families);
        ts.set_font_size(sp.font_size);
        ts.set_color(Color::BLACK);
        if sp.italic {
            ts.set_font_style(FontStyle::italic());
        }
        if sp.letter_spacing != 0.0 {
            ts.set_letter_spacing(sp.letter_spacing);
        }
        ts
    };
    let text: String = o.spans.iter().map(|sp| sp.text).collect();
    // Byte offset where each span starts (glyph -> span by its UTF-8 start).
    let mut span_starts = Vec::with_capacity(o.spans.len());
    let mut at = 0;
    for sp in &o.spans {
        span_starts.push(at);
        at += sp.text.len();
    }
    let span_of = |utf8: usize| {
        span_starts
            .partition_point(|&s| s <= utf8)
            .saturating_sub(1)
    };
    let ts = style(first);
    let mut ps = ParagraphStyle::new();
    ps.set_text_align(match o.align {
        TextAlign::Left => SkAlign::Left,
        TextAlign::Center => SkAlign::Center,
        TextAlign::Right => SkAlign::Right,
    });
    ps.set_text_direction(match o.direction {
        TextDirection::Rtl => SkDirection::RTL,
        _ => SkDirection::LTR,
    });
    ps.turn_hinting_off();
    ps.set_apply_rounding_hack(false);
    if let Some(lh) = o.line_height {
        // Uniform pixel line height: strut forced for every line, half leading.
        let mut strut = StrutStyle::new();
        strut
            .set_font_families(&first.families)
            .set_font_size(first.font_size)
            .set_height(lh / first.font_size)
            .set_height_override(true)
            .set_half_leading(true)
            .set_strut_enabled(true)
            .set_force_strut_height(true);
        ps.set_strut_style(strut);
    }
    ps.set_text_style(&ts);
    let mut b = ParagraphBuilder::new(&ps, fc.clone());
    for sp in &o.spans {
        b.push_style(&style(sp));
        b.add_text(sp.text);
        b.pop();
    }
    let mut p = b.build();
    p.layout(o.max_width.unwrap_or(f32::INFINITY));
    let missing = p.unresolved_codepoints();
    if !missing.is_empty() {
        let list: Vec<String> = missing
            .iter()
            .take(8)
            .map(|&c| {
                let ch = char::from_u32(c as u32)
                    .map(|c| format!("{c:?} "))
                    .unwrap_or_default();
                format!("{ch}U+{:04X}", c)
            })
            .collect();
        let mut families: Vec<&str> = Vec::new();
        for f in o.spans.iter().flat_map(|sp| sp.families.iter()) {
            if !families.contains(f) {
                families.push(f);
            }
        }
        return Err(format!(
            "{} character(s) have no glyph in fontFamily/fallbackFamilies [{}]: {}; register a font that covers them and list it in `fallbackFamilies` (there is no system fallback)",
            missing.len(),
            families.join(", "),
            list.join(", ")
        ));
    }
    let width = match o.max_width {
        Some(w) => w,
        None => {
            // Re-layout at the intrinsic width so `align` applies within the box.
            let w = p.max_intrinsic_width().ceil();
            p.layout(w);
            w
        }
    };
    let height = p.height();

    // Pass 1: glyph runs with their UTF-8 text offsets (paragraph is borrowed by visit).
    let mut runs: Vec<GlyphRun> = Vec::new();
    let mut raw: Vec<(usize, Vec<u32>)> = Vec::new(); // (line, utf8 start per glyph)
    p.visit(|line, info| {
        let Some(info) = info else { return };
        let origin = info.origin();
        let mut font = info.font().clone();
        // Explicit, platform-independent rasterization settings.
        font.set_edging(Edging::AntiAlias)
            .set_hinting(FontHinting::None)
            .set_subpixel(true)
            .set_linear_metrics(true)
            .set_baseline_snap(false)
            .set_embedded_bitmaps(false);
        let glyphs = info.glyphs();
        let positions: Vec<Point> = info.positions().iter().map(|p| *p + origin).collect();
        let color_font = is_color_font(&font.typeface());
        let starts: Vec<u32> = info
            .utf8_starts()
            .iter()
            .take(glyphs.len())
            .copied()
            .collect();
        let spans: Vec<u16> = starts
            .iter()
            .map(|&u| u16::try_from(span_of(u as usize)).unwrap_or(u16::MAX))
            .collect();
        // A requested italic the matched face lacks is slanted synthetically
        // about each glyph's baseline.
        let upright = !font.typeface().is_italic();
        let slanted: Vec<bool> = spans
            .iter()
            .map(|&si| upright && o.spans.get(usize::from(si)).is_some_and(|sp| sp.italic))
            .collect();
        let paths: Vec<Option<Path>> = glyphs
            .iter()
            .zip(&positions)
            .zip(&spans)
            .map(|((&g, &pos), &si)| {
                if color_font {
                    return None;
                }
                let path = font.get_path(g)?;
                let italic = o.spans.get(usize::from(si)).is_some_and(|sp| sp.italic);
                let path = if italic && upright {
                    path.with_transform(&Matrix::skew((SYNTHETIC_ITALIC_SKEW, 0.0)))
                } else {
                    path
                };
                Some(path.with_offset(pos))
            })
            .collect();
        // Advances from positions (they include letter spacing); the last
        // glyph of a run uses its font advance plus the span's spacing.
        let mut widths = vec![0.0f32; glyphs.len()];
        font.get_widths(glyphs, &mut widths);
        let advances: Vec<f32> = (0..glyphs.len())
            .map(|i| match positions.get(i + 1) {
                Some(next) => next.x - positions[i].x,
                None => {
                    let spacing = o
                        .spans
                        .get(usize::from(spans[i]))
                        .map_or(0.0, |sp| sp.letter_spacing);
                    widths[i] + spacing
                }
            })
            .collect();
        // Ink bounds: outlines for regular fonts; the glyph renderer's
        // bounds (bitmap or color layers) for color fonts.
        let bounds: Vec<Rect> = if color_font {
            let mut rects = vec![Rect::new_empty(); glyphs.len()];
            let mut color = font.clone();
            color.set_embedded_bitmaps(true);
            color.get_bounds(glyphs, &mut rects, None);
            rects
                .iter()
                .zip(&positions)
                .zip(&slanted)
                .map(|((r, &pos), &sl)| {
                    let r = if sl {
                        Matrix::skew((SYNTHETIC_ITALIC_SKEW, 0.0)).map_rect(r).0
                    } else {
                        *r
                    };
                    r.with_offset(pos)
                })
                .collect()
        } else {
            paths
                .iter()
                .map(|p| {
                    p.as_ref()
                        .map_or_else(Rect::new_empty, Path::compute_tight_bounds)
                })
                .collect()
        };
        let color = color_font.then(|| {
            let mut f = font.clone();
            f.set_embedded_bitmaps(true);
            ColorGlyphs {
                font: f,
                glyphs: glyphs.to_vec(),
                slanted,
            }
        });
        raw.push((line, starts));
        runs.push(GlyphRun {
            paths,
            positions,
            spans,
            advances,
            bounds,
            color,
        });
    });

    // Pass 2: group consecutive glyphs by grapheme cluster. A glyph's key is
    // the start of the grapheme containing its first character, so a base and
    // its combining marks share a key, and a ligature (one glyph) stays whole.
    let utf16_at = utf8_to_utf16_offsets(&text);
    let utf8_at = |u16: usize| utf16_at.partition_point(|&x| x < u16);
    // (grapheme UTF-16 start, UTF-8 range) of the glyph starting at `utf8`.
    let mut grapheme = |utf8: u32| -> (usize, (usize, usize)) {
        let u16 = utf16_at.get(utf8 as usize).copied().unwrap_or(0);
        match p.get_glyph_info_at_utf16_offset(u16) {
            Some(g) => {
                let r = g.grapheme_cluster_text_range;
                (r.start, (utf8_at(r.start), utf8_at(r.end)))
            }
            None => (u16, (utf8 as usize, utf8 as usize)),
        }
    };
    // (line, min x, cluster)
    let mut found: Vec<(usize, f32, Cluster)> = Vec::new();
    let mut ink = Rect::new_empty();
    for (run, (r, (line, starts))) in runs.iter().zip(&raw).enumerate() {
        let info: Vec<(usize, (usize, usize))> = starts.iter().map(|&u| grapheme(u)).collect();
        let keys: Vec<usize> = info.iter().map(|g| g.0).collect();
        // Ink bounds of what is drawn (outlines or color glyphs).
        let bounds = &r.bounds;
        let n = r.paths.len();
        let mut k = 0;
        while k < n {
            let mut end = k + 1;
            while end < n && keys.get(end) == keys.get(k) {
                end += 1;
            }
            let mut rect = Rect::new_empty();
            let mut min_x = f32::INFINITY;
            let mut max_x = f32::NEG_INFINITY;
            let mut text_range = (usize::MAX, 0);
            for g in k..end {
                rect.join(bounds[g]);
                ink.join(bounds[g]);
                min_x = min_x.min(r.positions[g].x);
                max_x = max_x.max(r.positions[g].x + r.advances[g]);
                let (a, b) = info[g].1;
                text_range = (text_range.0.min(a), text_range.1.max(b));
            }
            let center = if rect.is_empty() {
                r.positions[k]
            } else {
                rect.center()
            };
            found.push((
                *line,
                min_x,
                Cluster {
                    run,
                    start: k,
                    end,
                    center,
                    line: *line,
                    x: min_x,
                    advance: max_x - min_x,
                    text_range,
                },
            ));
            k = end;
        }
    }
    found.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
    let clusters: Vec<Cluster> = found.into_iter().map(|(_, _, c)| c).collect();
    let lines = p
        .get_line_metrics()
        .iter()
        .enumerate()
        .map(|(i, m)| {
            // Text range from the line's clusters (independent of Skia's index units).
            let (a, b) = clusters
                .iter()
                .filter(|c| c.line == i)
                .fold((usize::MAX, 0), |(a, b), c| {
                    (a.min(c.text_range.0), b.max(c.text_range.1))
                });
            LineInfo {
                left: m.left as f32,
                width: m.width as f32,
                baseline: m.baseline as f32,
                ascent: m.ascent as f32,
                descent: m.descent as f32,
                text_range: if a <= b { (a, b) } else { (0, 0) },
            }
        })
        .collect();
    Ok(ShapedText {
        width,
        height,
        runs,
        ink,
        clusters,
        lines,
    })
}

/// UTF-16 offset for every UTF-8 byte offset of `text` (length + 1 entries;
/// offsets inside a multi-byte character map to that character's start).
fn utf8_to_utf16_offsets(text: &str) -> Vec<usize> {
    let mut out = vec![0; text.len() + 1];
    let mut u16 = 0;
    for (i, c) in text.char_indices() {
        for slot in out.iter_mut().skip(i).take(c.len_utf8()) {
            *slot = u16;
        }
        u16 += c.len_utf16();
    }
    if let Some(last) = out.last_mut() {
        *last = u16;
    }
    out
}

impl ShapedText {
    /// All glyph outlines in layout coordinates (nonzero fill). Color
    /// glyphs have no outline and are left out.
    pub(crate) fn outline(&self) -> Path {
        let mut b = skia_safe::PathBuilder::new();
        for run in &self.runs {
            for p in run.paths.iter().flatten() {
                b.add_path(p, None);
            }
        }
        b.detach()
    }

    /// Draw all glyphs; `paints[span]` is the paint of each span (`None` =
    /// invisible).
    pub(crate) fn draw(&self, canvas: &Canvas, paints: &[Option<Paint>]) {
        for r in &self.runs {
            draw_glyphs(canvas, r, 0..r.paths.len(), paints);
        }
    }

    /// Draw cluster `c` (its glyphs only).
    pub(crate) fn draw_cluster(&self, canvas: &Canvas, c: &Cluster, paints: &[Option<Paint>]) {
        if let Some(r) = self.runs.get(c.run) {
            draw_glyphs(canvas, r, c.start..c.end.min(r.paths.len()), paints);
        }
    }
}

fn draw_glyphs(
    canvas: &Canvas,
    r: &GlyphRun,
    range: std::ops::Range<usize>,
    paints: &[Option<Paint>],
) {
    for g in range {
        let paint = r
            .spans
            .get(g)
            .and_then(|&s| paints.get(usize::from(s)))
            .and_then(Option::as_ref);
        let Some(paint) = paint else { continue };
        match (&r.color, r.paths.get(g)) {
            (Some(c), _) => {
                let (Some(&id), Some(&pos)) = (c.glyphs.get(g), r.positions.get(g)) else {
                    continue;
                };
                let mut font = c.font.clone();
                if c.slanted.get(g).copied().unwrap_or(false) {
                    font.set_skew_x(SYNTHETIC_ITALIC_SKEW);
                }
                // Color glyphs keep their own colors; the paint supplies
                // alpha (and the foreground color of COLR layers that use it).
                canvas.draw_glyphs_at(
                    &[id],
                    [pos].as_slice(),
                    Point::new(0.0, 0.0),
                    &font,
                    &outline_paint(paint),
                );
            }
            (None, Some(Some(path))) => {
                canvas.draw_path(path, &outline_paint(paint));
            }
            _ => {}
        }
    }
}

/// Glyph outlines are filled with anti-aliasing (as the glyph rasterizer did).
fn outline_paint(paint: &Paint) -> Paint {
    let mut p = paint.clone();
    p.set_anti_alias(true);
    p
}

impl Cluster {
    pub(crate) fn center(&self) -> Point {
        self.center
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tf(name: &str) -> Typeface {
        let path = format!(
            "{}/../../packages/schema/fixtures/valid/assets/{name}",
            env!("CARGO_MANIFEST_DIR")
        );
        let bytes = std::fs::read(&path).expect("font file");
        FontMgr::new()
            .new_from_data(skia_safe::Data::new_copy(&bytes), None)
            .expect("typeface")
    }

    fn shaped(text: &str, families: &[&str], dir: TextDirection) -> Result<ShapedText, String> {
        let fonts = [
            (tf("NotoSans-Regular.ttf"), "Noto Sans"),
            (tf("Inter-Regular.ttf"), "Inter"),
            (tf("NotoSansArabic-Regular.ttf"), "Noto Sans Arabic"),
            (tf("NotoSansHebrew-Regular.ttf"), "Noto Sans Hebrew"),
        ];
        let fc = font_collection(&fonts);
        shape(
            &fc,
            &TextOptions {
                spans: vec![SpanOptions {
                    text,
                    families: families.to_vec(),
                    font_size: 32.0,
                    italic: false,
                    letter_spacing: 0.0,
                }],
                max_width: None,
                line_height: None,
                align: TextAlign::Left,
                direction: dir,
            },
        )
    }

    fn glyphs(s: &ShapedText) -> usize {
        s.runs.iter().map(|r| r.paths.len()).sum()
    }

    #[test]
    fn latin_ligature_is_one_cluster() {
        let s = shaped("office", &["Noto Sans"], TextDirection::Ltr).expect("shape");
        // "ffi" ligates: fewer glyphs than characters, and fewer clusters.
        assert!(
            glyphs(&s) < 6,
            "expected a ligature, got {} glyphs",
            glyphs(&s)
        );
        assert!(s.clusters.len() < 6, "{} clusters", s.clusters.len());
    }

    #[test]
    fn combining_marks_join_their_base_cluster() {
        // e + U+0301 composes to the precomposed é glyph (HarfBuzz normalization).
        let s = shaped("e\u{301}x", &["Noto Sans"], TextDirection::Ltr).expect("shape");
        assert_eq!((glyphs(&s), s.clusters.len()), (2, 2));
        // q + U+0301 has no precomposed form: the mark is its own glyph but
        // stays in the base's cluster, so cluster animation never splits it.
        let s = shaped("q\u{301}x", &["Noto Sans"], TextDirection::Ltr).expect("shape");
        assert_eq!(glyphs(&s), 3, "base, mark and x keep their glyphs");
        assert_eq!(s.clusters.len(), 2);
    }

    #[test]
    fn rtl_arabic_joins_and_orders_visually() {
        let s = shaped("سلام", &["Noto Sans Arabic"], TextDirection::Rtl).expect("shape");
        assert_eq!(s.clusters.len(), 4);
        // Visual order is left to right; the logically first letter (س) is rightmost.
        let xs: Vec<f32> = s.clusters.iter().map(|c| c.center.x).collect();
        assert!(xs.windows(2).all(|w| w[0] < w[1]), "{xs:?}");
        let first_logical = s
            .clusters
            .iter()
            .max_by(|a, b| a.center.x.total_cmp(&b.center.x))
            .map(|c| c.start);
        assert!(first_logical.is_some());
    }

    #[test]
    fn rtl_paragraph_puts_trailing_digits_on_the_left() {
        // Logical "שלום 12": in an RTL paragraph the number is visually leftmost,
        // and the digits themselves stay left-to-right ("1" left of "2").
        let s = shaped(
            "שלום 12",
            &["Noto Sans Hebrew", "Noto Sans"],
            TextDirection::Rtl,
        )
        .expect("shape");
        let n = s.clusters.len();
        assert!(n >= 6, "{n} clusters");
        let digit_run = s.clusters[0].run;
        assert_eq!(
            s.clusters[1].run, digit_run,
            "two leftmost clusters are the digits"
        );
        assert_ne!(s.clusters[n - 1].run, digit_run, "Hebrew is on the right");
    }

    #[test]
    fn fallback_families_cover_mixed_scripts_in_order() {
        assert!(
            shaped("Hi שלום", &["Inter"], TextDirection::Ltr).is_err(),
            "Hebrew is not in Inter"
        );
        let s = shaped(
            "Hi שלום",
            &["Inter", "Noto Sans Hebrew"],
            TextDirection::Ltr,
        )
        .expect("fallback");
        assert!(s.runs.len() >= 2, "Latin and Hebrew runs");
    }

    #[test]
    fn missing_glyph_reports_code_points() {
        let e = shaped("A中", &["Inter", "Noto Sans Hebrew"], TextDirection::Ltr)
            .err()
            .expect("missing glyph");
        assert!(e.contains("U+4E2D"), "{e}");
        assert!(e.contains("no system fallback"), "{e}");
    }

    #[test]
    fn overlong_word_behavior_is_pinned() {
        // Documented behavior: a word wider than maxWidth is broken between
        // grapheme clusters onto more lines; nothing is drawn past the box.
        let fonts = [(tf("Inter-Regular.ttf"), "Inter")];
        let fc = font_collection(&fonts);
        let s = shape(
            &fc,
            &TextOptions {
                spans: vec![SpanOptions {
                    text: "Supercalifragilistic",
                    families: vec!["Inter"],
                    font_size: 20.0,
                    italic: false,
                    letter_spacing: 0.0,
                }],
                max_width: Some(60.0),
                line_height: Some(24.0),
                align: TextAlign::Left,
                direction: TextDirection::Ltr,
            },
        )
        .expect("shape");
        let max_right = s
            .runs
            .iter()
            .flat_map(|r| r.positions.iter())
            .map(|p| p.x)
            .fold(0.0f32, f32::max);
        assert!(s.height > 24.0, "word is broken onto several lines");
        assert!(max_right < 60.0, "no glyph starts past maxWidth");
    }

    #[test]
    fn multiline_and_line_height() {
        let fonts = [(tf("Inter-Regular.ttf"), "Inter")];
        let fc = font_collection(&fonts);
        let mk = |lh: Option<f32>, mw: Option<f32>, text: &str| {
            shape(
                &fc,
                &TextOptions {
                    spans: vec![SpanOptions {
                        text,
                        families: vec!["Inter"],
                        font_size: 20.0,
                        italic: false,
                        letter_spacing: 0.0,
                    }],
                    max_width: mw,
                    line_height: lh,
                    align: TextAlign::Center,
                    direction: TextDirection::Ltr,
                },
            )
            .expect("shape")
        };
        let three = mk(Some(30.0), None, "one\ntwo\nthree");
        assert_eq!(three.height, 90.0, "3 lines x 30 px");
        let wrapped = mk(Some(30.0), Some(60.0), "wrap these words please");
        assert_eq!(wrapped.width, 60.0);
        assert!(
            wrapped.height >= 90.0,
            "wraps to several lines: {}",
            wrapped.height
        );
    }
}
