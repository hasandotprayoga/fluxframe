//! 3D.1: 3D layers seen through the scene camera.

use fluxframe_core::{compile_composition, CompiledScene, Limits};
use fluxframe_renderer::SkiaCpuRenderer;
use serde_json::{json, Value};

const W: usize = 320;
const H: usize = 240;
const BG: [u8; 4] = [16, 16, 16, 255];
const RED: [u8; 4] = [255, 0, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];

fn comp(layers: Value) -> Value {
    json!({"version": 1, "width": W, "height": H, "fps": 10, "duration": 1,
           "background": "#101010", "layers": layers})
}

fn scene(v: &Value) -> CompiledScene {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    compile_composition(&v.to_string(), &root, &Limits::default()).expect("valid composition")
}

fn render(v: &Value, i: u32) -> Vec<u8> {
    let s = scene(v);
    let mut r = SkiaCpuRenderer::new(s.clone(), &Limits::default()).expect("renderer");
    let mut b = vec![0u8; s.size.rgba_byte_len()];
    r.render_frame(i, &mut b).expect("render");
    b
}

fn px(buf: &[u8], x: usize, y: usize) -> [u8; 4] {
    let i = (y * W + x) * 4;
    [buf[i], buf[i + 1], buf[i + 2], buf[i + 3]]
}

fn close(a: [u8; 4], b: [u8; 4], tol: u8) -> bool {
    a.iter().zip(b).all(|(x, y)| x.abs_diff(y) <= tol)
}

#[test]
fn default_camera_draws_z0_layers_like_2d() {
    let layer = json!({"id": "r", "type": "rect", "anchor": "center", "x": 150, "y": 100,
        "width": 90, "height": 50, "rotation": 20, "scale": 1.3, "cornerRadius": 8, "color": "#FF0000",
        "stroke": {"color": "#00FF00", "width": 3}});
    let mut three = layer.clone();
    three["threeD"] = json!(true);
    assert_eq!(
        render(&comp(json!([layer])), 0),
        render(&comp(json!([three])), 0)
    );
}

#[test]
fn depth_and_camera_dolly_scale_a_layer() {
    // A 100x100 square at the center; z = zoom doubles its distance (half size).
    let fov: f64 = 40.0;
    let zoom = H as f64 / 2.0 / (fov.to_radians() / 2.0).tan();
    let sq = |z: f64| {
        comp(
            json!([{"id": "r", "type": "rect", "threeD": true, "anchor": "center", "x": 160, "y": 120,
            "z": z, "width": 100, "height": 100, "color": "#FF0000"}]),
        )
    };
    let width = |b: &[u8]| (0..W).filter(|&x| close(px(b, x, 120), RED, 8)).count();
    assert!((width(&render(&sq(0.0), 0)) as i64 - 100).abs() <= 1);
    assert!((width(&render(&sq(zoom), 0)) as i64 - 50).abs() <= 1);
    // Moving the camera forward by zoom/2 makes the z = 0 square twice as big.
    let mut v = sq(0.0);
    v["camera"] = json!({"z": -zoom / 2.0});
    assert!((width(&render(&v, 0)) as i64 - 200).abs() <= 2);
}

#[test]
fn back_faces_hide_when_requested() {
    let card = |visible: bool| {
        comp(
            json!([{"id": "c", "type": "rect", "threeD": true, "anchor": "center", "x": 160, "y": 120,
            "rotationY": 180, "width": 80, "height": 80, "color": "#FF0000", "backfaceVisible": visible}]),
        )
    };
    assert!(close(px(&render(&card(true), 0), 160, 120), RED, 8));
    assert_eq!(px(&render(&card(false), 0), 160, 120), BG);
}

#[test]
fn preserve3d_children_are_sorted_by_depth() {
    // Two faces of a box: red in front (z = -20), blue behind (z = +20,
    // turned around). Listed back face last, the front still wins; turning
    // the group around swaps them.
    let boxed = |turn: f64| {
        comp(
            json!([{"id": "g", "type": "group", "threeD": true, "preserve3d": true, "x": 160, "y": 120,
            "rotationY": turn, "children": [
                {"id": "front", "type": "rect", "anchor": "center", "z": -20, "width": 40, "height": 40, "color": "#FF0000"},
                {"id": "back", "type": "rect", "anchor": "center", "z": 20, "rotationY": 180, "width": 40, "height": 40, "color": "#0000FF"}]}]),
        )
    };
    assert!(close(px(&render(&boxed(0.0), 0), 160, 120), RED, 8));
    assert!(close(px(&render(&boxed(180.0), 0), 160, 120), BLUE, 8));
    // A 2D group would keep list order (blue on top): only preserve3d sorts.
}

#[test]
fn a_floor_reaching_behind_the_camera_is_clipped_not_dropped() {
    // A floor 2000 px deep under a camera that stands inside its extent.
    let v = json!({"version": 1, "width": W, "height": H, "fps": 10, "duration": 1, "background": "#101010",
        "camera": {"y": 60, "z": 0, "targetX": 160, "targetY": 120, "targetZ": 400},
        "layers": [{"id": "floor", "type": "rect", "threeD": true, "anchor": "center", "x": 160, "y": 200,
            "z": 0, "rotationX": 90, "width": 2000, "height": 2000, "color": "#0000FF"}]});
    let b = render(&v, 0);
    // The floor fills the bottom of the frame; the sky stays empty.
    assert!(
        close(px(&b, 160, H - 2), BLUE, 8),
        "{:?}",
        px(&b, 160, H - 2)
    );
    assert!(close(px(&b, 5, H - 2), BLUE, 8));
    assert_eq!(px(&b, 160, 2), BG);
}

#[test]
fn three_d_layers_keep_their_place_between_2d_layers() {
    // 2D red full-frame, then a 3D blue square far away (about 25 px wide
    // on screen), then a 2D green bar.
    let v = comp(json!([
        {"id": "bg", "type": "rect", "width": 320, "height": 240, "color": "#FF0000"},
        {"id": "sq", "type": "rect", "threeD": true, "anchor": "center", "x": 160, "y": 120, "z": 5000,
         "width": 400, "height": 400, "color": "#0000FF"},
        {"id": "bar", "type": "rect", "x": 0, "y": 118, "width": 320, "height": 4, "color": "#00FF00"}]));
    let b = render(&v, 0);
    assert!(
        close(px(&b, 160, 112), BLUE, 8),
        "3D layer over the 2D background"
    );
    assert!(
        close(px(&b, 160, 120), [0, 255, 0, 255], 8),
        "2D bar over the 3D layer"
    );
    assert!(close(px(&b, 5, 5), RED, 8));
}

#[test]
fn camera_animation_with_effects_matches_uncached() {
    // A blurred 3D card while the camera orbits: the raster cache must
    // follow the camera (its key holds the device matrix).
    let v = json!({"version": 1, "width": 160, "height": 120, "fps": 10, "duration": 1, "background": "#101010",
        "camera": {"targetX": 80, "targetY": 60, "animations": [
            {"property": "x", "keyframes": [{"time": 0, "value": 40}, {"time": 0.9, "value": 120}]}]},
        "layers": [{"id": "c", "type": "rect", "threeD": true, "anchor": "center", "x": 80, "y": 60,
            "width": 50, "height": 70, "color": "#4C7DFF", "effects": [{"type": "blur", "sigma": 1.5}],
            "motionBlur": {"samples": 4, "shutter": 0.5}}]});
    let s = scene(&v);
    let frames = |limits: &Limits| -> Vec<Vec<u8>> {
        let mut r = SkiaCpuRenderer::new(s.clone(), limits).expect("renderer");
        [0, 9, 0, 9, 4]
            .into_iter()
            .map(|i| {
                let mut b = vec![0u8; s.size.rgba_byte_len()];
                r.render_frame(i, &mut b).expect("render");
                b
            })
            .collect()
    };
    let off = Limits {
        max_raster_cache_bytes: 0,
        ..Limits::default()
    };
    let want = frames(&off);
    assert_ne!(want[0], want[1], "the camera moves");
    assert_eq!(frames(&Limits::default()), want);

    // The layer itself is static: only the camera makes the motion-blur
    // samples differ, so blurred and unblurred frames must differ.
    let mut still = v.clone();
    still["layers"][0]
        .as_object_mut()
        .expect("layer")
        .remove("motionBlur");
    let s2 = scene(&still);
    let mut r = SkiaCpuRenderer::new(s2.clone(), &Limits::default()).expect("renderer");
    let mut b = vec![0u8; s2.size.rgba_byte_len()];
    r.render_frame(4, &mut b).expect("render");
    assert_ne!(b, want[4], "camera motion is motion-blurred");
}
