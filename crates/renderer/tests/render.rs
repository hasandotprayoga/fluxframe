use std::path::PathBuf;

use fluxframe_core::{compile_composition, CompiledScene, Limits};
use fluxframe_renderer::{encode_png, SetupError, SkiaCpuRenderer};
use serde_json::{json, Value};
use skia_safe::{images, AlphaType, ColorType, Data, ImageInfo};

fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .canonicalize()
        .expect("fixtures dir")
}

fn comp(layers: Value) -> Value {
    json!({
        "version": 1, "width": 320, "height": 240, "fps": 30, "duration": 2,
        "background": "#101010",
        "assets": {
            "red": {"type": "image", "src": "assets/red_200x100.png"},
            "green": {"type": "image", "src": "assets/green_200x100.jpg"},
            "inter": {"type": "font", "src": "assets/Inter-Regular.ttf", "family": "Inter"}
        },
        "layers": layers
    })
}

fn scene(v: &Value) -> CompiledScene {
    compile_composition(&v.to_string(), &fixtures(), &Limits::default()).expect("valid composition")
}

fn renderer(v: &Value) -> SkiaCpuRenderer {
    SkiaCpuRenderer::new(scene(v), &Limits::default()).expect("renderer")
}

fn frame(r: &mut SkiaCpuRenderer, i: u32) -> Vec<u8> {
    let mut buf = vec![0u8; r.scene().size.rgba_byte_len()];
    r.render_frame(i, &mut buf).expect("render");
    buf
}

fn px(buf: &[u8], x: usize, y: usize) -> [u8; 4] {
    let i = (y * 320 + x) * 4;
    [buf[i], buf[i + 1], buf[i + 2], buf[i + 3]]
}

const BG: [u8; 4] = [16, 16, 16, 255];
const PURPLE: [u8; 4] = [0x7C, 0x3A, 0xED, 255];

fn close(a: [u8; 4], b: [u8; 4], tol: u8) -> bool {
    a.iter().zip(b).all(|(x, y)| x.abs_diff(y) <= tol)
}

#[test]
fn m0_rect_exact_pixels() {
    let mut r = renderer(&comp(json!([
        {"id": "r", "type": "rect", "x": 80, "y": 60, "width": 160, "height": 120, "color": "#7C3AED"}
    ])));
    let f = frame(&mut r, 0);
    assert_eq!(f.len(), 320 * 240 * 4);
    for (x, y) in [(0, 0), (319, 239), (79, 60), (240, 60), (80, 59), (80, 180)] {
        assert_eq!(px(&f, x, y), BG, "bg at {x},{y}");
    }
    for (x, y) in [(80, 60), (239, 179), (160, 120)] {
        assert_eq!(px(&f, x, y), PURPLE, "rect at {x},{y}");
    }
    assert_eq!(
        f.chunks_exact(4).filter(|p| *p == PURPLE).count(),
        160 * 120
    );
}

#[test]
fn center_anchor_and_scale() {
    // 100x100 centered at (160,120), scale 0.5 -> covers [135,185) x [95,145).
    let mut r = renderer(&comp(json!([
        {"id": "r", "type": "rect", "x": 160, "y": 120, "anchor": "center", "scale": 0.5,
         "width": 100, "height": 100, "color": "#7C3AED"}
    ])));
    let f = frame(&mut r, 0);
    assert_eq!(px(&f, 135, 95), PURPLE);
    assert_eq!(px(&f, 184, 144), PURPLE);
    assert_eq!(px(&f, 134, 95), BG);
    assert_eq!(px(&f, 185, 144), BG);
    assert_eq!(f.chunks_exact(4).filter(|p| *p == PURPLE).count(), 50 * 50);
}

#[test]
fn opacity_and_color_alpha_composite_over_background() {
    let mut r = renderer(&comp(json!([
        {"id": "a", "type": "rect", "x": 0, "y": 0, "width": 10, "height": 10, "color": "#FF0000", "opacity": 0.5},
        {"id": "b", "type": "rect", "x": 20, "y": 0, "width": 10, "height": 10, "color": "#FF000080"}
    ])));
    let f = frame(&mut r, 0);
    // 0.5 * 255 + 0.5 * 16 = 135.5; 16 * 0.5 = 8
    assert!(
        close(px(&f, 5, 5), [135, 8, 8, 255], 1),
        "{:?}",
        px(&f, 5, 5)
    );
    assert!(
        close(px(&f, 25, 5), [135, 8, 8, 255], 1),
        "{:?}",
        px(&f, 25, 5)
    );
}

#[test]
fn position_animation_and_visibility() {
    let mut r = renderer(&comp(json!([
        {"id": "r", "type": "rect", "y": 0, "width": 10, "height": 10, "color": "#7C3AED",
         "start": 0.5, "end": 1.5,
         "animations": [{"property": "x", "keyframes": [{"time": 0, "value": 0}, {"time": 1, "value": 100}]}]}
    ])));
    // Frame 15 = 0.5 s -> x = 50.
    let f = frame(&mut r, 15);
    assert_eq!(px(&f, 50, 5), PURPLE);
    assert_eq!(px(&f, 49, 5), BG);
    assert_eq!(px(&f, 60, 5), BG);
    // Frame 14 is before start, frame 45 is at end (exclusive) -> invisible.
    assert!(frame(&mut r, 14).chunks_exact(4).all(|p| p == BG));
    assert!(frame(&mut r, 45).chunks_exact(4).all(|p| p == BG));
    // Frame 44: x clamps to 100 after t=1.
    assert_eq!(px(&frame(&mut r, 44), 100, 5), PURPLE);
}

#[test]
fn image_fit_modes() {
    let layer = |id: &str, asset: &str, x: i32, fit: &str| json!({"id": id, "type": "image", "asset": asset, "x": x, "y": 0, "width": 100, "height": 100, "fit": fit});
    let mut r = renderer(&comp(json!([
        layer("contain", "red", 0, "contain"),
        layer("cover", "red", 110, "cover"),
        layer("stretch", "green", 220, "stretch")
    ])));
    let f = frame(&mut r, 0);
    let red = [255, 0, 0, 255];
    // contain: 200x100 -> 100x50 centered vertically at y in [25,75).
    assert_eq!(px(&f, 50, 10), BG);
    assert_eq!(px(&f, 50, 30), red);
    assert_eq!(px(&f, 50, 90), BG);
    // cover: fills the whole box.
    assert_eq!(px(&f, 111, 1), red);
    assert_eq!(px(&f, 208, 98), red);
    // stretch with JPEG: whole box green (JPEG tolerance).
    assert!(
        close(px(&f, 222, 2), [0, 255, 0, 255], 4),
        "{:?}",
        px(&f, 222, 2)
    );
    assert!(close(px(&f, 318, 98), [0, 255, 0, 255], 4));
}

#[test]
fn text_renders_within_measured_bounds() {
    let mut r = renderer(&comp(json!([
        {"id": "t", "type": "text", "text": "Hello", "fontFamily": "Inter", "fontSize": 40,
         "color": "#FFFFFF", "x": 160, "y": 120, "anchor": "center"}
    ])));
    let f = frame(&mut r, 0);
    let lit: Vec<(usize, usize)> = (0..240)
        .flat_map(|y| (0..320).map(move |x| (x, y)))
        .filter(|&(x, y)| px(&f, x, y) != BG)
        .collect();
    assert!(lit.len() > 200, "text drew {} pixels", lit.len());
    let (minx, maxx) = (
        lit.iter().map(|p| p.0).min().unwrap_or(0),
        lit.iter().map(|p| p.0).max().unwrap_or(0),
    );
    let (miny, maxy) = (
        lit.iter().map(|p| p.1).min().unwrap_or(0),
        lit.iter().map(|p| p.1).max().unwrap_or(0),
    );
    // Roughly centered around (160,120) and well inside the frame.
    assert!(
        minx > 100 && maxx < 220 && miny > 90 && maxy < 150,
        "{minx}..{maxx} x {miny}..{maxy}"
    );
    let cx = (minx + maxx) / 2;
    assert!(cx.abs_diff(160) <= 3, "center x {cx}");
}

#[test]
fn missing_glyph_is_rejected() {
    let s = scene(&comp(json!([
        {"id": "t", "type": "text", "text": "Hi 日本", "fontFamily": "Inter", "fontSize": 20, "color": "#FFFFFF"}
    ])));
    match SkiaCpuRenderer::new(s, &Limits::default()) {
        Err(SetupError::Content { path, message }) => {
            assert_eq!(path, "$.layers[0].text");
            assert!(message.contains("U+65E5"), "{message}");
        }
        other => panic!("expected Content error, got {:?}", other.err()),
    }
}

#[test]
fn asset_errors() {
    let dir = std::env::temp_dir().join(format!("fluxframe-render-assets-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("mkdir");
    std::fs::write(dir.join("bad.png"), b"not an image").expect("write");
    std::fs::copy(
        fixtures().join("assets/red_200x100.png"),
        dir.join("ok.png"),
    )
    .expect("copy");
    let dir = dir.canonicalize().expect("canon");
    let v = |src: &str| {
        json!({"version": 1, "width": 64, "height": 64, "fps": 30, "duration": 1, "background": "#000000",
               "assets": {"img": {"type": "image", "src": src}},
               "layers": [{"id": "i", "type": "image", "asset": "img", "width": 10, "height": 10}]})
    };
    let s = compile_composition(&v("bad.png").to_string(), &dir, &Limits::default())
        .expect("valid json");
    assert!(
        matches!(SkiaCpuRenderer::new(s, &Limits::default()), Err(SetupError::Asset { path, .. }) if path == "$.assets.img.src")
    );

    let s = compile_composition(&v("ok.png").to_string(), &dir, &Limits::default())
        .expect("valid json");
    let tight = Limits {
        max_decoded_asset_bytes: 1000,
        ..Limits::default()
    };
    assert!(
        matches!(SkiaCpuRenderer::new(s.clone(), &tight), Err(SetupError::Asset { message, .. }) if message.contains("budget"))
    );
    let small_file = Limits {
        max_asset_file_bytes: 10,
        ..Limits::default()
    };
    assert!(
        matches!(SkiaCpuRenderer::new(s, &small_file), Err(SetupError::Asset { message, .. }) if message.contains("exceeds"))
    );
    let _ = std::fs::remove_dir_all(&dir);
}

fn animated_scene() -> Value {
    comp(json!([
        {"id": "img", "type": "image", "asset": "red", "x": 160, "y": 120, "anchor": "center",
         "width": 120, "height": 60, "fit": "contain",
         "animations": [{"property": "scale", "keyframes": [{"time": 0, "value": 0.2, "easing": "easeOutCubic"}, {"time": 2, "value": 1.3}]}]},
        {"id": "r", "type": "rect", "y": 10, "width": 40, "height": 40, "color": "#7C3AED80",
         "animations": [{"property": "x", "keyframes": [{"time": 0, "value": 10, "easing": "easeInOutCubic"}, {"time": 1.7, "value": 270.25}]}]},
        {"id": "t", "type": "text", "text": "FluxFrame", "fontFamily": "Inter", "fontSize": 32, "color": "#FFFFFF",
         "x": 20, "y": 190,
         "animations": [{"property": "opacity", "keyframes": [{"time": 0.2, "value": 0, "easing": "easeInQuad"}, {"time": 1.2, "value": 1}]}]}
    ]))
}

#[test]
fn random_access_matches_sequential_and_is_deterministic() {
    let v = animated_scene();
    let mut seq = renderer(&v);
    let sequential: Vec<Vec<u8>> = (0..60).map(|i| frame(&mut seq, i)).collect();
    // Fresh renderer, reverse and shuffled-ish order.
    let mut rnd = renderer(&v);
    let order: Vec<u32> = (0..60).map(|i| (i * 37 + 11) % 60).collect();
    for i in order {
        assert!(
            frame(&mut rnd, i) == sequential[i as usize],
            "frame {i} differs"
        );
    }
    // Frames actually change over time.
    assert_ne!(sequential[0], sequential[30]);
}

#[test]
fn out_of_range_and_bad_buffer() {
    let mut r = renderer(&comp(json!([])));
    let mut buf = vec![0u8; 320 * 240 * 4];
    assert!(r.render_frame(60, &mut buf).is_err());
    let mut short = vec![0u8; 10];
    assert!(r.render_frame(0, &mut short).is_err());
}

#[test]
fn png_round_trips_losslessly() {
    let mut r = renderer(&animated_scene());
    let f = frame(&mut r, 30);
    let size = r.scene().size;
    let png = encode_png(size, &f).expect("png");
    assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
    assert_eq!(png, encode_png(size, &f).expect("png"));
    let image = images::deferred_from_encoded_data(Data::new_copy(&png), None).expect("decode");
    let info = ImageInfo::new((320, 240), ColorType::RGBA8888, AlphaType::Unpremul, None);
    let mut decoded = vec![0u8; 320 * 240 * 4];
    assert!(image.read_pixels(
        &info,
        &mut decoded,
        320 * 4,
        (0, 0),
        skia_safe::image::CachingHint::Disallow
    ));
    assert!(decoded == f);
}

#[test]
fn group_opacity_is_isolated() {
    // Two overlapping opaque red rects in a 50% group: the overlap must look
    // exactly like the non-overlapping parts (composited once as a group).
    let mut r = renderer(&comp(json!([
        {"id": "g", "type": "group", "opacity": 0.5, "children": [
            {"id": "a", "type": "rect", "x": 0, "y": 0, "width": 60, "height": 40, "color": "#FF0000"},
            {"id": "b", "type": "rect", "x": 30, "y": 0, "width": 60, "height": 40, "color": "#FF0000"}
        ]},
        // Reference: per-child opacity (not isolated) makes the overlap darker/redder.
        {"id": "c", "type": "rect", "x": 0, "y": 100, "width": 60, "height": 40, "color": "#FF0000", "opacity": 0.5},
        {"id": "d", "type": "rect", "x": 30, "y": 100, "width": 60, "height": 40, "color": "#FF0000", "opacity": 0.5}
    ])));
    let f = frame(&mut r, 0);
    let only_a = px(&f, 10, 20);
    let overlap = px(&f, 45, 20);
    let only_b = px(&f, 80, 20);
    assert!(close(only_a, [135, 8, 8, 255], 1), "{only_a:?}");
    assert_eq!(
        overlap, only_a,
        "isolated group must not double-blend the overlap"
    );
    assert_eq!(only_b, only_a);
    assert_ne!(
        px(&f, 45, 120),
        px(&f, 10, 120),
        "reference: per-child opacity double-blends"
    );
}

#[test]
fn group_transform_composes_with_children() {
    // group translate(100,50) scale 2; child at (10,10) size 10 -> device [120,140) x [70,90).
    let mut r = renderer(&comp(json!([
        {"id": "g", "type": "group", "x": 100, "y": 50, "scale": 2, "children": [
            {"id": "c", "type": "rect", "x": 10, "y": 10, "width": 10, "height": 10, "color": "#7C3AED"}
        ]}
    ])));
    let f = frame(&mut r, 0);
    assert_eq!(px(&f, 120, 70), PURPLE);
    assert_eq!(px(&f, 139, 89), PURPLE);
    assert_eq!(px(&f, 119, 70), BG);
    assert_eq!(px(&f, 140, 89), BG);
    assert_eq!(f.chunks_exact(4).filter(|p| *p == PURPLE).count(), 20 * 20);
}

#[test]
fn rotation_is_clockwise_about_anchor() {
    // 100x20 centered at (160,120) rotated 90° -> 20x100 vertical bar.
    let mut r = renderer(&comp(json!([
        {"id": "r", "type": "rect", "x": 160, "y": 120, "anchor": "center", "rotation": 90,
         "width": 100, "height": 20, "color": "#7C3AED"}
    ])));
    let f = frame(&mut r, 0);
    assert_eq!(px(&f, 160, 165), PURPLE);
    assert_eq!(px(&f, 160, 75), PURPLE);
    assert_eq!(px(&f, 200, 120), BG);
    assert_eq!(px(&f, 120, 120), BG);

    // Group rotation pivots at the group origin: child x∈[10,30), y∈[0,10)
    // maps under +90° (clockwise, y-down) to device x∈(150,160], y∈[130,150).
    let mut r = renderer(&comp(json!([
        {"id": "g", "type": "group", "x": 160, "y": 120, "rotation": 90, "children": [
            {"id": "c", "type": "rect", "x": 10, "y": 0, "width": 20, "height": 10, "color": "#7C3AED"}
        ]}
    ])));
    let f = frame(&mut r, 0);
    assert_eq!(px(&f, 155, 140), PURPLE);
    assert_eq!(px(&f, 165, 140), BG);
    assert_eq!(px(&f, 155, 125), BG);
}
