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
