//! Runs the shared timing-helper contract cases
//! (`packages/schema/fixtures/helpers/cases.json`). Comparisons are exact
//! (bit-identical f64), because the contract specifies the arithmetic.

use serde_json::Value;

use super::*;
use crate::schema::{KeyValueDef, KeyframeDef};

const CASES: &str = include_str!("../../../../packages/schema/fixtures/helpers/cases.json");

fn kfs(v: &Value) -> Vec<Keyframe> {
    let defs: Vec<KeyframeDef> = serde_json::from_value(v.clone()).expect("keyframes");
    defs.into_iter()
        .map(|k| Keyframe {
            time: k.time,
            value: match k.value {
                KeyValueDef::Number(v) => v,
                KeyValueDef::Color(c) => panic!("helper fixtures are numeric, got {c:?}"),
            },
            easing: k.easing.map(|e| e.to_easing()).unwrap_or_default(),
        })
        .collect()
}

fn clip(v: &Value) -> Result<Clip, HelperError> {
    Clip::new(kfs(v))
}

fn same(a: &[Keyframe], b: &[Keyframe]) -> bool {
    // Debug formatting of f64 is shortest-roundtrip, so equal strings mean equal bits.
    format!("{a:?}") == format!("{b:?}")
}

fn run(case: &Value) -> Result<Value, HelperError> {
    let max = case["max"].as_u64().unwrap_or(100_000) as usize;
    let num = |k: &str| case[k].as_f64().unwrap_or(0.0);
    let count = case["count"].as_u64().unwrap_or(1) as u32;
    let as_json = |ks: &[Keyframe]| Value::String(format!("{ks:?}"));
    Ok(match case["op"].as_str().expect("op") {
        "sequence" => {
            let clips = case["clips"]
                .as_array()
                .expect("clips")
                .iter()
                .map(clip)
                .collect::<Result<Vec<_>, _>>()?;
            as_json(sequence(&clips, num("gap"), max)?.keyframes())
        }
        "reverse" => as_json(reverse(&clip(&case["clip"])?)?.keyframes()),
        "repeat" => {
            let yoyo = case["yoyo"].as_bool().unwrap_or(false);
            as_json(repeat(&clip(&case["clip"])?, count, yoyo, max)?.keyframes())
        }
        "stagger" => {
            let tracks = stagger(&clip(&case["clip"])?, count, num("delay"), num("each"))?;
            Value::Array(tracks.iter().map(|t| as_json(t)).collect())
        }
        "parallel" => {
            let tracks = case["tracks"]
                .as_array()
                .expect("tracks")
                .iter()
                .map(|t| (t[0].as_str().expect("prop").to_string(), kfs(&t[1])))
                .collect();
            let map = parallel(tracks)?;
            Value::Array(
                map.iter()
                    .map(|(p, ks)| Value::Array(vec![p.clone().into(), as_json(ks)]))
                    .collect(),
            )
        }
        other => panic!("unknown op {other}"),
    })
}

fn expected(case: &Value) -> Value {
    let e = &case["expect"];
    match case["op"].as_str() {
        Some("stagger") => Value::Array(
            e.as_array()
                .expect("tracks")
                .iter()
                .map(|t| format!("{:?}", kfs(t)).into())
                .collect(),
        ),
        Some("parallel") => Value::Array(
            e.as_array()
                .expect("pairs")
                .iter()
                .map(|p| Value::Array(vec![p[0].clone(), format!("{:?}", kfs(&p[1])).into()]))
                .collect(),
        ),
        _ => format!("{:?}", kfs(e)).into(),
    }
}

#[test]
fn contract_cases() {
    let doc: Value = serde_json::from_str(CASES).expect("cases.json");
    let cases = doc["cases"].as_array().expect("cases");
    assert!(cases.len() >= 15, "contract suite shrank: {}", cases.len());
    let mut failures = Vec::new();
    for case in cases {
        let name = case["name"].as_str().expect("name");
        let got = run(case);
        match (case.get("error").and_then(Value::as_str), got) {
            (Some(code), Err(e)) if e.code() == code => {}
            (Some(code), other) => {
                failures.push(format!("{name}: expected error {code}, got {other:?}"))
            }
            (None, Ok(v)) if v == expected(case) => {}
            (None, other) => failures.push(format!(
                "{name}: expected {}, got {other:?}",
                expected(case)
            )),
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn reversed_track_samples_mirror_original() {
    let c = Clip::new(vec![
        Keyframe {
            time: 0.0,
            value: 0.0,
            easing: Easing::EaseInQuad,
        },
        Keyframe {
            time: 0.7,
            value: 40.0,
            easing: Easing::CubicBezier {
                x1: 0.3,
                y1: 1.4,
                x2: 0.6,
                y2: 1.0,
            },
        },
        Keyframe {
            time: 2.0,
            value: 10.0,
            easing: Easing::Linear,
        },
    ])
    .expect("clip");
    let r = reverse(&c).expect("reverse");
    let (a, b) = (
        crate::timeline::Track::new(c.keyframes().to_vec()).expect("track"),
        crate::timeline::Track::new(r.keyframes().to_vec()).expect("track"),
    );
    for i in 0..=200 {
        let t = 2.0 * f64::from(i) / 200.0;
        assert!((b.sample(t) - a.sample(2.0 - t)).abs() < 1e-9, "t={t}");
    }
    assert!(
        same(reverse(&r).expect("twice").keyframes(), c.keyframes()) || {
            // Named easings come back as equivalent Béziers; compare by sampling.
            let rr = crate::timeline::Track::new(reverse(&r).expect("twice").keyframes().to_vec())
                .expect("track");
            (0..=100).all(|i| {
                (rr.sample(f64::from(i) / 50.0) - a.sample(f64::from(i) / 50.0)).abs() < 1e-9
            })
        }
    );
}

#[test]
fn canonical_fixture_is_helper_output() {
    const FIXTURE: &str =
        include_str!("../../../../packages/schema/fixtures/valid/helpers-yoyo-stagger.json");
    let doc: Value = serde_json::from_str(FIXTURE).expect("fixture");
    let clip = Clip::new(vec![
        Keyframe {
            time: 0.0,
            value: 100.0,
            easing: Easing::EaseOutCubic,
        },
        Keyframe {
            time: 0.3,
            value: 20.0,
            easing: Easing::Linear,
        },
    ])
    .expect("clip");
    let looped = repeat(&clip, 3, true, 1000).expect("repeat");
    let tracks = stagger(&looped, 3, 0.0, 0.1).expect("stagger");
    let layers = doc["layers"].as_array().expect("layers");
    assert_eq!(layers.len(), tracks.len());
    for (layer, want) in layers.iter().zip(&tracks) {
        let got = kfs(&layer["animations"][0]["keyframes"]);
        assert!(same(&got, want), "{}: {got:?} != {want:?}", layer["id"]);
    }
}
