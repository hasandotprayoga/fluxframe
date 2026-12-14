//! P2.3 motion blur: static layers are unchanged, moving layers keep their
//! ink and spread it along the motion by speed x shutter, and frames are
//! independent of render order.

use fluxframe_core::{compile_composition, CompiledScene, Limits};
use fluxframe_renderer::SkiaCpuRenderer;
use serde_json::{json, Value};

const W: usize = 200;
const H: usize = 40;

fn scene(layer: Value) -> CompiledScene {
    let v = json!({"version": 1, "width": W, "height": H, "fps": 10, "duration": 1,
                   "background": "#000000", "layers": [layer]});
    compile_composition(&v.to_string(), &std::env::temp_dir(), &Limits::default()).expect("valid")
}

fn render(s: &CompiledScene, frame: u32) -> Vec<u8> {
    let mut r = SkiaCpuRenderer::new(s.clone(), &Limits::default()).expect("renderer");
    let mut buf = vec![0u8; s.size.rgba_byte_len()];
    r.render_frame(frame, &mut buf).expect("render");
    buf
}

/// White 20x20 square moving right at `speed` px/s (x = 10 at t = 0).
fn mover(speed: f64, blur: Option<Value>) -> Value {
    let mut l = json!({"id": "m", "type": "rect", "y": 10, "width": 20, "height": 20, "color": "#FFFFFF",
        "animations": [{"property": "x", "keyframes": [{"time": 0, "value": 10}, {"time": 1, "value": 10.0 + speed}]}]});
    if let Some(b) = blur {
        l["motionBlur"] = b;
    }
    l
}

/// Sum of red over the frame (white on black: red = coverage).
fn ink(px: &[u8]) -> f64 {
    px.chunks_exact(4).map(|p| f64::from(p[0])).sum()
}

/// Columns of row `y` with any ink.
fn ink_span(px: &[u8], y: usize) -> (usize, usize) {
    let row = &px[y * W * 4..(y + 1) * W * 4];
    let lit: Vec<usize> = (0..W).filter(|&x| row[x * 4] > 0).collect();
    (lit[0], lit[lit.len() - 1])
}

#[test]
fn static_layer_with_motion_blur_is_unchanged() {
    let still = |blur: bool| {
        let mut l = json!({"id": "s", "type": "ellipse", "x": 30.5, "y": 5, "width": 30, "height": 30, "color": "#FFFFFF"});
        if blur {
            l["motionBlur"] = json!({"samples": 16, "shutter": 1});
        }
        scene(l)
    };
    assert_eq!(render(&still(true), 4), render(&still(false), 4));
}

#[test]
fn moving_layer_keeps_ink_and_streaks_by_speed_times_shutter() {
    // 600 px/s at 10 fps with shutter 1 frame: 60 px of travel per exposure.
    let sharp = render(&scene(mover(600.0, None)), 2);
    let blurred = render(
        &scene(mover(600.0, Some(json!({"samples": 32, "shutter": 1})))),
        2,
    );
    let (a, b) = (ink(&sharp), ink(&blurred));
    assert!((a - b).abs() / a < 0.01, "ink not conserved: {a} vs {b}");
    let (s0, s1) = ink_span(&sharp, 20);
    let (b0, b1) = ink_span(&blurred, 20);
    assert_eq!(s1 - s0 + 1, 20);
    // Samples span 31/32 of the 60 px exposure (slot centers): ~78 px wide.
    let width = b1 - b0 + 1;
    assert!((76..=81).contains(&width), "streak width {width}");
    // Centered window: the streak is centered on the sharp position.
    let (sc, bc) = ((s0 + s1) as f64 / 2.0, (b0 + b1) as f64 / 2.0);
    assert!((sc - bc).abs() <= 1.0, "centers {sc} vs {bc}");
    // A 0 shutter is no motion blur at all.
    let zero = render(&scene(mover(600.0, Some(json!({"shutter": 0})))), 2);
    assert_eq!(zero, sharp);
}

#[test]
fn motion_blur_frames_are_order_independent() {
    let s = scene(mover(300.0, Some(json!({"samples": 8}))));
    let mut r = SkiaCpuRenderer::new(s.clone(), &Limits::default()).expect("renderer");
    let mut fwd = Vec::new();
    for f in 0..s.frame_count {
        let mut buf = vec![0u8; s.size.rgba_byte_len()];
        r.render_frame(f, &mut buf).expect("render");
        fwd.push(buf);
    }
    for f in (0..s.frame_count).rev() {
        assert_eq!(render(&s, f), fwd[f as usize], "frame {f}");
    }
}
