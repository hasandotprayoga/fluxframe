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

#[test]
fn blurred_layers_off_the_z0_plane_use_tight_layers_and_the_cache() {
    // Small blurred ellipses at z = 200 (projective matrix). Their layers
    // must be bounded by the content, not the whole canvas, and a still
    // camera must hit the raster cache. Regression: `min_scale()` is
    // undefined (-1) for perspective matrices, which disabled both.
    let ellipses: Vec<Value> = (0..4)
        .map(|i| {
            json!({"id": format!("e{i}"), "type": "ellipse", "threeD": true, "anchor": "center",
                "x": 60 + 65 * i, "y": 120, "z": 200, "width": 40, "height": 12, "color": "#000000",
                "effects": [{"type": "blur", "sigma": 4}]})
        })
        .collect();
    let v = comp(Value::Array(ellipses));
    let s = scene(&v);
    let full_canvas = (W * H * 4) as u64;
    let run = |limits: &Limits| {
        let mut r = SkiaCpuRenderer::new(s.clone(), limits).expect("renderer");
        let mut peak = 0;
        let frames: Vec<Vec<u8>> = (0..4)
            .map(|i| {
                let mut b = vec![0u8; s.size.rgba_byte_len()];
                r.render_frame(i, &mut b).expect("render");
                peak = peak.max(r.last_offscreen_peak());
                b
            })
            .collect();
        (frames, r.cache_stats(), peak)
    };
    let off = Limits {
        max_raster_cache_bytes: 0,
        ..Limits::default()
    };
    let (want, _, peak) = run(&off);
    assert!(
        peak < full_canvas,
        "layers are bounded: peak {peak} B, canvas {full_canvas} B"
    );
    // x = 60 at z = 200 projects to about 160 - 100 * 0.62 = 98.
    assert_ne!(px(&want[0], 98, 120), BG, "the ellipses are drawn");
    let (got, st, _) = run(&Limits::default());
    assert_eq!(got, want, "cached frames match uncached");
    assert_eq!((st.hits, st.misses), (12, 4), "{st:?}");
}

#[test]
fn plane_space_effects_match_a_scaled_2d_layer() {
    // A card at z = 200 facing the camera projects to a uniform scale k.
    // Its effects are rendered in the card's plane and projected, so blur
    // and shadow offset shrink with distance like a 2D layer scaled by k.
    let zoom = H as f64 / 2.0 / 20f64.to_radians().tan();
    let k = zoom / (zoom + 200.0);
    let card = json!({"id": "c", "type": "rect", "anchor": "center", "x": 160, "y": 120,
        "width": 160, "height": 100, "cornerRadius": 10, "color": "#4C7DFF",
        "effects": [{"type": "shadow", "dx": 16, "dy": 20, "sigma": 6, "color": "#000000CC"},
                    {"type": "blur", "sigma": 3}]});
    let mut three = card.clone();
    three["threeD"] = json!(true);
    three["z"] = json!(200);
    let mut flat = card;
    flat["scale"] = json!(k);
    let a = render(&comp(json!([three])), 0);
    let b = render(&comp(json!([flat])), 0);
    let deltas: Vec<u8> = a.iter().zip(&b).map(|(x, y)| x.abs_diff(*y)).collect();
    let max = deltas.iter().copied().max().unwrap_or(0);
    let off = deltas
        .chunks_exact(4)
        .filter(|p| p.iter().any(|&d| d > 2))
        .count();
    // The plane image is resampled onto the device grid (bilinear, scale
    // 0.84-1), which softens edges by about half a pixel: measured max 12
    // and about 1 % of the pixels over 2 on this card.
    assert!(
        max <= 16 && off < W * H / 50,
        "max delta {max}, {off} px over 2"
    );
    // The shadow is there, below-right of the card.
    assert_ne!(px(&a, 160 + 60, 120 + 45), BG);
}

#[test]
fn a_moving_camera_reuses_plane_space_effect_images() {
    // A tilted blurred card fading out while the camera pans: the
    // plane-space image depends on neither the camera nor the opacity, so
    // it is rendered once per scale step.
    let v = json!({"version": 1, "width": W, "height": H, "fps": 10, "duration": 1, "background": "#101010",
        "camera": {"animations": [
            {"property": "x", "keyframes": [{"time": 0, "value": 150}, {"time": 0.9, "value": 170}]}]},
        "layers": [{"id": "c", "type": "rect", "threeD": true, "anchor": "center", "x": 160, "y": 120,
            "z": 200, "rotationY": 30, "width": 120, "height": 80, "color": "#4C7DFF",
            "effects": [{"type": "blur", "sigma": 4}],
            "animations": [{"property": "opacity", "keyframes": [{"time": 0, "value": 1}, {"time": 0.9, "value": 0.4}]}]}]});
    let s = scene(&v);
    let run = |limits: &Limits| {
        let mut r = SkiaCpuRenderer::new(s.clone(), limits).expect("renderer");
        let frames: Vec<Vec<u8>> = (0..10)
            .map(|i| {
                let mut b = vec![0u8; s.size.rgba_byte_len()];
                r.render_frame(i, &mut b).expect("render");
                b
            })
            .collect();
        (frames, r.cache_stats())
    };
    let (want, _) = run(&Limits {
        max_raster_cache_bytes: 0,
        ..Limits::default()
    });
    assert_ne!(want[0], want[9], "the camera moves");
    let (got, st) = run(&Limits::default());
    assert_eq!(got, want, "cached frames match uncached");
    assert!(st.hits >= 7, "{st:?}");
}

// ---------------------------------------------------------------- 3D.2 meshes

fn count(b: &[u8], f: impl Fn([u8; 4]) -> bool) -> usize {
    (0..H)
        .flat_map(|y| (0..W).map(move |x| (x, y)))
        .filter(|&(x, y)| f(px(b, x, y)))
        .count()
}

#[test]
fn sphere_covers_its_projected_disc() {
    // Unlit-looking check: anything not background is the sphere.
    let v = comp(
        json!([{"id": "s", "type": "mesh", "x": 160, "y": 120, "z": 400,
        "shape": {"type": "sphere", "radius": 50, "segments": 96}, "material": {"color": "#FF0000"}}]),
    );
    let b = render(&v, 0);
    let fov: f64 = 40.0;
    let zoom = H as f64 / 2.0 / (fov.to_radians() / 2.0).tan();
    // Silhouette of a sphere at distance d: radius r·f / sqrt(d² − r²).
    let d = zoom + 400.0;
    let r = 50.0 * zoom / (d * d - 2500.0).sqrt();
    let want = std::f64::consts::PI * r * r;
    let got = count(&b, |p| p != BG) as f64;
    assert!((got / want - 1.0).abs() < 0.03, "got {got}, want {want}");
}

#[test]
fn nearer_mesh_wins_whatever_the_list_order() {
    let scene = |red_first: bool| {
        let red = json!({"id": "r", "type": "mesh", "x": 160, "y": 120, "z": 0,
            "shape": {"type": "box", "width": 60, "height": 60, "depth": 60}, "material": {"color": "#FF0000"}});
        let blue = json!({"id": "b", "type": "mesh", "x": 160, "y": 120, "z": 200,
            "shape": {"type": "box", "width": 200, "height": 200, "depth": 60}, "material": {"color": "#0000FF"}});
        if red_first {
            comp(json!([red, blue]))
        } else {
            comp(json!([blue, red]))
        }
    };
    for order in [true, false] {
        let b = render(&scene(order), 0);
        let c = px(&b, 160, 120);
        assert!(c[0] > 100 && c[2] < 40, "red box in front: {c:?}");
        let e = px(&b, 160, 65);
        assert!(e[2] > 60 && e[0] < 40, "blue box around it: {e:?}");
    }
}

#[test]
fn box_faces_take_their_colors_and_light_from_the_key_light() {
    // Front face only, lit head-on by a white directional light: exactly
    // the face color (ambient 0, diffuse 1, no highlight at roughness 1).
    let v = json!({"version": 1, "width": W, "height": H, "fps": 10, "duration": 1, "background": "#101010",
        "lights": [{"type": "directional", "direction": [0, 0, 1]}],
        "layers": [{"id": "b", "type": "mesh", "x": 160, "y": 120,
            "shape": {"type": "box", "width": 100, "height": 100, "depth": 100},
            "material": {"roughness": 1, "faceColors": ["#C08040", "#000000", "#000000", "#000000", "#000000", "#000000"]}}]});
    let b = render(&v, 0);
    assert!(
        close(px(&b, 160, 120), [0xC0, 0x80, 0x40, 255], 2),
        "{:?}",
        px(&b, 160, 120)
    );
    // Ambient only: the color scaled in linear light.
    let mut dim = v.clone();
    dim["lights"] = json!([{"type": "ambient", "intensity": 0.5}]);
    let c = px(&render(&dim, 0), 160, 120);
    let lin = |c: u8| fluxframe_core::srgb_to_linear(c) * 0.5;
    let want =
        [0xC0, 0x80, 0x40].map(|c| (fluxframe_core::linear_to_srgb(lin(c)) * 255.0).round() as u8);
    assert!(
        close(c, [want[0], want[1], want[2], 255], 2),
        "{c:?} vs {want:?}"
    );
}

#[test]
fn a_box_casts_a_shadow_on_the_floor() {
    let scene = |shadow: bool| {
        json!({"version": 1, "width": W, "height": H, "fps": 10, "duration": 1, "background": "#101010",
            "camera": {"y": -300, "z": -400, "targetX": 160, "targetY": 120, "targetZ": 0},
            "lights": [{"type": "ambient", "intensity": 0.2},
                       {"type": "directional", "direction": [0, 1, 0], "castShadow": shadow}],
            "layers": [
                {"id": "floor", "type": "mesh", "x": 160, "y": 200, "rotationX": 90,
                 "shape": {"type": "plane", "width": 600, "height": 600}, "material": {"color": "#FFFFFF", "roughness": 1}},
                {"id": "box", "type": "mesh", "x": 160, "y": 100, "rotationY": 45,
                 "shape": {"type": "box", "width": 60, "height": 20, "depth": 60}, "material": {"color": "#FF0000", "roughness": 1}}]})
    };
    let lit = render(&scene(false), 0);
    let shaded = render(&scene(true), 0);
    // Pixels that got darker: the shadow under the box.
    let darker = (0..H)
        .flat_map(|y| (0..W).map(move |x| (x, y)))
        .filter(|&(x, y)| i32::from(px(&lit, x, y)[1]) > i32::from(px(&shaded, x, y)[1]) + 40)
        .count();
    assert!(darker > 500, "shadow pixels: {darker}");
    // Far from the box the floor is lit the same.
    assert_eq!(px(&lit, 10, H - 5), px(&shaded, 10, H - 5));
}

#[test]
fn mesh_effects_and_motion_blur_match_uncached_and_are_deterministic() {
    let v = json!({"version": 1, "width": 160, "height": 120, "fps": 10, "duration": 1, "background": "#101010",
        "layers": [{"id": "t", "type": "mesh", "x": 80, "y": 60,
            "shape": {"type": "cylinder", "radius": 20, "height": 50, "segments": 24},
            "effects": [{"type": "shadow", "dx": 4, "dy": 4, "sigma": 3, "color": "#000000"}],
            "motionBlur": {"samples": 4, "shutter": 0.5},
            "animations": [{"property": "rotationX", "keyframes": [{"time": 0, "value": 0}, {"time": 0.9, "value": 90}]}]}]});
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
    assert_ne!(want[0], want[1]);
    assert_eq!(want[0], want[2]);
    assert_eq!(frames(&Limits::default()), want);
}

#[test]
fn extruded_text_and_paths_render() {
    let v = json!({"version": 1, "width": W, "height": H, "fps": 10, "duration": 1, "background": "#101010",
        "assets": {"inter": {"type": "font", "src": "assets/Inter-Regular.ttf", "family": "Inter"}},
        "layers": [
            {"id": "t", "type": "mesh", "x": 160, "y": 70, "rotationY": 20,
             "shape": {"type": "extrude", "text": "Hi", "fontFamily": "Inter", "fontSize": 80, "depth": 20}},
            {"id": "p", "type": "mesh", "x": 160, "y": 180, "rotationX": -30,
             "shape": {"type": "extrude", "d": "M0 0 H100 V40 H0 Z M30 10 H70 V30 H30 Z", "fillRule": "evenodd", "depth": 10}}]});
    let b = render(&v, 0);
    assert_ne!(px(&b, 195, 180), BG, "frame of the ring");
    assert_eq!(px(&b, 160, 180), BG, "hole of the ring");
    assert!(count(&b, |p| p != BG) > 3000);
}

#[test]
fn meshes_behind_the_camera_are_skipped_and_cut_at_the_near_plane() {
    // The camera stands inside a long box: only its far end is in view.
    let v = json!({"version": 1, "width": W, "height": H, "fps": 10, "duration": 1, "background": "#101010",
        "camera": {"z": 0, "targetZ": 100},
        "layers": [
            {"id": "behind", "type": "mesh", "x": 160, "y": 120, "z": -500,
             "shape": {"type": "sphere", "radius": 40}},
            {"id": "tunnel", "type": "mesh", "x": 160, "y": 120, "z": 0,
             "shape": {"type": "box", "width": 100, "height": 100, "depth": 2000}}]});
    let b = render(&v, 0);
    // Inside a closed box every face is culled (seen from behind): nothing
    // is drawn, and nothing behind the camera leaks in.
    assert_eq!(count(&b, |p| p != BG), 0);
}
