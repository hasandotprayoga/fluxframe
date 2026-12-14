//! Golden snapshots (PRD §9): every valid fixture in packages/schema/fixtures
//! is rendered at its first, middle and last frame and compared pixel-exactly
//! with PNGs in packages/schema/fixtures/golden/<os>-<arch>/.
//!
//! Exact equality is only expected for the same backend, fonts, assets and
//! build on the same platform. Regenerate (after reviewing the change!) with:
//!   FLUXFRAME_UPDATE_GOLDEN=1 cargo test -p fluxframe-renderer --test golden

use std::path::{Path, PathBuf};

use fluxframe_core::{load_composition, Limits};
use fluxframe_renderer::{encode_png, SkiaCpuRenderer};
use skia_safe::{images, AlphaType, ColorType, Data, ImageInfo};

fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../packages/schema/fixtures")
}

fn golden_dir() -> PathBuf {
    fixtures().join("golden").join(format!(
        "{}-{}",
        std::env::consts::OS,
        std::env::consts::ARCH
    ))
}

fn valid_fixtures() -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(fixtures().join("valid"))
        .expect("valid dir")
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
        .collect();
    v.sort();
    assert!(v.len() >= 8, "expected the valid fixture suite");
    v
}

fn decode_png(path: &Path) -> Option<(i32, i32, Vec<u8>)> {
    let bytes = std::fs::read(path).ok()?;
    let image = images::deferred_from_encoded_data(Data::new_copy(&bytes), None)?;
    let (w, h) = (image.width(), image.height());
    let info = ImageInfo::new((w, h), ColorType::RGBA8888, AlphaType::Unpremul, None);
    let mut px = vec![0u8; (w * h * 4) as usize];
    image
        .read_pixels(
            &info,
            &mut px,
            (w * 4) as usize,
            (0, 0),
            skia_safe::image::CachingHint::Disallow,
        )
        .then_some((w, h, px))
}

#[test]
fn golden_frames_match() {
    let update = std::env::var_os("FLUXFRAME_UPDATE_GOLDEN").is_some();
    let dir = golden_dir();
    if update {
        std::fs::create_dir_all(&dir).expect("mkdir golden");
    } else if !dir.is_dir() {
        // Goldens are pixel-exact per platform; a platform without a golden
        // set (e.g. Linux CI before its first reviewed set) is skipped loudly.
        // Determinism and cross-path equality are still covered by other tests.
        // Set FLUXFRAME_REQUIRE_GOLDEN=1 to turn this into a failure.
        let msg = format!("no golden set for this platform: {}", dir.display());
        assert!(
            std::env::var_os("FLUXFRAME_REQUIRE_GOLDEN").is_none(),
            "{msg}"
        );
        eprintln!("SKIPPED golden comparison: {msg}");
        return;
    }
    let mut failures = Vec::new();
    let mut checked = 0;
    for fixture in valid_fixtures() {
        let name = fixture
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("?")
            .to_owned();
        let scene = load_composition(&fixture, &Limits::default()).expect("valid fixture");
        let size = scene.size;
        let n = scene.frame_count;
        let mut r = SkiaCpuRenderer::new(scene, &Limits::default()).expect("renderer");
        let mut frames = vec![0, n / 2, n - 1];
        frames.dedup();
        for f in frames {
            let mut buf = vec![0u8; size.rgba_byte_len()];
            r.render_frame(f, &mut buf).expect("render");
            let golden = dir.join(format!("{name}.f{f:04}.png"));
            if update {
                std::fs::write(&golden, encode_png(size, &buf).expect("png"))
                    .expect("write golden");
                continue;
            }
            checked += 1;
            match decode_png(&golden) {
                None => failures.push(format!(
                    "{}: missing golden (see module docs to generate)",
                    golden.display()
                )),
                Some((w, h, _)) if (w as u32, h as u32) != (size.width(), size.height()) => {
                    failures.push(format!("{}: golden is {w}x{h}", golden.display()))
                }
                Some((_, _, px)) if px != buf => {
                    let diff = px
                        .chunks_exact(4)
                        .zip(buf.chunks_exact(4))
                        .filter(|(a, b)| a != b)
                        .count();
                    let max = px
                        .iter()
                        .zip(&buf)
                        .map(|(a, b)| a.abs_diff(*b))
                        .max()
                        .unwrap_or(0);
                    let actual = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
                        .join(format!("{name}.f{f:04}.actual.png"));
                    let _ = std::fs::write(&actual, encode_png(size, &buf).unwrap_or_default());
                    failures.push(format!(
                        "{name} frame {f}: {diff} pixels differ (max channel delta {max}); actual written to {}",
                        actual.display()
                    ));
                }
                Some(_) => {}
            }
        }
    }
    assert!(update || checked > 0);
    assert!(
        failures.is_empty(),
        "golden mismatches:\n{}",
        failures.join("\n")
    );
}

#[test]
fn every_valid_fixture_supports_random_access() {
    for fixture in valid_fixtures() {
        let scene = load_composition(&fixture, &Limits::default()).expect("valid fixture");
        let n = scene.frame_count;
        let len = scene.size.rgba_byte_len();
        let mut seq_r = SkiaCpuRenderer::new(scene.clone(), &Limits::default()).expect("renderer");
        let mut rnd_r = SkiaCpuRenderer::new(scene, &Limits::default()).expect("renderer");
        let mut seq = Vec::with_capacity(n as usize);
        for i in 0..n {
            let mut b = vec![0u8; len];
            seq_r.render_frame(i, &mut b).expect("render");
            seq.push(b);
        }
        // Deterministic permutation: reverse, then stride 7.
        let order: Vec<u32> = (0..n)
            .rev()
            .chain((0..n).map(|i| (i * 7 + 3) % n))
            .collect();
        for i in order {
            let mut b = vec![0u8; len];
            rnd_r.render_frame(i, &mut b).expect("render");
            assert!(
                b == seq[i as usize],
                "{}: frame {i} differs between orders",
                fixture.display()
            );
        }
    }
}
