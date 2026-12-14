use super::*;
use crate::error::IssueKind;
use serde_json::json;
use std::fs;

fn root(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("fluxframe-compile-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("assets")).expect("mkdir");
    fs::write(dir.join("assets/a.png"), b"png").expect("write");
    fs::write(dir.join("assets/f.ttf"), b"ttf").expect("write");
    dir.canonicalize().expect("canon")
}

fn base() -> serde_json::Value {
    json!({
        "version": 1, "width": 320, "height": 240, "fps": 30, "duration": 2,
        "background": "#101010",
        "assets": {
            "img": {"type": "image", "src": "assets/a.png"},
            "sans": {"type": "font", "src": "assets/f.ttf", "family": "Demo Sans"}
        },
        "layers": [
            {"id": "r", "type": "rect", "x": 10, "y": 20, "width": 100, "height": 50, "color": "#ff0000"},
            {"id": "i", "type": "image", "asset": "img", "width": 64, "height": 64, "anchor": "center", "fit": "cover"},
            {"id": "t", "type": "text", "text": "Hi", "fontFamily": "Demo Sans", "fontSize": 24, "color": "#ffffff",
             "start": 0.5, "end": 1.5,
             "animations": [{"property": "opacity", "keyframes": [
                {"time": 0.5, "value": 0, "easing": "easeInQuad"}, {"time": 1.5, "value": 1}]}]}
        ]
    })
}

fn compile(v: &serde_json::Value, root: &Path) -> Result<CompiledScene, LoadError> {
    compile_composition(&v.to_string(), root, &Limits::default())
}

fn issues(r: Result<CompiledScene, LoadError>) -> Vec<Issue> {
    match r {
        Err(LoadError::Invalid(i)) => i,
        other => panic!("expected Invalid, got {other:?}"),
    }
}

fn has(issues: &[Issue], path: &str, needle: &str) -> bool {
    issues
        .iter()
        .any(|i| i.path == path && i.message.contains(needle))
}

#[test]
fn valid_composition_compiles() {
    let dir = root("valid");
    let s = compile(&base(), &dir).expect("valid");
    assert_eq!(s.frame_count, 60);
    assert_eq!((s.size.width(), s.size.height()), (320, 240));
    assert_eq!(s.nodes.len(), 3);
    assert_eq!(s.images[0].path, dir.join("assets/a.png"));
    assert_eq!(s.fonts[0].family, "Demo Sans");
    let r = &s.nodes[0];
    assert_eq!(r.anchor, Anchor::TopLeft);
    assert_eq!(
        r.state_at(0.0),
        NodeState {
            x: 10.0,
            y: 20.0,
            scale_x: 1.0,
            scale_y: 1.0,
            scale_z: 1.0,
            rotation: 0.0,
            rotation_y: 0.0,
            perspective: crate::compile::DEFAULT_PERSPECTIVE,
            three_d: false,
            z: 0.0,
            rotation_x: 0.0,
            opacity: 1.0
        }
    );
    assert_eq!((r.first_frame, r.end_frame), (0, 60));
    let t = &s.nodes[2];
    assert_eq!((t.first_frame, t.end_frame), (15, 45));
    assert!(!t.is_visible(14) && t.is_visible(15) && t.is_visible(44) && !t.is_visible(45));
    assert_eq!(t.state_at(1.0).opacity, 0.25);
    assert_eq!(t.state_at(0.0).opacity, 0.0);
    assert_eq!(t.state_at(2.0).opacity, 1.0);
}

#[test]
fn parse_errors_carry_json_path() {
    let dir = root("parse");
    let mut v = base();
    v["layers"][1]["bogus"] = json!(1);
    match compile(&v, &dir) {
        Err(LoadError::Parse { path, message }) => {
            assert!(path.starts_with("$.layers[1]"), "{path}");
            assert!(message.contains("bogus"), "{message}");
        }
        other => panic!("{other:?}"),
    }
    let mut v = base();
    v["fps"] = json!("30");
    assert!(matches!(compile(&v, &dir), Err(LoadError::Parse { path, .. }) if path == "$.fps"));
    assert!(matches!(
        compile_composition("{not json", &dir, &Limits::default()),
        Err(LoadError::Parse { .. })
    ));
}

#[test]
fn unsupported_version() {
    let dir = root("version");
    let mut v = base();
    v["version"] = json!(2);
    assert!(has(
        &issues(compile(&v, &dir)),
        "$.version",
        "unsupported version 2"
    ));
}

#[test]
fn semantic_errors_are_collected() {
    let dir = root("semantic");
    let mut v = base();
    v["width"] = json!(5000);
    v["background"] = json!("#10101080");
    v["layers"][1]["id"] = json!("r");
    v["layers"][0]["color"] = json!("red");
    v["layers"][0]["opacity"] = json!(1.5);
    v["layers"][0]["asset"] = json!("img");
    v["layers"][2]["fontFamily"] = json!("Comic");
    let i = issues(compile(&v, &dir));
    assert!(has(&i, "$.width", "4096"), "{i:?}");
    assert!(has(&i, "$.background", "opaque"));
    assert!(has(&i, "$.layers[1].id", "duplicate"));
    assert!(has(&i, "$.layers[0].color", "invalid color"));
    assert!(has(&i, "$.layers[0].opacity", "out of range"));
    assert!(has(&i, "$.layers[0].asset", "not allowed on rect"));
    assert!(has(&i, "$.layers[2].fontFamily", "not registered"));
    assert!(i.iter().all(|x| x.kind == IssueKind::Invalid));
}

#[test]
fn track_errors() {
    let dir = root("tracks");
    let mut v = base();
    v["layers"][0]["animations"] = json!([
        {"property": "x", "keyframes": [{"time": 1, "value": 0}, {"time": 1, "value": 5}]},
        {"property": "opacity", "keyframes": [{"time": 0, "value": 0}]},
        {"property": "opacity", "keyframes": [{"time": 0, "value": 1}]},
        {"property": "scale", "keyframes": []}
    ]);
    let i = issues(compile(&v, &dir));
    assert!(
        has(
            &i,
            "$.layers[0].animations[0].keyframes[1].time",
            "strictly increasing"
        ),
        "{i:?}"
    );
    assert!(has(
        &i,
        "$.layers[0].animations[2].property",
        "duplicate track"
    ));
    assert!(has(
        &i,
        "$.layers[0].animations[3].keyframes",
        "at least one"
    ));
    // static x plus x track
    let mut v = base();
    v["layers"][0]["animations"] =
        json!([{"property": "x", "keyframes": [{"time": 0, "value": 0}]}]);
    assert!(has(
        &issues(compile(&v, &dir)),
        "$.layers[0].x",
        "both a static value"
    ));
    // unknown property is a parse error
    let mut v = base();
    v["layers"][0]["animations"] =
        json!([{"property": "skewX", "keyframes": [{"time": 0, "value": 0}]}]);
    assert!(matches!(compile(&v, &dir), Err(LoadError::Parse { .. })));
}

#[test]
fn required_fields_and_text_rules() {
    let dir = root("required");
    let mut v = base();
    v["layers"][0].as_object_mut().expect("obj").remove("width");
    v["layers"][2]["text"] = json!("tab\there");
    v["layers"][2]["start"] = json!(1.5);
    let i = issues(compile(&v, &dir));
    assert!(has(&i, "$.layers[0]", "require `width`"), "{i:?}");
    assert!(has(&i, "$.layers[2].text", "U+0009"));
    // Line breaks are allowed (multiline text).
    let mut ok = base();
    ok["layers"][2]["text"] = json!("line1\nline2");
    assert!(compile(&ok, &dir).is_ok());
    assert!(has(&i, "$.layers[2].end", "greater than start"));
}

#[test]
fn asset_errors_are_classified() {
    let dir = root("assets");
    let mut v = base();
    v["assets"]["img"]["src"] = json!("assets/missing.png");
    let r = compile(&v, &dir);
    assert!(
        matches!(&r, Err(e) if e.is_asset_error()),
        "missing file must be a pure asset error: {r:?}"
    );
    let i = issues(r);
    assert!(i
        .iter()
        .any(|x| x.kind == IssueKind::Asset && x.path == "$.assets.img.src"));

    let mut v = base();
    v["assets"]["sans"]["src"] = json!("../../etc/passwd");
    let r = compile(&v, &dir);
    assert!(matches!(&r, Err(e) if e.is_asset_error()), "{r:?}");

    let mut v = base();
    v["assets"]["img"]["src"] = json!("https://example.test/a.png");
    assert!(has(
        &issues(compile(&v, &dir)),
        "$.assets.img.src",
        "local relative"
    ));

    // Referencing an undeclared asset is invalid input, not an asset error.
    let mut v = base();
    v["layers"][1]["asset"] = json!("nope");
    let r = compile(&v, &dir);
    assert!(matches!(&r, Err(e) if !e.is_asset_error()));
    assert!(has(&issues(r), "$.layers[1].asset", "unknown image asset"));
}

#[test]
fn limits_are_enforced() {
    let dir = root("limits");
    let mut v = base();
    v["duration"] = json!(301);
    assert!(has(
        &issues(compile(&v, &dir)),
        "$.duration",
        "out of range"
    ));
    let mut v = base();
    v["duration"] = json!(1e-9);
    assert!(has(
        &issues(compile(&v, &dir)),
        "$.duration",
        "shorter than one frame"
    ));
    let limits = Limits {
        max_nodes: 2,
        ..Limits::default()
    };
    assert!(
        matches!(compile_composition(&base().to_string(), &dir, &limits), Err(LoadError::Invalid(i)) if has(&i, "$.layers", "exceeds limit"))
    );
}

#[test]
fn groups_compile_with_inherited_visibility_and_indices() {
    let dir = root("groups");
    let mut v = base();
    v["layers"] = json!([
        {"id": "g", "type": "group", "x": 100, "rotation": 45, "opacity": 0.5, "start": 0.5, "end": 1.5,
         "children": [
            {"id": "c1", "type": "rect", "width": 10, "height": 10, "color": "#ffffff"},
            {"id": "inner", "type": "group", "start": 1.0, "children": [
                {"id": "c2", "type": "rect", "width": 10, "height": 10, "color": "#ffffff", "end": 1.2}
            ]}
         ]},
        {"id": "after", "type": "rect", "width": 1, "height": 1, "color": "#000000",
         "animations": [{"property": "rotation", "keyframes": [{"time": 0, "value": -90}, {"time": 1, "value": 90}]}]}
    ]);
    let s = compile(&v, &dir).expect("valid");
    assert_eq!(s.node_count, 5);
    let mut order = Vec::new();
    s.visit(&mut |n| order.push((n.index, n.id.clone(), n.first_frame, n.end_frame)));
    assert_eq!(
        order,
        vec![
            (0, "g".into(), 15, 45),
            (1, "c1".into(), 15, 45),    // inherits parent range
            (2, "inner".into(), 30, 45), // own start 1.0 ∩ parent
            (3, "c2".into(), 30, 36),    // own end 1.2 ∩ ancestors
            (4, "after".into(), 0, 60),
        ]
    );
    assert_eq!(s.nodes[0].state_at(0.0).rotation, 45.0);
    assert_eq!(s.nodes[1].state_at(0.5).rotation, 0.0);
}

#[test]
fn group_rules() {
    let dir = root("group-rules");
    let mut v = base();
    v["layers"] = json!([
        {"id": "g", "type": "group", "anchor": "center", "children": [
            {"id": "dup", "type": "rect", "width": 1, "height": 1, "color": "#000000"}]},
        {"id": "dup", "type": "rect", "width": 1, "height": 1, "color": "#000000", "children": []},
        {"id": "g2", "type": "group"}
    ]);
    let i = issues(compile(&v, &dir));
    assert!(has(&i, "$.layers[0].anchor", "not allowed"), "{i:?}");
    assert!(
        has(&i, "$.layers[1].id", "duplicate"),
        "ids are unique across nesting levels"
    );
    assert!(has(&i, "$.layers[1].children", "not allowed on rect"));
    assert!(has(&i, "$.layers[2]", "require `children`"));
}

#[test]
fn nesting_depth_and_total_node_limits() {
    let dir = root("depth");
    fn nest(depth: usize) -> serde_json::Value {
        let mut node = json!({"id": format!("leaf{depth}"), "type": "rect", "width": 1, "height": 1, "color": "#000000"});
        for d in 0..depth {
            node = json!({"id": format!("g{d}"), "type": "group", "children": [node]});
        }
        node
    }
    let mut v = base();
    v["layers"] = json!([nest(31)]); // 31 groups + leaf = depth 32: allowed
    assert!(compile(&v, &dir).is_ok());
    v["layers"] = json!([nest(32)]);
    assert!(issues(compile(&v, &dir))
        .iter()
        .any(|i| i.message.contains("nesting depth")));
    let limits = Limits {
        max_nodes: 4,
        ..Limits::default()
    };
    v["layers"] = json!([nest(4)]); // 5 nodes total
    assert!(matches!(compile_composition(&v.to_string(), &dir, &limits),
        Err(LoadError::Invalid(i)) if has(&i, "$.layers", "including nested")));
}

#[test]
fn integral_floats_are_integers() {
    let dir = root("integral");
    let mut v = base();
    v["version"] = json!(1.0);
    v["width"] = json!(320.0);
    v["fps"] = json!(30.0);
    assert!(compile(&v, &dir).is_ok());
    v["fps"] = json!(29.97);
    assert!(matches!(compile(&v, &dir), Err(LoadError::Parse { path, .. }) if path == "$.fps"));
}

#[test]
fn audio_tracks_compile_and_validate() {
    let dir = root("audio");
    fs::write(dir.join("assets/a.wav"), b"wav").expect("write");
    let mut v = base();
    v["assets"]["music"] = json!({"type": "audio", "src": "assets/a.wav"});
    v["audio"] = json!([
        {"asset": "music"},
        {"asset": "music", "start": 0.5, "trimStart": 1.25, "duration": 0.75, "gainDb": -6}
    ]);
    let s = compile(&v, &dir).expect("valid");
    assert_eq!(s.audio.len(), 2);
    assert_eq!(
        s.audio[1],
        AudioClip {
            asset_id: "music".into(),
            path: dir.join("assets/a.wav"),
            start: 0.5,
            trim_start: 1.25,
            duration: Some(0.75),
            gain_db: -6.0,
            fade_in: 0.0,
            fade_out: 0.0,
        }
    );
    assert_eq!(
        (
            s.audio[0].start,
            s.audio[0].trim_start,
            s.audio[0].duration,
            s.audio[0].gain_db
        ),
        (0.0, 0.0, None, 0.0)
    );

    v["audio"] = json!([
        {"asset": "nope"},
        {"asset": "img"},
        {"asset": "music", "start": 2},
        {"asset": "music", "start": -1},
        {"asset": "music", "trimStart": -0.1},
        {"asset": "music", "duration": 0},
        {"asset": "music", "gainDb": 30}
    ]);
    let i = issues(compile(&v, &dir));
    assert!(has(&i, "$.audio[0].asset", "unknown audio asset"), "{i:?}");
    assert!(has(&i, "$.audio[1].asset", "unknown audio asset"), "{i:?}"); // an image is not audio
    assert!(
        has(&i, "$.audio[2].start", "not before the composition end"),
        "{i:?}"
    );
    assert!(has(&i, "$.audio[3].start", ">= 0"), "{i:?}");
    assert!(has(&i, "$.audio[4].trimStart", ">= 0"), "{i:?}");
    assert!(has(&i, "$.audio[5].duration", "> 0"), "{i:?}");
    assert!(has(&i, "$.audio[6].gainDb", "-60..=24"), "{i:?}");

    // Missing file: one asset error, no extra track error.
    v["assets"]["music"] = json!({"type": "audio", "src": "assets/missing.wav"});
    v["audio"] = json!([{"asset": "music"}]);
    let i = issues(compile(&v, &dir));
    assert_eq!(i.len(), 1, "{i:?}");
    assert!(matches!(i[0].kind, IssueKind::Asset), "{i:?}");

    v["assets"]["music"] = json!({"type": "audio", "src": "assets/a.wav"});
    v["audio"] = json!(vec![json!({"asset": "music"}); 65]);
    assert!(has(
        &issues(compile(&v, &dir)),
        "$.audio",
        "exceeds limit 64"
    ));
    // Fades: within the playing time (duration, else composition end).
    v["audio"] = json!([{"asset": "music", "duration": 1, "fadeIn": 0.4, "fadeOut": 0.6}]);
    let s = compile(&v, &dir).expect("fades fit exactly");
    assert_eq!((s.audio[0].fade_in, s.audio[0].fade_out), (0.4, 0.6));
    v["audio"] = json!([{"asset": "music", "duration": 1, "fadeIn": 0.5, "fadeOut": 0.6}]);
    assert!(has(
        &issues(compile(&v, &dir)),
        "$.audio[0].fadeOut",
        "exceed"
    ));
    v["audio"] = json!([{"asset": "music", "fadeIn": -1}]);
    assert!(has(&issues(compile(&v, &dir)), "$.audio[0].fadeIn", ">= 0"));
    v["audio"] = json!([{"asset": "music", "loop": true}]);
    assert!(matches!(compile(&v, &dir), Err(LoadError::Parse { .. })));
}
