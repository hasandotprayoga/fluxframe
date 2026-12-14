//! M2B.4 typography: missing-glyph policy, cluster animation semantics and
//! box layout, through the public renderer API.

use std::path::PathBuf;

use fluxframe_core::{compile_composition, Limits};
use fluxframe_renderer::{SetupError, SkiaCpuRenderer};
use serde_json::{json, Value};

const W: usize = 160;
const H: usize = 80;

fn assets_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../packages/schema/fixtures/valid")
        .canonicalize()
        .expect("fixture dir")
}

fn comp(layers: Value) -> String {
    json!({"version": 1, "width": W, "height": H, "fps": 10, "duration": 1, "background": "#000000",
        "assets": {
            "inter": {"type": "font", "src": "assets/Inter-Regular.ttf", "family": "Inter"},
            "hebrew": {"type": "font", "src": "assets/NotoSansHebrew-Regular.ttf", "family": "Noto Sans Hebrew"}
        },
        "layers": layers})
    .to_string()
}

fn renderer(layers: Value) -> Result<SkiaCpuRenderer, SetupError> {
    let limits = Limits::default();
    let scene =
        compile_composition(&comp(layers), &assets_dir(), &limits).expect("valid composition");
    SkiaCpuRenderer::new(scene, &limits)
}

fn frame(r: &mut SkiaCpuRenderer, i: u32) -> Vec<u8> {
    let mut buf = vec![0u8; W * H * 4];
    r.render_frame(i, &mut buf).expect("render");
    buf
}

/// Horizontal extent of lit pixels (any channel > 32).
fn lit_columns(b: &[u8]) -> Option<(usize, usize)> {
    let mut lo = None;
    let mut hi = None;
    for x in 0..W {
        let lit = (0..H).any(|y| {
            let i = (y * W + x) * 4;
            b[i..i + 3].iter().any(|&c| c > 32)
        });
        if lit {
            lo.get_or_insert(x);
            hi = Some(x);
        }
    }
    lo.zip(hi)
}

fn text(s: &str, extra: Value) -> Value {
    let mut l = json!({"id": "t", "type": "text", "text": s, "fontFamily": "Inter", "fontSize": 20,
                       "color": "#FFFFFF", "x": 10, "y": 10});
    if let (Some(o), Some(e)) = (l.as_object_mut(), extra.as_object()) {
        o.extend(e.clone());
    }
    l
}

#[test]
fn missing_glyph_is_a_setup_error_naming_the_code_point() {
    let err = renderer(json!([text("Hello שלום", json!({}))]))
        .err()
        .expect("must reject");
    let msg = err.to_string();
    assert!(msg.contains("$.layers[0].text"), "{msg}");
    assert!(msg.contains("U+05E9"), "{msg}");
    assert!(
        msg.contains("text layer \"t\""),
        "names the layer id: {msg}"
    );
    // The same text renders once the covering family is listed.
    assert!(renderer(json!([text(
        "Hello שלום",
        json!({"fallbackFamilies": ["Noto Sans Hebrew"]})
    )]))
    .is_ok());
}

#[test]
fn cluster_template_with_identity_values_matches_plain_text() {
    let plain = frame(
        &mut renderer(json!([text("office", json!({}))])).expect("r"),
        3,
    );
    let identity = json!({"stagger": 0.1, "animations": [
        {"property": "opacity", "keyframes": [{"time": 0, "value": 1}]},
        {"property": "scale", "keyframes": [{"time": 0, "value": 1}]}
    ]});
    let anim = frame(
        &mut renderer(json!([text(
            "office",
            json!({"clusterAnimation": identity})
        )]))
        .expect("r"),
        3,
    );
    assert_eq!(
        plain, anim,
        "identity cluster transforms must be pixel-identical"
    );
}

#[test]
fn stagger_reveals_clusters_left_to_right() {
    // Each cluster fades in over 0.1 s, staggered 0.1 s: at frame 3 (t = 0.3)
    // clusters 0..=2 are visible and the rest are not.
    let reveal = json!({"stagger": 0.1, "animations": [
        {"property": "opacity", "keyframes": [{"time": 0, "value": 0}, {"time": 0.1, "value": 1}]}
    ]});
    let mut r = renderer(json!([text("WWWWWW", json!({"clusterAnimation": reveal}))])).expect("r");
    let mut full = renderer(json!([text("WWWWWW", json!({}))])).expect("r");
    assert_eq!(
        lit_columns(&frame(&mut r, 0)),
        None,
        "nothing visible at t=0"
    );
    let (_, partial_hi) = lit_columns(&frame(&mut r, 3)).expect("some clusters");
    let (lo, full_hi) = lit_columns(&frame(&mut full, 0)).expect("text");
    assert!(
        partial_hi < full_hi,
        "later clusters still hidden: {partial_hi} vs {full_hi}"
    );
    let width = (full_hi - lo) as f64;
    let shown = (partial_hi - lo) as f64 / width;
    assert!(
        (0.3..0.6).contains(&shown),
        "about half of 6 clusters shown: {shown:.2}"
    );
    assert_eq!(
        frame(&mut r, 9),
        frame(&mut full, 0),
        "fully revealed at t=0.9"
    );
}

#[test]
fn align_moves_text_within_max_width_box() {
    let at = |align: &str| {
        let mut r = renderer(json!([text(
            "Hi",
            json!({"maxWidth": 140, "align": align})
        )]))
        .expect("r");
        lit_columns(&frame(&mut r, 0)).expect("text").0
    };
    let (l, c, r) = (at("left"), at("center"), at("right"));
    assert!(l < c && c < r, "left {l} < center {c} < right {r}");
    assert!(r > 120, "right-aligned text ends near x = 150");
}

/// Lit pixel bounds `[left, top, right + 1, bottom + 1]` (any channel > 0).
fn lit_box(b: &[u8]) -> Option<[f32; 4]> {
    let mut r: Option<[usize; 4]> = None;
    for y in 0..H {
        for x in 0..W {
            let i = (y * W + x) * 4;
            if b[i..i + 3].iter().any(|&c| c > 0) {
                let e = r.get_or_insert([x, y, x + 1, y + 1]);
                *e = [e[0].min(x), e[1].min(y), e[2].max(x + 1), e[3].max(y + 1)];
            }
        }
    }
    r.map(|e| e.map(|v| v as f32))
}

#[test]
fn text_metrics_match_rendered_pixels() {
    // Measurement uses the drawn shaping: the ink box (offset by the layer
    // position) matches the lit pixels within 1 px, for plain text, letter
    // spacing, synthetic italic and mixed-size runs.
    let layers = [
        text("Rumah", json!({"anchor": "top-left"})),
        text("Rumah", json!({"anchor": "top-left", "letterSpacing": 6})),
        text(
            "kenangan",
            json!({"anchor": "top-left", "fontStyle": "italic"}),
        ),
        json!({"id": "t", "type": "text", "anchor": "top-left", "x": 10, "y": 10, "fontFamily": "Inter",
               "fontSize": 14, "color": "#FFFFFF",
               "runs": [{"text": "Big ", "fontSize": 30}, {"text": "small", "letterSpacing": 2}]}),
    ];
    let mut widths = Vec::new();
    for l in layers {
        let mut r = renderer(json!([l])).expect("setup");
        let m = r.text_metrics("t").expect("text layer");
        let px = lit_box(&frame(&mut r, 0)).expect("text is drawn");
        let ink = [
            m.ink[0] + 10.0,
            m.ink[1] + 10.0,
            m.ink[2] + 10.0,
            m.ink[3] + 10.0,
        ];
        for (a, b) in ink.iter().zip(px) {
            assert!((a - b).abs() <= 1.0, "ink {ink:?} vs pixels {px:?} for {l}");
        }
        // Cluster advances tile the line.
        let line = &m.lines[0];
        let sum: f32 = m.clusters.iter().map(|c| c.width).sum();
        assert!(
            (sum - line.width).abs() < 0.5,
            "clusters {sum} vs line {}",
            line.width
        );
        widths.push(line.width);
    }
    // 5 glyphs x 6 px of spacing.
    assert!((widths[1] - widths[0] - 30.0).abs() < 0.5, "{widths:?}");
    let r = renderer(json!([text("a", json!({}))])).expect("setup");
    assert!(r.text_metrics("nope").is_none());
}

#[test]
fn run_colors_and_opacity_animate() {
    // runs[1] fades 0 -> 1 and changes color; runs[0] is static.
    let mut r = renderer(json!([{
        "id": "t", "type": "text", "anchor": "top-left", "x": 10, "y": 10, "fontFamily": "Inter",
        "fontSize": 24, "color": "#FFFFFF",
        "runs": [{"text": "AA"}, {"text": "BB", "color": "#FF0000"}],
        "animations": [
            {"property": "runs[1].opacity", "keyframes": [{"time": 0, "value": 0}, {"time": 0.9, "value": 1}]},
            {"property": "runs[1].color", "keyframes": [{"time": 0, "value": "#FF0000"}, {"time": 0.9, "value": "#00FF00"}]}
        ]
    }]))
    .expect("setup");
    let m = r.text_metrics("t").expect("text");
    let split = 10.0 + m.clusters[2].x; // first glyph of run 1
    let side = |b: &[u8], right: bool| -> [u32; 3] {
        let mut s = [0u32; 3];
        for y in 0..H {
            for x in 0..W {
                let x_f = x as f32;
                let inside = if right {
                    x_f >= split + 1.0
                } else {
                    x_f < split - 1.0
                };
                if inside {
                    let i = (y * W + x) * 4;
                    for c in 0..3 {
                        s[c] += u32::from(b[i + c]);
                    }
                }
            }
        }
        s
    };
    let f0 = frame(&mut r, 0);
    let f9 = frame(&mut r, 9);
    assert_eq!(side(&f0, true), [0, 0, 0], "run 1 invisible at t = 0");
    assert_eq!(side(&f0, false), side(&f9, false), "run 0 is static");
    let late = side(&f9, true);
    assert!(
        late[1] > 0 && late[0] == 0,
        "run 1 green at the end: {late:?}"
    );
}

/// A color emoji font on this machine (not redistributable, so not in the
/// repo): Apple Color Emoji (sbix) on macOS, Noto Color Emoji (CBDT) on
/// Linux when installed.
fn system_color_font() -> Option<PathBuf> {
    [
        "/System/Library/Fonts/Apple Color Emoji.ttc",
        "/usr/share/fonts/truetype/noto/NotoColorEmoji.ttf",
        "/usr/share/fonts/noto/NotoColorEmoji.ttf",
        "/usr/share/fonts/google-noto-emoji/NotoColorEmoji.ttf",
    ]
    .iter()
    .map(PathBuf::from)
    .find(|p| p.is_file())
}

#[test]
fn color_emoji_from_a_registered_font_draws_in_color() {
    let Some(src) = system_color_font() else {
        eprintln!("SKIPPED: no color emoji font installed");
        return;
    };
    let dir = std::env::temp_dir().join(format!("ff-emoji-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    std::fs::copy(&src, dir.join("emoji.font")).expect("copy font");
    std::fs::copy(
        assets_dir().join("assets/Inter-Regular.ttf"),
        dir.join("Inter.ttf"),
    )
    .expect("copy");
    let comp = |text: &str| {
        json!({"version": 1, "width": W, "height": H, "fps": 10, "duration": 1, "background": "#000000",
            "assets": {"inter": {"type": "font", "src": "Inter.ttf", "family": "Inter"},
                       "emoji": {"type": "font", "src": "emoji.font", "family": "Emoji"}},
            "layers": [{"id": "t", "type": "text", "text": text, "fontFamily": "Inter", "fallbackFamilies": ["Emoji"],
                        "fontSize": 32, "color": "#FFFFFF", "anchor": "top-left", "x": 10, "y": 10}]})
        .to_string()
    };
    // Apple Color Emoji is ~180 MB: above the default 64 MiB asset limit.
    let limits = Limits {
        max_asset_file_bytes: 512 * 1024 * 1024,
        max_decoded_asset_bytes: 1024 * 1024 * 1024,
        ..Limits::default()
    };
    let canonical = dir.canonicalize().expect("dir");
    let mut r = SkiaCpuRenderer::new(
        compile_composition(&comp("A🏡"), &canonical, &limits).expect("valid"),
        &limits,
    )
    .expect("setup");
    let f = frame(&mut r, 0);
    let m = r.text_metrics("t").expect("metrics");
    assert_eq!(m.clusters.len(), 2, "{:?}", m.clusters);
    let house = &m.clusters[1];
    assert!(house.width > 20.0, "emoji advance {}", house.width);
    // Saturated pixels exist only right of the "A" (white text is gray).
    let x0 = (10.0 + house.x) as usize;
    let colorful = |lo: usize, hi: usize| {
        (0..H)
            .flat_map(|y| (lo..hi.min(W)).map(move |x| (x, y)))
            .filter(|&(x, y)| {
                let i = (y * W + x) * 4;
                let (mx, mn) = (f[i..i + 3].iter().max(), f[i..i + 3].iter().min());
                mx.zip(mn).is_some_and(|(a, b)| a - b > 60)
            })
            .count()
    };
    assert_eq!(colorful(0, x0), 0, "outline text stays white");
    assert!(colorful(x0, W) > 50, "the emoji is drawn in color");
    // The ink box covers the emoji pixels.
    assert!(
        m.ink[2] + 10.0 >= x0 as f32 + house.width * 0.6,
        "{:?}",
        m.ink
    );
    if let Ok(out) = std::env::var("FF_DEBUG_PNG") {
        let png = fluxframe_renderer::encode_png(r.scene().size, &f).expect("png");
        std::fs::write(out, png).expect("write");
    }
    // Layer opacity applies to color glyphs (paint alpha).
    let mut half: Value = serde_json::from_str(&comp("A🏡")).expect("json");
    half["layers"][0]["opacity"] = json!(0.5);
    let mut r2 = SkiaCpuRenderer::new(
        compile_composition(&half.to_string(), &canonical, &limits).expect("valid"),
        &limits,
    )
    .expect("setup");
    let f2 = frame(&mut r2, 0);
    let sum = |b: &[u8]| -> u64 {
        (0..H)
            .flat_map(|y| (x0..W).map(move |x| (y * W + x) * 4))
            .map(|i| u64::from(b[i]) + u64::from(b[i + 1]) + u64::from(b[i + 2]))
            .sum()
    };
    let ratio = sum(&f2) as f64 / sum(&f) as f64;
    assert!((ratio - 0.5).abs() < 0.05, "half opacity: {ratio}");
    let _ = std::fs::remove_dir_all(&dir);
}
