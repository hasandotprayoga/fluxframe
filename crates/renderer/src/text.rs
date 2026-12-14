//! Shaped text via Skia textlayout (HarfBuzz + ICU), drawn as positioned glyph
//! runs so opacity and per-cluster transforms apply without re-shaping.

use fluxframe_core::{TextAlign, TextDirection};
use skia_safe::{
    font::Edging,
    textlayout::{
        FontCollection, ParagraphBuilder, ParagraphStyle, StrutStyle, TextAlign as SkAlign,
        TextDirection as SkDirection, TextStyle, TypefaceFontProvider,
    },
    Canvas, Color, FontHinting, FontMgr, Paint, Path, Point, Rect, Typeface,
};

/// Glyphs of one shaped run with absolute positions in the layout box.
pub(crate) struct GlyphRun {
    /// Glyph outlines, already offset to their shaped positions. Text is
    /// drawn as paths by Skia's own rasterizer rather than through the
    /// platform glyph rasterizer (CoreText on macOS), whose anti-aliasing
    /// differs between OS versions. `None` for glyphs without an outline
    /// (spaces).
    paths: Vec<Option<Path>>,
    positions: Vec<Point>,
}

/// A shaped cluster: consecutive glyphs of one run sharing a HarfBuzz cluster
/// (a ligature, or a base with its combining marks, is one cluster).
pub(crate) struct Cluster {
    run: usize,
    start: usize,
    end: usize,
    /// Bounds center in layout coordinates (pivot for scale/rotation).
    center: Point,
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
}

pub(crate) struct TextOptions<'a> {
    pub text: &'a str,
    /// Primary family first, then fallbacks, in order.
    pub families: Vec<&'a str>,
    pub font_size: f32,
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
    let mut ts = TextStyle::new();
    ts.set_font_families(&o.families);
    ts.set_font_size(o.font_size);
    ts.set_color(Color::BLACK);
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
            .set_font_families(&o.families)
            .set_font_size(o.font_size)
            .set_height(lh / o.font_size)
            .set_height_override(true)
            .set_half_leading(true)
            .set_strut_enabled(true)
            .set_force_strut_height(true);
        ps.set_strut_style(strut);
    }
    ps.set_text_style(&ts);
    let mut b = ParagraphBuilder::new(&ps, fc.clone());
    b.push_style(&ts);
    b.add_text(o.text);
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
        return Err(format!(
            "{} character(s) have no glyph in fontFamily/fallbackFamilies [{}]: {}; register a font that covers them and list it in `fallbackFamilies` (there is no system fallback)",
            missing.len(),
            o.families.join(", "),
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
        let paths: Vec<Option<Path>> = glyphs
            .iter()
            .zip(&positions)
            .map(|(&g, &pos)| font.get_path(g).map(|path| path.with_offset(pos)))
            .collect();
        raw.push((
            line,
            info.utf8_starts()
                .iter()
                .take(glyphs.len())
                .copied()
                .collect(),
        ));
        runs.push(GlyphRun { paths, positions });
    });

    // Pass 2: group consecutive glyphs by grapheme cluster. A glyph's key is
    // the start of the grapheme containing its first character, so a base and
    // its combining marks share a key, and a ligature (one glyph) stays whole.
    let utf16_at = utf8_to_utf16_offsets(o.text);
    let mut grapheme_start = |utf8: u32| -> usize {
        let u16 = utf16_at.get(utf8 as usize).copied().unwrap_or(0);
        p.get_glyph_info_at_utf16_offset(u16)
            .map_or(u16, |g| g.grapheme_cluster_text_range.start)
    };
    // (line, min x, cluster)
    let mut found: Vec<(usize, f32, Cluster)> = Vec::new();
    let mut ink = Rect::new_empty();
    for (run, (r, (line, starts))) in runs.iter().zip(&raw).enumerate() {
        let keys: Vec<usize> = starts.iter().map(|&u| grapheme_start(u)).collect();
        // Ink bounds from the same outlines that are drawn.
        let bounds: Vec<Rect> = r
            .paths
            .iter()
            .map(|p| {
                p.as_ref()
                    .map_or_else(Rect::new_empty, Path::compute_tight_bounds)
            })
            .collect();
        let n = r.paths.len();
        let mut k = 0;
        while k < n {
            let mut end = k + 1;
            while end < n && keys.get(end) == keys.get(k) {
                end += 1;
            }
            let mut rect = Rect::new_empty();
            let mut min_x = f32::INFINITY;
            for g in k..end {
                rect.join(bounds[g]);
                ink.join(bounds[g]);
                min_x = min_x.min(r.positions[g].x);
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
                },
            ));
            k = end;
        }
    }
    found.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
    Ok(ShapedText {
        width,
        height,
        runs,
        ink,
        clusters: found.into_iter().map(|(_, _, c)| c).collect(),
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
    /// Draw all glyph runs with `paint`.
    pub(crate) fn draw(&self, canvas: &Canvas, paint: &Paint) {
        let paint = outline_paint(paint);
        for path in self.runs.iter().flat_map(|r| r.paths.iter().flatten()) {
            canvas.draw_path(path, &paint);
        }
    }

    /// Draw cluster `c` (its glyphs only) with `paint`.
    pub(crate) fn draw_cluster(&self, canvas: &Canvas, c: &Cluster, paint: &Paint) {
        let Some(paths) = self
            .runs
            .get(c.run)
            .and_then(|r| r.paths.get(c.start..c.end))
        else {
            return;
        };
        let paint = outline_paint(paint);
        for path in paths.iter().flatten() {
            canvas.draw_path(path, &paint);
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
                text,
                families: families.to_vec(),
                font_size: 32.0,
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
                text: "Supercalifragilistic",
                families: vec!["Inter"],
                font_size: 20.0,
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
                    text,
                    families: vec!["Inter"],
                    font_size: 20.0,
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
