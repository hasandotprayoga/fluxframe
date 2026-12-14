//! `blurQuality` (ADR 0017): "exact" is the default reference; "fast" leaves
//! small sigmas untouched and approximates large ones closely, keeping the
//! blurred ink and the sharp content of shadowed layers.

use fluxframe_core::{compile_composition, BlurQuality, CompiledScene, Limits};
use fluxframe_renderer::SkiaCpuRenderer;
use serde_json::{json, Value};

const W: usize = 240;
const H: usize = 160;

fn scene(layers: Value, quality: Option<&str>) -> CompiledScene {
    let mut v = json!({"version": 1, "width": W, "height": H, "fps": 10, "duration": 1,
                       "background": "#000000", "layers": layers});
    if let Some(q) = quality {
        v["blurQuality"] = json!(q);
    }
    compile_composition(&v.to_string(), &std::env::temp_dir(), &Limits::default()).expect("valid")
}

fn render(s: &CompiledScene) -> Vec<u8> {
    let mut r = SkiaCpuRenderer::new(s.clone(), &Limits::default()).expect("renderer");
    let mut buf = vec![0u8; s.size.rgba_byte_len()];
    r.render_frame(0, &mut buf).expect("render");
    buf
}

fn blurred(sigma: f64) -> Value {
    json!([{"id": "b", "type": "ellipse", "x": 120, "y": 80, "width": 70, "height": 70, "anchor": "center",
            "color": "#FFFFFF", "effects": [{"type": "blur", "sigma": sigma}]}])
}

fn ink(px: &[u8]) -> f64 {
    px.chunks_exact(4).map(|p| f64::from(p[0])).sum()
}

/// (max channel delta, PSNR in dB) over RGB.
fn compare(a: &[u8], b: &[u8]) -> (u8, f64) {
    let (mut max, mut se, mut n) = (0u8, 0.0, 0.0);
    for (pa, pb) in a.chunks_exact(4).zip(b.chunks_exact(4)) {
        for c in 0..3 {
            let d = pa[c].abs_diff(pb[c]);
            max = max.max(d);
            se += f64::from(d) * f64::from(d);
            n += 1.0;
        }
    }
    let mse = se / n;
    let psnr = if mse == 0.0 {
        f64::INFINITY
    } else {
        10.0 * (255.0f64 * 255.0 / mse).log10()
    };
    (max, psnr)
}

#[test]
fn default_is_exact() {
    assert_eq!(scene(blurred(12.0), None).blur_quality, BlurQuality::Exact);
    assert_eq!(
        render(&scene(blurred(12.0), None)),
        render(&scene(blurred(12.0), Some("exact")))
    );
}

#[test]
fn factor_thresholds() {
    assert_eq!(BlurQuality::Exact.factor(50.0), None);
    assert_eq!(BlurQuality::Fast.factor(9.99), None);
    assert_eq!(BlurQuality::Fast.factor(10.0), Some(2.0));
    assert_eq!(BlurQuality::Fast.factor(23.9), Some(2.0));
    assert_eq!(BlurQuality::Fast.factor(24.0), Some(4.0));
}

#[test]
fn small_sigma_is_identical_in_fast_mode() {
    let exact = render(&scene(blurred(9.0), Some("exact")));
    let fast = render(&scene(blurred(9.0), Some("fast")));
    assert_eq!(exact, fast);
}

#[test]
fn large_sigma_is_close_and_keeps_ink() {
    // Worst case: a hard white disc on black. Measured: >= 46 dB, delta <= 6.
    for sigma in [10.0, 16.0, 24.0, 50.0] {
        let exact = render(&scene(blurred(sigma), Some("exact")));
        let fast = render(&scene(blurred(sigma), Some("fast")));
        assert_ne!(exact, fast, "sigma {sigma}: fast mode must actually differ");
        let (max, psnr) = compare(&exact, &fast);
        assert!(psnr > 44.0, "sigma {sigma}: PSNR {psnr:.1} dB");
        assert!(max <= 8, "sigma {sigma}: max delta {max}");
        let (ie, i_f) = (ink(&exact), ink(&fast));
        assert!(
            (ie - i_f).abs() / ie < 0.02,
            "sigma {sigma}: ink {ie} vs {i_f}"
        );
    }
}

#[test]
fn fast_shadow_keeps_the_layer_sharp() {
    let layers = json!([{"id": "c", "type": "rect", "x": 60, "y": 40, "width": 100, "height": 60,
        "color": "#38BDF8", "effects": [{"type": "shadow", "dx": 6, "dy": 10, "sigma": 14, "color": "#FF0000"}]}]);
    let exact = render(&scene(layers.clone(), Some("exact")));
    let fast = render(&scene(layers, Some("fast")));
    // Inside the rect (1 px in from its edges) the content covers the shadow.
    for y in 41..99 {
        for x in 61..159 {
            let i = (y * W + x) * 4;
            assert_eq!(exact[i..i + 4], fast[i..i + 4], "pixel ({x}, {y})");
        }
    }
    let (_, psnr) = compare(&exact, &fast);
    assert!(psnr > 44.0, "PSNR {psnr:.1} dB");
}
