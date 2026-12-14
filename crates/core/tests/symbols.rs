//! Group C: symbols and `use` instances compile to groups with prefixed ids
//! and shifted times; expansion is bounded by the layer limit.

use std::time::Instant;

use fluxframe_core::{compile_composition, CompiledScene, Limits, LoadError, Node, NodeKind};
use serde_json::{json, Value};

fn compile(v: &Value) -> Result<CompiledScene, LoadError> {
    compile_composition(&v.to_string(), &std::env::temp_dir(), &Limits::default())
}

fn ids(s: &CompiledScene) -> Vec<String> {
    let mut out = Vec::new();
    s.visit(&mut |n: &Node| out.push(n.id.clone()));
    out
}

#[test]
fn instances_prefix_ids_and_shift_times() {
    let v = json!({"version": 1, "width": 64, "height": 64, "fps": 10, "duration": 4, "background": "#000000",
    "symbols": {"s": {"id": "g", "type": "group", "children": [
        {"id": "r", "type": "rect", "width": 4, "height": 4, "color": "#FFFFFF", "start": 0.5,
         "animations": [{"property": "x", "keyframes": [{"time": 0, "value": 0}, {"time": 1, "value": 10}]}]}]}},
    "layers": [
        {"id": "a", "type": "use", "symbol": "s"},
        {"id": "b", "type": "use", "symbol": "s", "start": 2}
    ]});
    let s = compile(&v).expect("valid");
    // Groups inside a symbol add no prefix; nested instances do ("a/u/x").
    assert_eq!(ids(&s), ["a", "a/g", "a/r", "b", "b/g", "b/r"]);
    let rect = |i: usize| -> &Node {
        let NodeKind::Group { children, .. } = &s.nodes[i].kind else {
            panic!("use is a group")
        };
        let NodeKind::Group { children, .. } = &children[0].kind else {
            panic!("symbol group")
        };
        &children[0]
    };
    // Instance b: symbol time 0 = 2 s, so the rect starts at 2.5 s and its
    // x track runs 2 → 3 s.
    assert_eq!((rect(0).first_frame, rect(1).first_frame), (5, 25));
    assert_eq!(rect(0).state_at(0.5).x, 5.0);
    assert_eq!(rect(1).state_at(2.5).x, 5.0);
}

#[test]
fn exponential_nesting_stops_at_the_layer_limit() {
    // Each symbol uses the next one twice: 2^24 leaves if fully expanded.
    let mut symbols = serde_json::Map::new();
    for i in 0..24 {
        let next = if i == 23 {
            json!([{"id": "r", "type": "rect", "width": 1, "height": 1, "color": "#FFFFFF"}])
        } else {
            json!([{"id": "l", "type": "use", "symbol": format!("s{}", i + 1)},
                   {"id": "r", "type": "use", "symbol": format!("s{}", i + 1)}])
        };
        symbols.insert(
            format!("s{i}"),
            json!({"id": "g", "type": "group", "children": next}),
        );
    }
    let v = json!({"version": 1, "width": 64, "height": 64, "fps": 10, "duration": 1, "background": "#000000",
        "symbols": symbols, "layers": [{"id": "top", "type": "use", "symbol": "s0"}]});
    let t0 = Instant::now();
    let Err(err) = compile(&v) else {
        panic!("too many layers must be rejected")
    };
    assert!(
        t0.elapsed().as_secs() < 5,
        "bounded work: {:?}",
        t0.elapsed()
    );
    let LoadError::Invalid(issues) = err else {
        panic!("{err:?}")
    };
    assert!(
        issues
            .iter()
            .any(|i| i.message.contains("exceeds limit 10000")),
        "{issues:?}"
    );
}

#[test]
fn duplicate_ids_across_instances_are_allowed_but_not_within() {
    let mk = |b_id: &str| {
        json!({"version": 1, "width": 64, "height": 64, "fps": 10, "duration": 1, "background": "#000000",
        "symbols": {"s": {"id": "x", "type": "rect", "width": 1, "height": 1, "color": "#FFFFFF"}},
        "layers": [{"id": "a", "type": "use", "symbol": "s"}, {"id": b_id, "type": "use", "symbol": "s"}]})
    };
    assert!(compile(&mk("b")).is_ok());
    let Err(LoadError::Invalid(issues)) = compile(&mk("a")) else {
        panic!("duplicate use id")
    };
    assert!(
        issues
            .iter()
            .any(|i| i.message.contains("duplicate layer id \"a\"")),
        "{issues:?}"
    );
}
