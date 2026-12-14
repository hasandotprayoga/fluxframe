//! Negative scale mirrors only when authored; eased overshoot stays clamped.

use fluxframe_core::{compile_composition, Limits};
use serde_json::json;

fn state(layer: serde_json::Value, t: f64) -> (f64, f64) {
    let v = json!({"version": 1, "width": 100, "height": 100, "fps": 30, "duration": 1,
                   "background": "#000000", "layers": [layer]});
    let s = compile_composition(&v.to_string(), &std::env::temp_dir(), &Limits::default())
        .expect("valid");
    let st = s.nodes[0].state_at(t);
    (st.scale_x, st.scale_y)
}

#[test]
fn static_negative_scale_mirrors() {
    let (sx, sy) = state(
        json!({"id": "r", "type": "rect", "width": 10, "height": 10, "color": "#FFFFFF",
                                "scale": 2, "scaleX": -1}),
        0.0,
    );
    assert_eq!((sx, sy), (-2.0, 2.0));
}

#[test]
fn overshoot_below_zero_is_clamped_unless_authored() {
    // Back-style bezier from 1 to 0.1 dips below 0 near the end.
    let ease = json!({"type": "cubicBezier", "x1": 0.5, "y1": -2, "x2": 0.5, "y2": 3});
    let track = |to: f64| {
        json!({"id": "r", "type": "rect", "width": 10, "height": 10, "color": "#FFFFFF",
        "animations": [{"property": "scaleY", "keyframes": [{"time": 0, "value": 1, "easing": ease}, {"time": 1, "value": to}]}]})
    };
    let min_over = |to: f64| {
        (0..=100)
            .map(|i| state(track(to), f64::from(i) / 100.0).1)
            .fold(f64::INFINITY, f64::min)
    };
    assert_eq!(min_over(0.1), 0.0, "positive keyframes: clamped at 0");
    assert!(min_over(-0.1) < -0.1, "authored negative: overshoot kept");
}
