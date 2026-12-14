//! M2B.3 compositing: blend formulas, documented order
//! (clip → effects → mask → opacity → blend) and the offscreen budget.

use fluxframe_core::{compile_composition, Limits};
use fluxframe_renderer::{RenderError, SkiaCpuRenderer};
use serde_json::{json, Value};

const W: usize = 100;

fn render_with(
    bg: &str,
    layers: Value,
    frame: u32,
    limits: &Limits,
) -> Result<(Vec<u8>, u64), RenderError> {
    let v = json!({"version": 1, "width": W, "height": W, "fps": 10, "duration": 1,
                   "background": bg, "layers": layers});
    let dir = std::env::temp_dir();
    let scene = compile_composition(&v.to_string(), &dir, limits).expect("valid composition");
    let mut r = SkiaCpuRenderer::new(scene, limits).expect("renderer");
    let mut buf = vec![0u8; W * W * 4];
    r.render_frame(frame, &mut buf)?;
    Ok((buf, r.last_offscreen_peak()))
}

fn render(bg: &str, layers: Value) -> Vec<u8> {
    render_with(bg, layers, 0, &Limits::default())
        .expect("render")
        .0
}

fn px(b: &[u8], x: usize, y: usize) -> [u8; 4] {
    let i = (y * W + x) * 4;
    [b[i], b[i + 1], b[i + 2], b[i + 3]]
}

fn assert_close(got: [u8; 4], want: [f64; 3], tol: f64, what: &str) {
    for c in 0..3 {
        let w = want[c] * 255.0;
        assert!(
            (f64::from(got[c]) - w).abs() <= tol,
            "{what}: channel {c} got {} want {w:.1} ({got:?})",
            got[c]
        );
    }
}

fn rgb(hex: u32) -> [f64; 3] {
    [
        f64::from((hex >> 16) & 0xFF) / 255.0,
        f64::from((hex >> 8) & 0xFF) / 255.0,
        f64::from(hex & 0xFF) / 255.0,
    ]
}

const BG: u32 = 0x336699;
const SRC: u32 = 0xCC8844;

/// Separable blend of opaque `s` with layer alpha `a` over opaque `d`.
fn blend(mode: &str, s: [f64; 3], d: [f64; 3], a: f64) -> [f64; 3] {
    let mut out = [0.0; 3];
    for c in 0..3 {
        let (s, d) = (s[c], d[c]);
        out[c] = match mode {
            "normal" => d + (s - d) * a,
            "multiply" => d * (1.0 - a) + a * s * d,
            "screen" => d * (1.0 - a) + a * (s + d - s * d),
            "add" => (d + s * a).min(1.0),
            _ => unreachable!(),
        };
    }
    out
}

#[test]
fn blend_modes_match_formulas() {
    for opacity in [1.0, 0.5] {
        let layers: Vec<Value> = ["normal", "multiply", "screen", "add"]
            .iter()
            .enumerate()
            .map(|(i, m)| {
                json!({"id": m, "type": "rect", "x": i * 25, "y": 0, "width": 25, "height": 100,
                       "color": "#CC8844", "opacity": opacity, "blendMode": m})
            })
            .collect();
        let b = render("#336699", Value::Array(layers));
        for (i, m) in ["normal", "multiply", "screen", "add"].iter().enumerate() {
            let want = blend(m, rgb(SRC), rgb(BG), opacity);
            assert_close(
                px(&b, i * 25 + 12, 50),
                want,
                1.5,
                &format!("{m} @ {opacity}"),
            );
        }
    }
}

#[test]
fn group_blend_applies_to_isolated_result() {
    // Children composite normally inside the group; the group result is then multiplied.
    let b = render(
        "#336699",
        json!([
            {"id": "g", "type": "group", "blendMode": "multiply", "children": [
                {"id": "a", "type": "rect", "x": 0, "y": 0, "width": 60, "height": 100, "color": "#FFFFFF"},
                {"id": "b", "type": "rect", "x": 40, "y": 0, "width": 60, "height": 100, "color": "#CC8844", "opacity": 0.5}
            ]}
        ]),
    );
    let white = [1.0, 1.0, 1.0];
    assert_close(
        px(&b, 20, 50),
        blend("multiply", white, rgb(BG), 1.0),
        1.5,
        "white only",
    );
    let inner = blend("normal", rgb(SRC), white, 0.5); // b over a, inside the group
    assert_close(
        px(&b, 50, 50),
        blend("multiply", inner, rgb(BG), 1.0),
        1.5,
        "overlap",
    );
    // b alone over transparent group pixels: half-transparent layer multiplied into bg.
    assert_close(
        px(&b, 80, 50),
        blend("multiply", rgb(SRC), rgb(BG), 0.5),
        1.5,
        "b only",
    );
}

fn white_rect(x: i32, w: i32) -> Value {
    json!({"id": format!("r{x}"), "type": "rect", "x": x, "y": 20, "width": w, "height": 60, "color": "#FFFFFF"})
}

#[test]
fn clip_is_applied_before_effects() {
    let clip = json!({"d": "M30 0 H70 V100 H30 Z"});
    let sharp = render(
        "#000000",
        json!([{"id": "g", "type": "group", "clipPath": clip, "children": [white_rect(0, 100)]}]),
    );
    assert_eq!(
        px(&sharp, 28, 50),
        [0, 0, 0, 255],
        "clipped without effects"
    );
    assert_eq!(px(&sharp, 31, 50), [255, 255, 255, 255]);
    let blurred = render(
        "#000000",
        json!([{"id": "g", "type": "group", "clipPath": clip,
        "effects": [{"type": "blur", "sigma": 4}], "children": [white_rect(0, 100)]}]),
    );
    // Blur spreads the clipped edge outward: the clip shaped the blur input, not its output.
    let outside = px(&blurred, 27, 50)[0];
    assert!(
        outside > 20 && outside < 200,
        "blur must extend past the clip: {outside}"
    );
    assert_eq!(px(&blurred, 50, 50), [255, 255, 255, 255]);
}

#[test]
fn mask_is_applied_after_effects() {
    let b = render(
        "#000000",
        json!([{"id": "g", "type": "group",
        "effects": [{"type": "blur", "sigma": 4}],
        "mask": {"d": "M0 0 H50 V100 H0 Z"},
        "children": [white_rect(30, 40)]}]),
    );
    // Outside the mask nothing survives, including blurred content.
    for x in 52..100 {
        assert_eq!(px(&b, x, 50), [0, 0, 0, 255], "x={x} must be masked out");
    }
    // Inside the mask the blur halo left of the content is visible.
    let halo = px(&b, 27, 50)[0];
    assert!(halo > 20 && halo < 200, "blur halo inside mask: {halo}");
    assert_eq!(px(&b, 40, 50), [255, 255, 255, 255]);
}

#[test]
fn mask_opacity_scales_alpha_then_group_opacity() {
    let b = render(
        "#000000",
        json!([{"id": "g", "type": "group", "opacity": 0.5,
        "mask": {"d": "M0 0 H100 V100 H0 Z", "opacity": 0.5},
        "children": [white_rect(0, 100)]}]),
    );
    // 1.0 * mask 0.5 * opacity 0.5 = 0.25 white over black.
    assert_close(px(&b, 50, 50), [0.25, 0.25, 0.25], 1.5, "mask x opacity");
}

#[test]
fn shadow_then_opacity_on_isolated_node() {
    let rect = |opacity: f64| {
        json!([{"id": "r", "type": "rect", "x": 20, "y": 20, "width": 40, "height": 40,
        "color": "#FFFFFF", "opacity": opacity,
        "effects": [{"type": "shadow", "dx": 10, "dy": 10, "sigma": 0, "color": "#000000"}]}])
    };
    let gray = 128.0 / 255.0;
    let b = render("#808080", rect(1.0));
    assert_close(px(&b, 65, 65), [0.0; 3], 1.0, "shadow region");
    assert_close(px(&b, 50, 50), [1.0; 3], 1.0, "content over shadow");
    let h = render("#808080", rect(0.5));
    // Opacity applies to (content over shadow) as one layer: the shadow never shows through content.
    assert_close(
        px(&h, 50, 50),
        [gray + (1.0 - gray) * 0.5; 3],
        1.5,
        "content @0.5",
    );
    assert_close(px(&h, 65, 65), [gray * 0.5; 3], 1.5, "shadow @0.5");
}

#[test]
fn effects_apply_in_list_order() {
    // shadow → blur blurs the shadow too; blur → shadow casts a sharp-offset shadow of the blurred shape.
    let mk = |effects: Value| {
        json!([{"id": "r", "type": "rect", "x": 20, "y": 20, "width": 30, "height": 30,
        "color": "#FFFFFF", "effects": effects}])
    };
    let a = render(
        "#808080",
        mk(
            json!([{"type": "shadow", "dx": 30, "dy": 0, "sigma": 0, "color": "#000000"},
                                        {"type": "blur", "sigma": 3}]),
        ),
    );
    let b = render(
        "#808080",
        mk(json!([{"type": "blur", "sigma": 3},
                                        {"type": "shadow", "dx": 30, "dy": 0, "sigma": 0, "color": "#000000"}])),
    );
    assert_ne!(a, b, "effect order must matter");
    // In `b` the shadow's interior is fully dark (shadow added after blur, from an opaque core).
    assert_close(px(&b, 65, 35), [0.0; 3], 1.0, "shadow core in b");
}

#[test]
fn blur_sigma_is_animatable() {
    let layers = json!([{"id": "r", "type": "rect", "x": 30, "y": 30, "width": 40, "height": 40, "color": "#FFFFFF",
        "effects": [{"type": "blur"}],
        "animations": [{"property": "effects[0].sigma", "keyframes": [{"time": 0, "value": 0}, {"time": 0.5, "value": 6}]}]}]);
    let l = Limits::default();
    let f0 = render_with("#000000", layers.clone(), 0, &l).expect("f0").0;
    let f9 = render_with("#000000", layers, 9, &l).expect("f9").0;
    assert_eq!(px(&f0, 28, 50), [0, 0, 0, 255], "sigma 0 = no blur");
    assert!(px(&f9, 28, 50)[0] > 20, "sigma 6 spreads");
}

fn nested(depth: usize) -> Value {
    let mut node = white_rect(0, 100);
    for d in 0..depth {
        node = json!({"id": format!("g{d}"), "type": "group", "opacity": 0.9, "children": [node]});
    }
    json!([node])
}

#[test]
fn offscreen_budget_is_enforced_before_allocation() {
    // Layers are bounded by their content (M3): the 100x60 rect at y=20 plus a
    // 2 px antialiasing margin, clipped to the 100x100 frame = 100x64.
    let layer = (100 * 64 * 4) as u64;
    let limits = Limits {
        max_offscreen_bytes: 2 * layer,
        ..Limits::default()
    };
    let (_, peak) = render_with("#000000", nested(2), 0, &limits).expect("two layers fit");
    assert_eq!(peak, 2 * layer);
    match render_with("#000000", nested(3), 0, &limits) {
        Err(RenderError::OffscreenBudget { needed, budget }) => {
            assert_eq!((needed, budget), (3 * layer, 2 * layer));
        }
        other => panic!("expected budget error, got {:?}", other.map(|(_, p)| p)),
    }
    // Siblings reuse budget: only live (nested) layers count.
    let siblings = json!([
        {"id": "a", "type": "group", "opacity": 0.5, "children": [white_rect(0, 10)]},
        {"id": "b", "type": "group", "opacity": 0.5, "children": [white_rect(20, 10)]},
        {"id": "c", "type": "group", "opacity": 0.5, "children": [white_rect(40, 10)]}
    ]);
    let (_, peak) = render_with("#000000", siblings, 0, &limits).expect("siblings fit");
    // Each sibling layer is its own 10x60 rect + 2 px margin: 14x64 (the
    // first is clipped to 12x64 at the frame edge); the peak is one layer.
    assert_eq!(peak, (14 * 64 * 4) as u64);
    // Effect padding is charged (sigma 4 → 12 px each side) around the bounded
    // content (10x10 + margin, clipped = 12x12), times 3 surfaces for filter evaluation.
    let blurred = json!([{"id": "r", "type": "rect", "width": 10, "height": 10, "color": "#FFFFFF",
        "effects": [{"type": "blur", "sigma": 4}]}]);
    let (_, peak) = render_with("#000000", blurred, 0, &Limits::default()).expect("blur");
    // Effect nodes render through a device-space offscreen (M3 raster cache
    // path): content + padding clipped to the frame = 24x24, live while the
    // filter layer inside it is charged.
    assert_eq!(peak, (24 * 24 * 4 + 3 * (12 + 24) * (12 + 24) * 4) as u64);
}

#[test]
fn bounded_layers_never_cut_content() {
    // A sharp miter spike (miterLimit 10), a thick square-capped stroke and a
    // rotated child: drawing them inside an isolated group (bounded layer,
    // blend `screen` over black = identity for this content) must match
    // drawing them directly, including the spike tip and the stroke caps.
    let shapes = json!([
        {"id": "spike", "type": "path", "d": "M20 60 L50 64 L20 68", "x": 0, "y": 0,
         "stroke": {"color": "#FFFFFF", "width": 6, "join": "miter", "miterLimit": 10}},
        {"id": "cap", "type": "path", "d": "M70 20 L90 20", "stroke": {"color": "#FF0000", "width": 10, "cap": "square"}},
        {"id": "rot", "type": "rect", "x": 85, "y": 88, "width": 20, "height": 8, "anchor": "center", "rotation": 50, "color": "#00FF00"}
    ]);
    let direct = render("#000000", shapes.clone());
    // One group per shape, so each layer is bounded by that shape alone.
    let groups: Vec<Value> = shapes
        .as_array()
        .expect("array")
        .iter()
        .enumerate()
        .map(|(i, c)| json!({"id": format!("g{i}"), "type": "group", "blendMode": "screen", "children": [c]}))
        .collect();
    let grouped = render("#000000", Value::Array(groups));
    let diff = direct
        .iter()
        .zip(&grouped)
        .filter(|(a, b)| a.abs_diff(**b) > 1)
        .count();
    assert_eq!(
        diff, 0,
        "bounded layer changed {diff} channels by more than 1"
    );
    // The spike tip reaches far right of the path's points (x=50): still drawn.
    // Miter ratio 1/sin(7.6°) ≈ 7.6 → tip ≈ 22 px right of the vertex at x=50.
    assert!(
        px(&grouped, 62, 64) == [255, 255, 255, 255],
        "miter tip present: {:?}",
        px(&grouped, 62, 64)
    );
}
