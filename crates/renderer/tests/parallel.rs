//! M3: workers 1 vs N give identical pre-encode pixels in frame order; the
//! in-flight window is bounded; sink errors and cancellation stop promptly.

mod common;

use std::{
    path::PathBuf,
    sync::atomic::{AtomicBool, Ordering},
};

use fluxframe_core::{load_composition, CompiledScene, Limits};
use fluxframe_renderer::parallel::{
    render_ordered, render_ordered_with_videos, ParallelConfig, PipelineError,
};

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../packages/schema/fixtures/valid")
        .join(name)
        .canonicalize()
        .expect("fixture")
}

fn scene(name: &str) -> CompiledScene {
    load_composition(&fixture(name), &Limits::default()).expect("valid fixture")
}

/// FNV-1a 64 over the frame bytes (no extra dependency).
fn hash(b: &[u8]) -> u64 {
    b.iter().fold(0xcbf29ce484222325u64, |h, &x| {
        (h ^ u64::from(x)).wrapping_mul(0x100000001b3)
    })
}

fn serial(scene: &CompiledScene) -> Vec<u64> {
    let mut r = common::renderer(scene.clone(), &Limits::default());
    let mut buf = vec![0u8; scene.size.rgba_byte_len()];
    (0..scene.frame_count)
        .map(|i| {
            r.render_frame(i, &mut buf).expect("render");
            hash(&buf)
        })
        .collect()
}

fn parallel(scene: &CompiledScene, workers: u32, in_flight: usize) -> (Vec<u64>, usize) {
    let cancel = AtomicBool::new(false);
    let mut order = Vec::new();
    let mut hashes = Vec::new();
    let cfg = ParallelConfig {
        workers,
        max_in_flight: in_flight,
    };
    let videos = common::video_factory(scene);
    let stats = render_ordered_with_videos::<()>(
        scene,
        &Limits::default(),
        cfg,
        videos.as_deref(),
        &cancel,
        |i, b| {
            order.push(i);
            hashes.push(hash(b));
            Ok(())
        },
    )
    .expect("pipeline");
    assert_eq!(
        order,
        (0..scene.frame_count).collect::<Vec<_>>(),
        "frames delivered in order, once"
    );
    assert_eq!(stats.frames, scene.frame_count);
    (hashes, stats.peak_in_flight)
}

#[test]
fn workers_1_and_n_are_pixel_identical_on_every_valid_fixture() {
    let mut names: Vec<String> = std::fs::read_dir(fixture(""))
        .expect("dir")
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.ends_with(".json"))
        .collect();
    names.sort();
    assert!(names.len() >= 20);
    for n in &names {
        let s = scene(n);
        let want = serial(&s);
        for workers in [1, 3, 8] {
            let (got, peak) = parallel(&s, workers, 2 * workers as usize);
            assert_eq!(got, want, "{n}: workers={workers} differs from serial");
            assert!(
                peak <= 2 * workers as usize,
                "{n}: in-flight {peak} over the window"
            );
        }
    }
}

#[test]
fn in_flight_window_is_respected_with_a_slow_sink() {
    // A slow sink makes workers run ahead; they must stop at the window.
    let s = scene("compositing-order.json");
    let cancel = AtomicBool::new(false);
    let cfg = ParallelConfig {
        workers: 4,
        max_in_flight: 5,
    };
    let stats = render_ordered::<()>(&s, &Limits::default(), cfg, &cancel, |_, _| {
        std::thread::sleep(std::time::Duration::from_millis(3));
        Ok(())
    })
    .expect("pipeline");
    assert!(stats.peak_in_flight <= 5, "peak {}", stats.peak_in_flight);
    assert!(
        stats.peak_in_flight >= 4,
        "workers did run ahead: {}",
        stats.peak_in_flight
    );
}

#[test]
fn sink_error_stops_the_pipeline() {
    let s = scene("compositing-order.json");
    let cancel = AtomicBool::new(false);
    let mut delivered = 0;
    let r = render_ordered(
        &s,
        &Limits::default(),
        ParallelConfig {
            workers: 4,
            max_in_flight: 8,
        },
        &cancel,
        |i, _| {
            delivered += 1;
            if i == 5 {
                Err("disk full")
            } else {
                Ok(())
            }
        },
    );
    assert!(matches!(r, Err(PipelineError::Sink("disk full"))));
    assert_eq!(delivered, 6, "nothing is delivered after the failing frame");
}

#[test]
fn cancel_stops_the_pipeline() {
    let s = scene("compositing-order.json");
    let cancel = AtomicBool::new(false);
    let r = render_ordered::<()>(
        &s,
        &Limits::default(),
        ParallelConfig {
            workers: 4,
            max_in_flight: 8,
        },
        &cancel,
        |i, _| {
            if i == 3 {
                cancel.store(true, Ordering::SeqCst);
            }
            Ok(())
        },
    );
    assert!(matches!(r, Err(PipelineError::Cancelled)));
}

#[test]
fn config_respects_buffer_budget() {
    let frame = 1080 * 1920 * 4;
    assert_eq!(ParallelConfig::new(4, frame, u64::MAX).max_in_flight, 8);
    assert_eq!(
        ParallelConfig::new(4, frame, 6 * frame as u64).max_in_flight,
        6
    );
    assert_eq!(
        ParallelConfig::new(4, frame, 1).max_in_flight,
        4,
        "never below workers"
    );
    assert_eq!(ParallelConfig::new(500, frame, u64::MAX).workers, 64);
}
