//! Pixel tests for M2B.1 vector features.

use std::{
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
};

static SEQ: AtomicUsize = AtomicUsize::new(0);

use fluxframe_core::{compile_composition, Limits};
use fluxframe_renderer::SkiaCpuRenderer;
use serde_json::{json, Value};

const BG: [u8; 4] = [0, 0, 0, 255];

fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!(
        "fluxframe-vector-{name}-{}-{}",
        std::process::id(),
        SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).expect("mkdir");
    d.canonicalize().expect("canon")
}

fn render_in(dir: &Path, layers: Value, assets: Value, frame: u32) -> Vec<u8> {
    let v = json!({"version": 1, "width": 200, "height": 100, "fps": 10, "duration": 1,
                   "background": "#000000", "assets": assets, "layers": layers});
    let scene = compile_composition(&v.to_string(), dir, &Limits::default()).expect("valid");
    let mut r = SkiaCpuRenderer::new(scene, &Limits::default()).expect("renderer");
    let mut buf = vec![0u8; 200 * 100 * 4];
    r.render_frame(frame, &mut buf).expect("render");
    buf
}

fn render(layers: Value) -> Vec<u8> {
    render_in(&tmp("plain"), layers, json!({}), 0)
}

fn px(b: &[u8], x: usize, y: usize) -> [u8; 4] {
    let i = (y * 200 + x) * 4;
    [b[i], b[i + 1], b[i + 2], b[i + 3]]
}

fn close(a: [u8; 4], b: [u8; 4], tol: u8) -> bool {
    a.iter().zip(b).all(|(x, y)| x.abs_diff(y) <= tol)
}

const RED: [u8; 4] = [255, 0, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];
const WHITE: [u8; 4] = [255, 255, 255, 255];

#[test]
fn ellipse_and_corner_radius() {
    let b = render(json!([
        {"id": "e", "type": "ellipse", "x": 0, "y": 0, "width": 100, "height": 60, "color": "#FF0000"},
        {"id": "r", "type": "rect", "x": 100, "y": 0, "width": 100, "height": 100, "cornerRadius": 50, "color": "#0000FF"}
    ]));
    assert_eq!(px(&b, 50, 30), RED);
    assert_eq!(px(&b, 2, 2), BG, "ellipse corner is outside");
    assert_eq!(px(&b, 50, 2), RED, "top of ellipse near center line");
    assert_eq!(px(&b, 150, 50), BLUE);
    assert_eq!(px(&b, 102, 2), BG, "rounded corner is cut");
    // Radius is clamped to half the shorter side: 1000 renders like 50.
    let c = render(json!([
        {"id": "r", "type": "rect", "x": 100, "y": 0, "width": 100, "height": 100, "cornerRadius": 1000, "color": "#0000FF"}
    ]));
    let d = render(json!([
        {"id": "r", "type": "rect", "x": 100, "y": 0, "width": 100, "height": 100, "cornerRadius": 50, "color": "#0000FF"}
    ]));
    assert!(c == d);
}

#[test]
fn fill_rules() {
    // Outer and inner squares with the same winding direction.
    let d = "M10 10 H90 V90 H10 Z M30 30 H70 V70 H30 Z";
    let b = render(json!([
        {"id": "nz", "type": "path", "d": d, "color": "#FF0000"},
        {"id": "eo", "type": "path", "x": 100, "d": d, "fillRule": "evenodd", "color": "#FF0000"}
    ]));
    assert_eq!(px(&b, 50, 50), RED, "nonzero fills the inner square");
    assert_eq!(px(&b, 20, 50), RED);
    assert_eq!(px(&b, 150, 50), BG, "evenodd leaves a hole");
    assert_eq!(px(&b, 120, 50), RED);
}

#[test]
fn linear_and_radial_gradients() {
    let b = render(json!([
        {"id": "lin", "type": "rect", "x": 0, "y": 0, "width": 200, "height": 20,
         "fill": {"type": "linear", "from": [0, 0], "to": [200, 0],
                  "stops": [{"offset": 0, "color": "#000000"}, {"offset": 1, "color": "#FFFFFF"}]}},
        {"id": "hard", "type": "rect", "x": 0, "y": 20, "width": 200, "height": 20,
         "fill": {"type": "linear", "from": [0, 0], "to": [200, 0], "stops": [
            {"offset": 0, "color": "#FF0000"}, {"offset": 0.5, "color": "#FF0000"},
            {"offset": 0.5, "color": "#0000FF"}, {"offset": 1, "color": "#0000FF"}]}},
        {"id": "rad", "type": "rect", "x": 0, "y": 40, "width": 200, "height": 60,
         "fill": {"type": "radial", "center": [100, 30], "radius": 25,
                  "stops": [{"offset": 0, "color": "#FFFFFF"}, {"offset": 1, "color": "#0000FF"}]}}
    ]));
    let l = |x| px(&b, x, 10)[0];
    assert!(l(0) <= 2, "{}", l(0));
    assert!(l(199) >= 253, "{}", l(199));
    assert!(
        (126..=130).contains(&l(100)),
        "unpremul sRGB midpoint {}",
        l(100)
    );
    assert!((1..200).all(|x| l(x) >= l(x - 1)), "monotonic");
    // Hard stop at 0.5 (equal offsets are allowed).
    assert_eq!(px(&b, 98, 30), RED);
    assert_eq!(px(&b, 102, 30), BLUE);
    // Radial: pixel center (100.5, 70.5) is ~0.7px from the center (t≈0.03); beyond radius clamps.
    assert!(close(px(&b, 100, 70), WHITE, 10), "{:?}", px(&b, 100, 70));
    let mid = px(&b, 112, 70); // ~12.5px out → t≈0.5
    assert!((120..=136).contains(&mid[0]) && mid[2] == 255, "{mid:?}");
    assert_eq!(px(&b, 10, 95), BLUE);
}

#[test]
fn strokes_and_stroke_width_animation() {
    let b = render(json!([
        {"id": "s", "type": "rect", "x": 20, "y": 20, "width": 60, "height": 60,
         "stroke": {"color": "#FFFFFF", "width": 10}},
        {"id": "zero", "type": "rect", "x": 120, "y": 20, "width": 60, "height": 60,
         "stroke": {"color": "#FFFFFF", "width": 0}}
    ]));
    assert_eq!(px(&b, 16, 50), WHITE, "outer half of a centered stroke");
    assert_eq!(px(&b, 23, 50), WHITE, "inner half");
    assert_eq!(px(&b, 14, 50), BG);
    assert_eq!(px(&b, 50, 50), BG, "no implicit fill");
    assert!(
        (100..200).all(|x| (0..100).all(|y| px(&b, x, y) == BG)),
        "width 0 draws nothing (no hairline)"
    );

    let dir = tmp("stroke-anim");
    let layers = json!([{"id": "s", "type": "rect", "x": 20, "y": 20, "width": 60, "height": 60,
        "stroke": {"color": "#FFFFFF"},
        "animations": [{"property": "strokeWidth", "keyframes": [{"time": 0, "value": 2}, {"time": 0.5, "value": 20}]}]}]);
    let f0 = render_in(&dir, layers.clone(), json!({}), 0);
    let f5 = render_in(&dir, layers, json!({}), 5);
    assert_eq!(px(&f0, 12, 50), BG);
    assert_eq!(px(&f5, 12, 50), WHITE, "width 20 at t=0.5 reaches x=10");
}

#[test]
fn shape_opacity_isolates_fill_and_stroke() {
    let b = render(json!([
        {"id": "s", "type": "rect", "x": 20, "y": 20, "width": 60, "height": 60, "opacity": 0.5,
         "color": "#0000FF", "stroke": {"color": "#FF0000", "width": 10}}
    ]));
    let outer = px(&b, 17, 50); // stroke only
    let inner = px(&b, 23, 50); // stroke over fill
    assert!(close(outer, [128, 0, 0, 255], 1), "{outer:?}");
    assert_eq!(
        inner, outer,
        "stroke over fill must not show the fill when isolated"
    );
    assert!(close(px(&b, 50, 50), [0, 0, 128, 255], 1));
}

#[test]
fn path_center_anchor_uses_tight_bounds() {
    // Triangle with bounds [50,150]x[20,80] (center 100,50), anchored to (40,50).
    let b = render(json!([
        {"id": "p", "type": "path", "d": "M50 80 L100 20 L150 80 Z", "x": 40, "y": 50, "anchor": "center", "color": "#FF0000"}
    ]));
    // Bounds land on [-10,90]x[20,80]; bottom edge interior near x=40, y=78.
    assert_eq!(px(&b, 40, 78), RED);
    assert_eq!(px(&b, 40, 22), RED, "apex is at x=40");
    assert_eq!(px(&b, 100, 78), BG);
    // top-left keeps authored coordinates.
    let c = render(
        json!([{"id": "p", "type": "path", "d": "M50 80 L100 20 L150 80 Z", "color": "#FF0000"}]),
    );
    assert_eq!(px(&c, 100, 78), RED);
}

#[test]
fn svg_layers_fit_and_clip() {
    let dir = tmp("svg");
    std::fs::write(
        dir.join("wide.svg"),
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="10 10 40 20">
             <rect x="10" y="10" width="20" height="20" fill="#f00"/>
             <rect x="30" y="10" width="20" height="20" fill="#00f"/>
             <circle cx="0" cy="0" r="100" fill="none" stroke="#fff" stroke-width="1"/>
           </svg>"##,
    )
    .expect("write svg");
    let assets = json!({"w": {"type": "svg", "src": "wide.svg"}});
    let b = render_in(
        &dir,
        json!([
            {"id": "contain", "type": "svg", "asset": "w", "x": 0, "y": 0, "width": 100, "height": 100},
            {"id": "cover", "type": "svg", "asset": "w", "x": 100, "y": 0, "width": 100, "height": 100, "fit": "cover"}
        ]),
        assets,
        0,
    );
    // contain: 40x20 viewBox -> 100x50 centered (y 25..75): left half red, right half blue.
    assert_eq!(px(&b, 25, 50), RED);
    assert_eq!(px(&b, 75, 50), BLUE);
    assert_eq!(px(&b, 50, 10), BG, "letterbox above");
    // cover: scaled 5x to 200x100, center-cropped to x∈[20,40) of the viewBox -> both colors visible, box fully covered.
    assert_eq!(px(&b, 120, 50), RED);
    assert_eq!(px(&b, 180, 50), BLUE);
    assert_eq!(px(&b, 101, 1), RED);
}
