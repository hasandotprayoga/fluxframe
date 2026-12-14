//! M3 static raster cache: identical output with the cache on or off (any
//! frame order), hits when an effect subtree is unchanged, bounded bytes.

mod common;

use std::path::PathBuf;

use fluxframe_core::{compile_composition, load_composition, CompiledScene, Limits};
use fluxframe_renderer::SkiaCpuRenderer;
use serde_json::{json, Value};

fn valid_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../packages/schema/fixtures/valid")
        .canonicalize()
        .expect("dir")
}

fn frames(scene: &CompiledScene, limits: &Limits, order: &[u32]) -> Vec<Vec<u8>> {
    let mut r = common::renderer(scene.clone(), limits);
    let mut out = vec![Vec::new(); scene.frame_count as usize];
    for &i in order {
        let mut buf = vec![0u8; scene.size.rgba_byte_len()];
        r.render_frame(i, &mut buf).expect("render");
        out[i as usize] = buf;
    }
    out
}

#[test]
fn cache_on_and_off_are_pixel_identical_in_any_order() {
    let off = Limits {
        max_raster_cache_bytes: 0,
        ..Limits::default()
    };
    let on = Limits::default();
    let mut names: Vec<PathBuf> = std::fs::read_dir(valid_dir())
        .expect("dir")
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
        .collect();
    names.sort();
    for p in &names {
        let s = load_composition(p, &Limits::default()).expect("valid");
        let n = s.frame_count;
        let seq: Vec<u32> = (0..n).collect();
        // Repeats and back-and-forth jumps exercise hits and invalidation.
        let mixed: Vec<u32> = (0..n).rev().chain(0..n).chain((0..n).step_by(7)).collect();
        let want = frames(&s, &off, &seq);
        assert_eq!(frames(&s, &on, &seq), want, "{}: sequential", p.display());
        assert_eq!(
            frames(&s, &on, &mixed),
            want,
            "{}: mixed order",
            p.display()
        );
    }
}

fn static_blur_scene() -> CompiledScene {
    let v = json!({"version": 1, "width": 120, "height": 80, "fps": 10, "duration": 1, "background": "#000000",
    "layers": [
        {"id": "glow", "type": "ellipse", "x": 10, "y": 10, "width": 40, "height": 40, "color": "#F59E0B",
         "effects": [{"type": "blur", "sigma": 6}],
         "animations": [{"property": "opacity", "keyframes": [{"time": 0, "value": 1}, {"time": 0.5, "value": 0.5}]}]},
        {"id": "mover", "type": "rect", "y": 50, "width": 10, "height": 10, "color": "#FFFFFF",
         "effects": [{"type": "blur", "sigma": 2}],
         "animations": [{"property": "x", "keyframes": [{"time": 0, "value": 0}, {"time": 1, "value": 100}]}]}
    ]});
    compile_composition(&v.to_string(), &std::env::temp_dir(), &Limits::default()).expect("valid")
}

#[test]
fn unchanged_effect_subtrees_hit_and_changed_ones_miss() {
    let s = static_blur_scene();
    let mut r = SkiaCpuRenderer::new(s.clone(), &Limits::default()).expect("r");
    let mut buf = vec![0u8; s.size.rgba_byte_len()];
    for i in 0..s.frame_count {
        r.render_frame(i, &mut buf).expect("render");
    }
    let st = r.cache_stats();
    // glow: opacity changes on frames 0..=5 (misses), then static 6..=9 (hits);
    // mover: moves every frame (10 misses).
    assert_eq!((st.hits, st.misses), (4, 16), "{st:?}");
    assert!(st.bytes > 0 && st.bytes <= st.peak_bytes);
}

#[test]
fn cache_respects_its_byte_cap() {
    let s = static_blur_scene();
    let limits = Limits {
        max_raster_cache_bytes: 1024,
        ..Limits::default()
    };
    let mut r = SkiaCpuRenderer::new(s.clone(), &limits).expect("r");
    let mut buf = vec![0u8; s.size.rgba_byte_len()];
    for i in 0..s.frame_count {
        r.render_frame(i, &mut buf).expect("render");
    }
    let st = r.cache_stats();
    assert_eq!(st.hits, 0, "nothing fits in 1 KiB");
    assert_eq!(st.bytes, 0);
    assert_eq!(st.not_stored, st.misses);
}

/// Every kind of change inside an effect subtree, each isolated: one effect
/// group per case, a static frame rect pinning the group bounds, and exactly
/// one changing property inside (so only the subtree hash can detect it).
fn dynamic_effect_scene() -> CompiledScene {
    let k = |a: f64, b: f64| json!([{"time": 0, "value": a}, {"time": 0.6, "value": b}]);
    let frame = |id: &str| {
        json!({"id": format!("{id}-frame"), "type": "rect", "width": 40, "height": 40,
                                  "color": "#00000000", "stroke": {"color": "#334155", "width": 1}})
    };
    let case = |id: &str, x: i32, y: i32, child: serde_json::Value| {
        json!({"id": id, "type": "group", "x": x, "y": y,
               "effects": [{"type": "shadow", "dx": 2, "dy": 2, "sigma": 2, "color": "#FF00FF"}],
               "children": [frame(id), child]})
    };
    let mut layers = vec![
        case(
            "mv",
            0,
            0,
            json!({"id": "mv-c", "type": "rect", "y": 10, "width": 10, "height": 10, "color": "#22C55E",
                                "animations": [{"property": "x", "keyframes": k(2.0, 25.0)}]}),
        ),
        case(
            "fade",
            45,
            0,
            json!({"id": "fade-c", "type": "ellipse", "x": 10, "y": 10, "width": 20, "height": 20,
                                   "color": "#38BDF8", "animations": [{"property": "opacity", "keyframes": k(0.2, 1.0)}]}),
        ),
        case(
            "late",
            90,
            0,
            json!({"id": "late-c", "type": "rect", "x": 10, "y": 10, "width": 15, "height": 15,
                                   "color": "#FFFFFF", "start": 0.4}),
        ),
        case(
            "rr",
            0,
            45,
            json!({"id": "rr-c", "type": "rect", "x": 5, "y": 10, "width": 30, "height": 20, "color": "#F59E0B",
                                 "animations": [{"property": "cornerRadius", "keyframes": k(0.0, 10.0)}]}),
        ),
        case(
            "st",
            45,
            45,
            json!({"id": "st-c", "type": "ellipse", "x": 10, "y": 10, "width": 20, "height": 20,
                                  "stroke": {"color": "#E11D48"}, "animations": [{"property": "strokeWidth", "keyframes": k(1.0, 4.0)}]}),
        ),
        case(
            "inner",
            90,
            45,
            json!({"id": "inner-c", "type": "group", "x": 14, "y": 14, "effects": [{"type": "blur"}],
                                     "animations": [{"property": "effects[0].sigma", "keyframes": k(0.0, 3.0)}],
                                     "children": [{"id": "dot", "type": "ellipse", "width": 12, "height": 12, "color": "#FFFFFF"}]}),
        ),
    ];
    // P2.1: animated colors inside an effect subtree.
    let c = |a: &str, b: &str| json!([{"time": 0, "value": a}, {"time": 0.6, "value": b}]);
    layers.push(case(
        "fillc",
        0,
        120,
        json!({"id": "fillc-c", "type": "rect", "x": 10, "y": 10, "width": 20, "height": 20, "color": "#22C55E",
               "animations": [{"property": "color", "keyframes": c("#22C55E", "#E11D48")}]}),
    ));
    layers.push(case(
        "strokec",
        45,
        120,
        json!({"id": "strokec-c", "type": "ellipse", "x": 10, "y": 10, "width": 20, "height": 20,
               "stroke": {"color": "#38BDF8", "width": 3},
               "animations": [{"property": "strokeColor", "keyframes": c("#38BDF8", "#F59E0B")}]}),
    ));
    layers.push(case(
        "stopc",
        90,
        120,
        json!({"id": "stopc-c", "type": "rect", "x": 5, "y": 10, "width": 30, "height": 20,
               "fill": {"type": "linear", "from": [0, 0], "to": [30, 0],
                        "stops": [{"offset": 0, "color": "#000000"}, {"offset": 1, "color": "#FFFFFF"}]},
               "animations": [{"property": "stops[1].color", "keyframes": c("#FFFFFF", "#7C3AED")}]}),
    ));
    // P2.2: animated stroke trim inside an effect subtree.
    layers.push(case(
        "trim",
        0,
        165,
        json!({"id": "trim-c", "type": "ellipse", "x": 10, "y": 10, "width": 20, "height": 20,
               "stroke": {"color": "#F8FAFC", "width": 3, "trimEnd": 0.3},
               "animations": [{"property": "trimOffset", "keyframes": k(0.0, 0.9)}]}),
    ));
    layers.push(case(
        "trimend",
        45,
        165,
        json!({"id": "trimend-c", "type": "rect", "x": 5, "y": 5, "width": 30, "height": 30,
               "stroke": {"color": "#F59E0B", "width": 2},
               "animations": [{"property": "trimEnd", "keyframes": k(0.1, 1.0)}]}),
    ));
    // P2.3: a motion-blurred child that stops at t = 0.6 (frame 6). Frames 6
    // and 7 have the same state at t, but frame 6's samples still move.
    layers.push(case(
        "mblur",
        90,
        165,
        json!({"id": "mblur-c", "type": "rect", "y": 14, "width": 10, "height": 10, "color": "#38BDF8",
               "motionBlur": {"samples": 8, "shutter": 1},
               "animations": [{"property": "x", "keyframes": k(2.0, 25.0)}]}),
    ));
    // Group A: a marching dash (only dashOffset changes).
    layers.push(case(
        "dash",
        0,
        210,
        json!({"id": "dash-c", "type": "path", "d": "M2 15 H38",
               "stroke": {"color": "#F8FAFC", "width": 3, "dash": [5, 4]},
               "animations": [{"property": "dashOffset", "keyframes": k(0.0, -27.0)}]}),
    ));
    // The effect node's own opacity (static subtree, changing opacity).
    layers.push(json!({"id": "own", "type": "ellipse", "x": 5, "y": 92, "width": 20, "height": 20, "color": "#A855F7",
        "effects": [{"type": "blur", "sigma": 2}], "animations": [{"property": "opacity", "keyframes": k(1.0, 0.3)}]}));
    let v = json!({"version": 1, "width": 140, "height": 260, "fps": 10, "duration": 1, "background": "#101010",
                   "layers": layers});
    compile_composition(&v.to_string(), &std::env::temp_dir(), &Limits::default()).expect("valid")
}

#[test]
fn cache_tracks_every_subtree_change() {
    let off = Limits {
        max_raster_cache_bytes: 0,
        ..Limits::default()
    };
    for s in [dynamic_effect_scene(), static_blur_scene()] {
        let n = s.frame_count;
        let seq: Vec<u32> = (0..n).collect();
        let mixed: Vec<u32> = (0..n).rev().chain(0..n).chain([3, 3, 9, 0, 6, 6]).collect();
        let want = frames(&s, &off, &seq);
        assert_eq!(frames(&s, &Limits::default(), &seq), want, "sequential");
        assert_eq!(frames(&s, &Limits::default(), &mixed), want, "mixed order");
    }
}

/// Group B: a cached (blurred) group whose only change is one rich-text
/// run's opacity, or another run's color, must be re-rendered every frame.
#[test]
fn cache_tracks_text_run_tracks() {
    let k = |a: Value, b: Value| json!([{"time": 0, "value": a}, {"time": 0.9, "value": b}]);
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../packages/schema/fixtures/valid")
        .canonicalize()
        .expect("fixture dir");
    let off = Limits {
        max_raster_cache_bytes: 0,
        ..Limits::default()
    };
    for track in [
        json!({"property": "runs[1].opacity", "keyframes": k(json!(0.2), json!(1))}),
        json!({"property": "runs[0].color", "keyframes": k(json!("#FFFFFF"), json!("#FF8800"))}),
    ] {
        let v = json!({"version": 1, "width": 120, "height": 50, "fps": 10, "duration": 1, "background": "#101010",
            "assets": {"inter": {"type": "font", "src": "assets/Inter-Regular.ttf", "family": "Inter"}},
            "layers": [{"id": "g", "type": "group", "effects": [{"type": "blur", "sigma": 1}], "children": [
                {"id": "t", "type": "text", "anchor": "top-left", "x": 5, "y": 10, "fontFamily": "Inter",
                 "fontSize": 18, "color": "#FFFFFF", "runs": [{"text": "one "}, {"text": "two"}],
                 "animations": [track]}]}]});
        let s = compile_composition(&v.to_string(), &root, &Limits::default()).expect("valid");
        let seq: Vec<u32> = (0..s.frame_count).collect();
        let want = frames(&s, &off, &seq);
        assert_ne!(want[0], want[9], "the run animates");
        assert_eq!(frames(&s, &Limits::default(), &seq), want);
    }
}
