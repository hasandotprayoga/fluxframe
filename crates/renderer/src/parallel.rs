//! Bounded parallel rendering with in-order delivery (PRD architecture §4, P1).
//!
//! `workers` threads each own a [`SkiaCpuRenderer`] (Skia surfaces are not
//! shared). Frames are claimed in increasing index order, but a worker may only
//! start frame `f` while `f < written + max_in_flight`, so at most
//! `max_in_flight` frame buffers exist at any time (they are pooled and
//! reused). The calling thread reorders finished frames by index and passes
//! them to `sink` in order. This is the only consumer, so the encoder always
//! sees frames 0, 1, 2, … . A sink error, render error or `cancel` stops all
//! workers promptly; no frame is delivered out of order or twice.
//!
//! Each frame is still a pure function of (scene, index), so the output is
//! pixel-identical to serial rendering for any worker count.

use std::{
    collections::BTreeMap,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Condvar, Mutex,
    },
    time::{Duration, Instant},
};

use fluxframe_core::{CompiledScene, Limits, VideoSourceFactory};
use thiserror::Error;

use crate::{CacheStats, RenderError, SetupError, SkiaCpuRenderer};

/// Hard cap on render threads.
pub const MAX_WORKERS: u32 = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ParallelConfig {
    /// Render threads (1..=MAX_WORKERS).
    pub workers: u32,
    /// Frame buffers in flight (rendering or waiting to be written), ≥ workers.
    pub max_in_flight: usize,
}

impl ParallelConfig {
    /// `2 × workers` buffers, reduced to fit `buffer_budget_bytes` (at least
    /// `workers`, so every worker can make progress).
    pub fn new(workers: u32, frame_bytes: usize, buffer_budget_bytes: u64) -> Self {
        let w = workers.clamp(1, MAX_WORKERS) as usize;
        let by_budget = (buffer_budget_bytes / frame_bytes.max(1) as u64) as usize;
        Self {
            workers: w as u32,
            max_in_flight: (2 * w).min(by_budget).max(w),
        }
    }
}

#[derive(Debug, Error)]
pub enum PipelineError<E> {
    #[error(transparent)]
    Setup(#[from] SetupError),
    #[error(transparent)]
    Render(#[from] RenderError),
    #[error("{0}")]
    Sink(E),
    #[error("cancelled")]
    Cancelled,
    #[error("render worker {0} stopped unexpectedly")]
    WorkerLost(u32),
}

/// Totals for one pipeline run. Draw and readback are summed over workers
/// (they overlap in time, so they are CPU-ish totals, not wall time).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PipelineStats {
    pub frames: u32,
    pub draw: Duration,
    pub readback: Duration,
    /// Time spent inside `sink` (encoder pipe writes).
    pub sink: Duration,
    /// Time the writer waited for the next in-order frame.
    pub wait: Duration,
    pub peak_in_flight: usize,
    /// Maximum over frames and workers of the estimated offscreen bytes.
    pub offscreen_peak: u64,
    /// Per-worker setup (asset decode etc.), summed over workers.
    pub worker_setup: Duration,
    /// Raster cache counters summed over workers (peak bytes: sum of per-worker peaks).
    pub cache: CacheStats,
}

struct State {
    next_claim: u32,
    written: u32,
    pool: Vec<Vec<u8>>,
    stop: bool,
    /// Max of `next_claim - written` (frames rendering or waiting).
    peak: usize,
}

type Done = Result<(u32, Vec<u8>, crate::FrameStats, u64), (u32, PipelineErrorKind)>;

enum PipelineErrorKind {
    Setup(SetupError),
    Render(RenderError),
}

/// Render all frames of `scene` with `cfg.workers` threads and deliver them in
/// order to `sink`. Every worker builds its own renderer inside its thread
/// (Skia surfaces are thread-affine; `SkiaCpuRenderer` is not `Send`).
pub fn render_ordered<E>(
    scene: &CompiledScene,
    limits: &Limits,
    cfg: ParallelConfig,
    cancel: &AtomicBool,
    sink: impl FnMut(u32, &[u8]) -> Result<(), E>,
) -> Result<PipelineStats, PipelineError<E>> {
    render_ordered_with_videos(scene, limits, cfg, None, cancel, sink)
}

/// [`render_ordered`] for scenes with video layers: every worker builds its
/// own [`fluxframe_core::VideoSource`] from `videos` (decoders are stateful
/// streams, not shared).
pub fn render_ordered_with_videos<E>(
    scene: &CompiledScene,
    limits: &Limits,
    cfg: ParallelConfig,
    videos: Option<&VideoSourceFactory>,
    cancel: &AtomicBool,
    mut sink: impl FnMut(u32, &[u8]) -> Result<(), E>,
) -> Result<PipelineStats, PipelineError<E>> {
    let frame_count = scene.frame_count;
    let frame_bytes = scene.size.rgba_byte_len();
    let k = cfg.max_in_flight.max(cfg.workers as usize).max(1);
    let workers = cfg.workers.clamp(1, MAX_WORKERS);
    let state = Mutex::new(State {
        next_claim: 0,
        written: 0,
        pool: Vec::with_capacity(k),
        stop: false,
        peak: 0,
    });
    let cv = Condvar::new();
    let mut stats = PipelineStats::default();
    let setup_total = Mutex::new(Duration::ZERO);
    let cache_total = Mutex::new(CacheStats::default());
    let (tx, rx) = mpsc::channel::<Done>();

    let result = std::thread::scope(|s| {
        for wi in 0..workers {
            let tx = tx.clone();
            let (state, cv, setup_total, cache_total) = (&state, &cv, &setup_total, &cache_total);
            s.spawn(move || {
                let t = Instant::now();
                let source = match videos.map(|f| f()).transpose() {
                    Ok(s) => s,
                    Err(e) => {
                        let _ = tx.send(Err((
                            wi,
                            PipelineErrorKind::Setup(SetupError::Asset {
                                path: "$.assets".into(),
                                message: e.to_string(),
                            }),
                        )));
                        return;
                    }
                };
                let mut r = match SkiaCpuRenderer::with_videos(scene.clone(), limits, source) {
                    Ok(r) => r,
                    Err(e) => {
                        let _ = tx.send(Err((wi, PipelineErrorKind::Setup(e))));
                        return;
                    }
                };
                if let Ok(mut st) = setup_total.lock() {
                    *st += t.elapsed();
                }
                // The loop exits via `return`; cache counters are added after it.
                let mut work = || {
                    loop {
                        // Claim the next frame once it fits in the in-flight window.
                        let (f, mut buf) = {
                            let Ok(mut st) = state.lock() else { return };
                            loop {
                                if st.stop
                                    || cancel.load(Ordering::Relaxed)
                                    || st.next_claim >= frame_count
                                {
                                    return;
                                }
                                if (st.next_claim as usize) < st.written as usize + k {
                                    break;
                                }
                                st = match cv.wait_timeout(st, Duration::from_millis(50)) {
                                    Ok((g, _)) => g,
                                    Err(_) => return,
                                };
                            }
                            let f = st.next_claim;
                            st.next_claim += 1;
                            st.peak = st.peak.max((st.next_claim - st.written) as usize);
                            let buf = st.pool.pop().unwrap_or_else(|| vec![0u8; frame_bytes]);
                            (f, buf)
                        };
                        let msg = match r.render_frame(f, &mut buf) {
                            Ok(fs) => Ok((f, buf, fs, r.last_offscreen_peak())),
                            Err(e) => Err((f, PipelineErrorKind::Render(e))),
                        };
                        let failed = msg.is_err();
                        if tx.send(msg).is_err() || failed {
                            return;
                        }
                    }
                };
                work();
                if let Ok(mut c) = cache_total.lock() {
                    let st = r.cache_stats();
                    c.hits += st.hits;
                    c.misses += st.misses;
                    c.not_stored += st.not_stored;
                    c.bytes += st.bytes;
                    c.peak_bytes += st.peak_bytes;
                }
            });
        }
        drop(tx);

        // Writer: reorder and deliver in index order.
        let mut pending: BTreeMap<u32, Vec<u8>> = BTreeMap::new();
        let mut written: u32 = 0;
        let stop_all = |state: &Mutex<State>| {
            if let Ok(mut st) = state.lock() {
                st.stop = true;
            }
            cv.notify_all();
        };
        while written < frame_count {
            if cancel.load(Ordering::Relaxed) {
                stop_all(&state);
                return Err(PipelineError::Cancelled);
            }
            let tw = Instant::now();
            let msg = match rx.recv_timeout(Duration::from_millis(50)) {
                Ok(m) => m,
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    stats.wait += tw.elapsed();
                    continue;
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    stop_all(&state);
                    return Err(PipelineError::WorkerLost(0));
                }
            };
            stats.wait += tw.elapsed();
            let (f, buf, fs, peak) = match msg {
                Ok(v) => v,
                Err((_, kind)) => {
                    stop_all(&state);
                    return Err(match kind {
                        PipelineErrorKind::Setup(e) => PipelineError::Setup(e),
                        PipelineErrorKind::Render(e) => PipelineError::Render(e),
                    });
                }
            };
            stats.draw += fs.draw;
            stats.readback += fs.readback;
            stats.offscreen_peak = stats.offscreen_peak.max(peak);
            pending.insert(f, buf);
            while let Some(buf) = pending.remove(&written) {
                let ts = Instant::now();
                let r = sink(written, &buf);
                stats.sink += ts.elapsed();
                if let Err(e) = r {
                    stop_all(&state);
                    return Err(PipelineError::Sink(e));
                }
                written += 1;
                if let Ok(mut st) = state.lock() {
                    st.written = written;
                    st.pool.push(buf);
                }
                cv.notify_all();
            }
        }
        stop_all(&state);
        Ok(())
    });
    result?;
    stats.frames = frame_count;
    stats.peak_in_flight = state.into_inner().map(|s| s.peak).unwrap_or_default();
    stats.worker_setup = setup_total.into_inner().unwrap_or_default();
    stats.cache = cache_total.into_inner().unwrap_or_default();
    Ok(stats)
}
