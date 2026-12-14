//! `fluxframe` command line interface.
//!
//! Exit codes: 0 success, 1 output/IO error (e.g. output exists without
//! --force), 2 invalid input or usage, 3 asset error, 4 render error,
//! 5 encoder error (FFmpeg/ffprobe missing, failed or output validation),
//! 130 interrupted (SIGINT).

mod output;

use std::{
    path::{Path, PathBuf},
    process::ExitCode,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

use clap::{Parser, Subcommand};
use fluxframe_core::{
    load_composition, CompiledScene, Limits, LoadError, VideoSource, VideoSourceFactory,
};
use fluxframe_encoder::{
    probe, probe_audio_asset, probe_audio_stream, verify, verify_audio,
    video::{probe_video, SharedVideoDecoders},
    AudioInput, AudioPlan, EncodeError, EncoderConfig, FfmpegEncoder, ProbeInfo,
};
use fluxframe_renderer::{
    encode_png,
    parallel::{render_ordered_with_videos, ParallelConfig, PipelineError, MAX_WORKERS},
    RenderError, SetupError, SkiaCpuRenderer,
};
use output::{check_writable, TempOutput};
use serde::Serialize;
use thiserror::Error;

static INTERRUPTED: AtomicBool = AtomicBool::new(false);

/// Bound on pipeline frame buffers (workers > 1): 2 x workers frames, fewer if
/// they would exceed this.
const FRAME_BUFFER_BUDGET: u64 = 512 * 1024 * 1024;

#[derive(Parser)]
#[command(
    name = "fluxframe",
    version,
    about = "Browserless 2D motion graphics renderer"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Validate a composition, including assets and fonts.
    Validate {
        composition: PathBuf,
        /// Used only to probe video assets.
        #[arg(long, default_value = "ffprobe")]
        ffprobe_path: PathBuf,
    },
    /// Render a single frame to PNG.
    Frame {
        composition: PathBuf,
        /// Zero-based frame index.
        #[arg(long)]
        frame: u32,
        #[arg(short, long)]
        output: PathBuf,
        /// Replace an existing output file.
        #[arg(long)]
        force: bool,
        /// Used only to decode video layers.
        #[arg(long, default_value = "ffmpeg")]
        ffmpeg_path: PathBuf,
        /// Used only to probe video assets.
        #[arg(long, default_value = "ffprobe")]
        ffprobe_path: PathBuf,
    },
    /// Render an H.264 MP4 (with AAC audio if the composition has audio).
    Render {
        composition: PathBuf,
        #[arg(short, long)]
        output: PathBuf,
        /// Render threads (1 = serial reference path; 2..=64 = bounded parallel
        /// pipeline with in-order delivery; output is pixel-identical).
        /// Default: min(4, available CPU threads).
        #[arg(long)]
        workers: Option<u32>,
        /// x264 preset.
        #[arg(long, default_value = "fast")]
        preset: String,
        /// x264 constant rate factor (0-51).
        #[arg(long, default_value_t = 20)]
        crf: u8,
        /// Write machine-readable timing statistics as JSON.
        #[arg(long)]
        stats_json: Option<PathBuf>,
        /// Replace existing output (and stats) files.
        #[arg(long)]
        force: bool,
        #[arg(long, default_value = "ffmpeg")]
        ffmpeg_path: PathBuf,
        #[arg(long, default_value = "ffprobe")]
        ffprobe_path: PathBuf,
    },
}

#[derive(Debug, Error)]
enum CliError {
    #[error("{0}")]
    Invalid(String),
    #[error("{0}")]
    Load(#[from] LoadError),
    #[error("{0}")]
    Setup(#[from] SetupError),
    #[error("render error: {0}")]
    Render(#[from] RenderError),
    #[error("encoder error: {0}")]
    Encode(#[from] EncodeError),
    #[error("{0}")]
    Output(String),
    #[error("audio asset error: {0}")]
    AudioAsset(String),
    #[error("video asset error: {0}")]
    VideoAsset(String),
    #[error("interrupted; partial output removed")]
    Interrupted,
}

impl CliError {
    fn exit_code(&self) -> u8 {
        match self {
            CliError::Output(_) => 1,
            CliError::Invalid(_) => 2,
            CliError::AudioAsset(_) | CliError::VideoAsset(_) => 3,
            CliError::Load(e) if e.is_asset_error() => 3,
            CliError::Load(LoadError::Io { .. } | LoadError::TooLarge { .. }) => 2,
            CliError::Load(_) => 2,
            CliError::Setup(SetupError::Asset { .. }) => 3,
            CliError::Setup(SetupError::Content { .. }) => 2,
            CliError::Setup(SetupError::SurfaceAllocation { .. }) => 4,
            CliError::Render(_) => 4,
            CliError::Encode(EncodeError::Config(_)) => 2,
            CliError::Encode(_) => 5,
            CliError::Interrupted => 130,
        }
    }
}

/// Default `--workers`: 4 was never slower than 1 in the M3 matrix (0.99× to
/// 2.9×), while 8 was slower on light scenes (ADR 0009). Capped by the CPU.
const DEFAULT_WORKERS: u32 = 4;

fn default_workers() -> u32 {
    let cpus = std::thread::available_parallelism().map_or(1, |n| n.get());
    DEFAULT_WORKERS.min(u32::try_from(cpus).unwrap_or(DEFAULT_WORKERS))
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    if let Err(e) = ctrlc::set_handler(|| INTERRUPTED.store(true, Ordering::SeqCst)) {
        eprintln!("warning: cannot install SIGINT handler: {e}");
    }
    let result = match cli.command {
        Command::Validate {
            composition,
            ffprobe_path,
        } => validate(&composition, &ffprobe_path),
        Command::Frame {
            composition,
            frame,
            output,
            force,
            ffmpeg_path,
            ffprobe_path,
        } => render_png(
            &composition,
            frame,
            &output,
            force,
            &Tools {
                ffmpeg: ffmpeg_path,
                ffprobe: ffprobe_path,
                workers: 1,
            },
        ),
        Command::Render {
            composition,
            output,
            workers,
            preset,
            crf,
            stats_json,
            force,
            ffmpeg_path,
            ffprobe_path,
        } => {
            let workers = workers.unwrap_or_else(default_workers);
            if workers == 0 || workers > MAX_WORKERS {
                Err(CliError::Invalid(format!(
                    "--workers must be between 1 and {MAX_WORKERS} (got {workers})"
                )))
            } else {
                let opts = RenderOptions {
                    workers,
                    preset,
                    crf,
                    force,
                    ffmpeg_path,
                    ffprobe_path,
                };
                render_mp4(&composition, &output, stats_json.as_deref(), &opts)
            }
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::from(e.exit_code())
        }
    }
}

/// External tools for video assets.
struct Tools {
    ffmpeg: PathBuf,
    ffprobe: PathBuf,
    /// Render threads sharing the video decoders (sizes the frame ring).
    workers: u32,
}

/// Probe the scene's video assets and return a per-thread decoder factory
/// (`None` without video layers). Probe failures are asset errors (exit 3).
fn video_factory(
    scene: &CompiledScene,
    tools: &Tools,
) -> Result<Option<Box<VideoSourceFactory>>, CliError> {
    if scene.videos.is_empty() {
        return Ok(None);
    }
    let mut assets = Vec::with_capacity(scene.videos.len());
    for v in &scene.videos {
        let info = probe_video(&tools.ffprobe, &v.path).map_err(|e| match e {
            EncodeError::Probe(msg) => {
                CliError::VideoAsset(format!("$.assets.{}: {msg} ({})", v.id, v.path.display()))
            }
            other => other.into(),
        })?;
        assets.push((v.id.clone(), v.path.clone(), info));
    }
    // Frames in flight are at most 2 x workers (ParallelConfig); 2 more
    // cover motion-blur samples around a frame.
    let ring = 2 * tools.workers as usize + 2;
    let shared = SharedVideoDecoders::new(&tools.ffmpeg, &assets, ring);
    Ok(Some(Box::new(move || {
        Ok(Box::new(shared.handle()) as Box<dyn VideoSource>)
    })))
}

type Loaded = (
    SkiaCpuRenderer,
    Option<Box<VideoSourceFactory>>,
    Duration,
    Duration,
);

fn load(composition: &Path, limits: &Limits, tools: &Tools) -> Result<Loaded, CliError> {
    let t0 = Instant::now();
    let scene = load_composition(composition, limits)?;
    let t1 = Instant::now();
    let factory = video_factory(&scene, tools)?;
    let source = match &factory {
        Some(f) => Some(f().map_err(|e| CliError::VideoAsset(e.to_string()))?),
        None => None,
    };
    let renderer = SkiaCpuRenderer::with_videos(scene, limits, source)?;
    Ok((renderer, factory, t1 - t0, t1.elapsed()))
}

fn validate(composition: &Path, ffprobe: &Path) -> Result<(), CliError> {
    let tools = Tools {
        ffmpeg: PathBuf::from("ffmpeg"),
        ffprobe: ffprobe.to_owned(),
        workers: 1,
    };
    let (r, _, _, _) = load(composition, &Limits::default(), &tools)?;
    let s = r.scene();
    println!(
        "valid: {}x{} @ {} fps, duration {} s, {} frames, {} top-level layers ({} total), {} images, {} fonts, {} svgs, {} videos",
        s.size.width(),
        s.size.height(),
        s.fps,
        s.duration,
        s.frame_count,
        s.nodes.len(),
        s.node_count,
        s.images.len(),
        s.fonts.len(),
        s.svgs.len(),
        s.videos.len()
    );
    Ok(())
}

fn render_png(
    composition: &Path,
    frame: u32,
    output: &Path,
    force: bool,
    tools: &Tools,
) -> Result<(), CliError> {
    check_writable(output, force)?;
    let (mut r, _, _, _) = load(composition, &Limits::default(), tools)?;
    let n = r.scene().frame_count;
    if frame >= n {
        return Err(CliError::Invalid(format!(
            "--frame {frame} is out of range; composition has {n} frames (0..{})",
            n - 1
        )));
    }
    let size = r.scene().size;
    let mut buf = vec![0u8; size.rgba_byte_len()];
    r.render_frame(frame, &mut buf)?;
    let png = encode_png(size, &buf)?;
    let tmp = TempOutput::new(output)?;
    std::fs::write(tmp.path(), &png)
        .map_err(|e| CliError::Output(format!("cannot write {}: {e}", tmp.path().display())))?;
    tmp.commit(force)?;
    eprintln!(
        "wrote {} (frame {frame} of {n}, {}x{})",
        output.display(),
        size.width(),
        size.height()
    );
    Ok(())
}

struct RenderOptions {
    workers: u32,
    preset: String,
    crf: u8,
    force: bool,
    ffmpeg_path: PathBuf,
    ffprobe_path: PathBuf,
}

#[derive(Serialize)]
struct Timings {
    total_ms: f64,
    parse_validate_ms: f64,
    asset_setup_ms: f64,
    draw_ms: f64,
    readback_ms: f64,
    /// Time blocked writing to FFmpeg's stdin (includes pipe backpressure).
    encode_write_ms: f64,
    /// Waiting for FFmpeg to flush and exit after stdin is closed.
    encode_finish_ms: f64,
    /// Workers > 1: wall time of the render+encode phase.
    pipeline_wall_ms: f64,
    /// Workers > 1: extra per-worker renderer setup (summed over workers).
    worker_setup_ms: f64,
    probe_ms: f64,
}

#[derive(Serialize)]
struct ProbeStats {
    codec: String,
    width: u32,
    height: u32,
    pix_fmt: String,
    frames: u64,
    duration_seconds: f64,
    color_space: Option<String>,
    color_primaries: Option<String>,
    color_transfer: Option<String>,
    color_range: Option<String>,
}

#[derive(Serialize, Default)]
struct RasterCacheStats {
    hits: u64,
    misses: u64,
    not_stored: u64,
    /// Sum over workers of each worker's peak cache bytes.
    peak_bytes: u64,
    limit_bytes_per_worker: u64,
}

#[derive(Serialize)]
struct Stats {
    fluxframe_version: &'static str,
    composition: String,
    output: String,
    width: u32,
    height: u32,
    fps: u32,
    frames: u32,
    duration_seconds: f64,
    workers: u32,
    preset: String,
    crf: u8,
    timings: Timings,
    /// frames / (draw + readback)
    render_fps: f64,
    /// frames / total wall time
    end_to_end_fps: f64,
    output_bytes: u64,
    decoded_asset_bytes: u64,
    /// Maximum over frames of the estimated live offscreen-layer bytes (per worker).
    offscreen_peak_bytes: u64,
    /// Frame buffers in flight at most (rendering or waiting for the encoder).
    max_in_flight_frames: usize,
    peak_in_flight_frames: usize,
    /// `max_in_flight_frames` x frame size: bound on pipeline frame memory.
    frame_buffer_bound_bytes: u64,
    /// Static raster cache (summed over workers).
    raster_cache: RasterCacheStats,
    /// Present when the composition has audio tracks.
    #[serde(skip_serializing_if = "Option::is_none")]
    audio: Option<AudioStats>,
    probe: ProbeStats,
}

#[derive(Serialize)]
struct AudioStats {
    tracks: usize,
    codec: String,
    sample_rate: u32,
    channels: u32,
    duration_seconds: f64,
}

/// Probe every audio asset used by the scene and build the mix plan
/// (`None` = silent output). A trim that starts past the end of its source
/// is rejected rather than silently producing nothing.
/// Audio length is only verified sample-exact with recent FFmpeg; warn (do
/// not fail) on older releases. Unknown or development versions are silent.
fn warn_old_ffmpeg(ffmpeg: &Path) {
    let Some(v) = fluxframe_encoder::ffmpeg_version(ffmpeg) else {
        return;
    };
    if let Some(major) = fluxframe_encoder::ffmpeg_major(&v) {
        if major < fluxframe_encoder::MIN_VERIFIED_FFMPEG_MAJOR {
            eprintln!(
                "warning: FFmpeg {v} is older than the oldest version verified for sample-exact audio ({}.x); \
                 FFmpeg 6.1 produced audio up to one AAC frame (1024 samples) longer than the video",
                fluxframe_encoder::MIN_VERIFIED_FFMPEG_MAJOR
            );
        }
    }
}

fn audio_plan(scene: &CompiledScene, ffprobe: &Path) -> Result<Option<AudioPlan>, CliError> {
    if scene.audio.is_empty() {
        return Ok(None);
    }
    let mut tracks = Vec::with_capacity(scene.audio.len());
    for (i, clip) in scene.audio.iter().enumerate() {
        let info = probe_audio_asset(ffprobe, &clip.path).map_err(|e| match e {
            EncodeError::Probe(msg) => CliError::AudioAsset(format!(
                "$.assets.{}: {msg} ({})",
                clip.asset_id,
                clip.path.display()
            )),
            other => other.into(),
        })?;
        if clip.trim_start >= info.duration {
            return Err(CliError::AudioAsset(format!(
                "$.audio[{i}].trimStart: {} s is not before the end of {:?} ({:.3} s)",
                clip.trim_start, clip.asset_id, info.duration
            )));
        }
        tracks.push(AudioInput {
            path: clip.path.clone(),
            demuxer: info.demuxer,
            start: clip.start,
            trim_start: clip.trim_start,
            duration: clip.duration,
            gain_db: clip.gain_db,
        });
    }
    Ok(Some(AudioPlan {
        tracks,
        frames: scene.frame_count,
    }))
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

fn render_mp4(
    composition: &Path,
    output: &Path,
    stats_path: Option<&Path>,
    o: &RenderOptions,
) -> Result<(), CliError> {
    let start = Instant::now();
    check_writable(output, o.force)?;
    if let Some(p) = stats_path {
        check_writable(p, o.force)?;
    }
    let limits = Limits::default();
    let tools = Tools {
        ffmpeg: o.ffmpeg_path.clone(),
        ffprobe: o.ffprobe_path.clone(),
        workers: o.workers,
    };
    let (mut renderer, videos, parse_t, setup_t) = load(composition, &limits, &tools)?;
    let scene: CompiledScene = renderer.scene().clone();
    let (w, h) = (scene.size.width(), scene.size.height());
    let audio = audio_plan(&scene, &o.ffprobe_path)?;
    if audio.is_some() {
        warn_old_ffmpeg(&o.ffmpeg_path);
    }
    let audio_tracks = audio.as_ref().map_or(0, |p| p.tracks.len());
    let config = EncoderConfig {
        ffmpeg: o.ffmpeg_path.clone(),
        width: w,
        height: h,
        fps: scene.fps,
        preset: o.preset.clone(),
        crf: o.crf,
        audio,
    };
    config.validate()?;

    let tmp = TempOutput::new(output)?;
    let mut encoder = FfmpegEncoder::spawn(&config, tmp.path())?;
    let frame_bytes = scene.size.rgba_byte_len();
    let (mut draw, mut readback, mut write) = (Duration::ZERO, Duration::ZERO, Duration::ZERO);
    let mut offscreen_peak: u64 = 0;
    let (mut max_in_flight, mut peak_in_flight) = (1usize, 1usize);
    let (mut pipeline_wall, mut worker_setup) = (Duration::ZERO, Duration::ZERO);
    let decoded_asset_bytes = renderer.decoded_asset_bytes();
    let cache: fluxframe_renderer::CacheStats;
    if o.workers <= 1 {
        let mut buf = vec![0u8; frame_bytes];
        let mut last_progress = Instant::now();
        for i in 0..scene.frame_count {
            if INTERRUPTED.load(Ordering::SeqCst) {
                encoder.abort();
                return Err(CliError::Interrupted);
            }
            let fs = match renderer.render_frame(i, &mut buf) {
                Ok(fs) => fs,
                Err(e) => {
                    encoder.abort();
                    return Err(e.into());
                }
            };
            draw += fs.draw;
            readback += fs.readback;
            offscreen_peak = offscreen_peak.max(renderer.last_offscreen_peak());
            let tw = Instant::now();
            encoder.write_frame(i, &buf)?;
            write += tw.elapsed();
            if last_progress.elapsed() >= Duration::from_secs(1) {
                eprintln!("progress: {}/{} frames written", i + 1, scene.frame_count);
                last_progress = Instant::now();
            }
        }
        cache = renderer.cache_stats();
    } else {
        // The setup above validated assets; workers build their own renderers.
        drop(renderer);
        let cfg = ParallelConfig::new(o.workers, frame_bytes, FRAME_BUFFER_BUDGET);
        max_in_flight = cfg.max_in_flight;
        let tp = Instant::now();
        let mut last_progress = Instant::now();
        let total_frames = scene.frame_count;
        let res = render_ordered_with_videos(
            &scene,
            &limits,
            cfg,
            videos.as_deref(),
            &INTERRUPTED,
            |i, buf| {
                encoder.write_frame(i, buf)?;
                if last_progress.elapsed() >= Duration::from_secs(1) {
                    eprintln!("progress: {}/{} frames written", i + 1, total_frames);
                    last_progress = Instant::now();
                }
                Ok::<(), EncodeError>(())
            },
        );
        pipeline_wall = tp.elapsed();
        match res {
            Ok(ps) => {
                draw = ps.draw;
                readback = ps.readback;
                write = ps.sink;
                offscreen_peak = ps.offscreen_peak;
                peak_in_flight = ps.peak_in_flight;
                worker_setup = ps.worker_setup;
                cache = ps.cache;
            }
            Err(e) => {
                encoder.abort();
                return Err(match e {
                    PipelineError::Setup(e) => e.into(),
                    PipelineError::Render(e) => e.into(),
                    PipelineError::Sink(e) => e.into(),
                    PipelineError::Cancelled => CliError::Interrupted,
                    PipelineError::WorkerLost(_) => CliError::Render(RenderError::Readback),
                });
            }
        }
    }
    let tf = Instant::now();
    encoder.finish()?;
    let finish_t = tf.elapsed();
    if INTERRUPTED.load(Ordering::SeqCst) {
        return Err(CliError::Interrupted);
    }

    let tp = Instant::now();
    let info: ProbeInfo = probe(&o.ffprobe_path, tmp.path())?;
    verify(&info, w, h, scene.fps, scene.frame_count)?;
    let audio_info = probe_audio_stream(&o.ffprobe_path, tmp.path())?;
    match (&audio_info, audio_tracks) {
        (Some(a), n) if n > 0 => verify_audio(a, scene.fps, scene.frame_count)?,
        (None, 0) => {}
        (Some(_), _) => {
            return Err(EncodeError::Validation("unexpected audio stream".into()).into())
        }
        (None, _) => return Err(EncodeError::Validation("missing audio stream".into()).into()),
    }
    let probe_t = tp.elapsed();
    let output_bytes = std::fs::metadata(tmp.path()).map(|m| m.len()).unwrap_or(0);
    tmp.commit(o.force)?;
    let total = start.elapsed();

    eprintln!(
        "wrote {}: {} frames, {}x{} @ {} fps, {:.3} s, H.264 {}, {} bytes in {:.2} s ({:.1} fps end-to-end)",
        output.display(),
        info.frames,
        w,
        h,
        scene.fps,
        info.duration,
        info.pix_fmt,
        output_bytes,
        total.as_secs_f64(),
        f64::from(scene.frame_count) / total.as_secs_f64()
    );

    if let Some(p) = stats_path {
        let stats = Stats {
            fluxframe_version: env!("CARGO_PKG_VERSION"),
            composition: composition.display().to_string(),
            output: output.display().to_string(),
            width: w,
            height: h,
            fps: scene.fps,
            frames: scene.frame_count,
            duration_seconds: f64::from(scene.frame_count) / f64::from(scene.fps),
            workers: o.workers,
            preset: o.preset.clone(),
            crf: o.crf,
            timings: Timings {
                total_ms: ms(total),
                parse_validate_ms: ms(parse_t),
                asset_setup_ms: ms(setup_t),
                draw_ms: ms(draw),
                readback_ms: ms(readback),
                encode_write_ms: ms(write),
                encode_finish_ms: ms(finish_t),
                pipeline_wall_ms: ms(pipeline_wall),
                worker_setup_ms: ms(worker_setup),
                probe_ms: ms(probe_t),
            },
            render_fps: f64::from(scene.frame_count)
                / (draw + readback).as_secs_f64().max(f64::MIN_POSITIVE),
            end_to_end_fps: f64::from(scene.frame_count)
                / total.as_secs_f64().max(f64::MIN_POSITIVE),
            output_bytes,
            decoded_asset_bytes,
            offscreen_peak_bytes: offscreen_peak,
            max_in_flight_frames: max_in_flight,
            peak_in_flight_frames: peak_in_flight,
            frame_buffer_bound_bytes: max_in_flight as u64 * frame_bytes as u64,
            raster_cache: RasterCacheStats {
                hits: cache.hits,
                misses: cache.misses,
                not_stored: cache.not_stored,
                peak_bytes: cache.peak_bytes,
                limit_bytes_per_worker: limits.max_raster_cache_bytes,
            },
            audio: audio_info.map(|a| AudioStats {
                tracks: audio_tracks,
                codec: a.codec_name,
                sample_rate: a.sample_rate,
                channels: a.channels,
                duration_seconds: a.duration,
            }),
            probe: ProbeStats {
                codec: info.codec_name,
                width: info.width,
                height: info.height,
                pix_fmt: info.pix_fmt,
                frames: info.frames,
                duration_seconds: info.duration,
                color_space: info.color_space,
                color_primaries: info.color_primaries,
                color_transfer: info.color_transfer,
                color_range: info.color_range,
            },
        };
        let json = serde_json::to_vec_pretty(&stats)
            .map_err(|e| CliError::Output(format!("cannot serialize stats: {e}")))?;
        let tmp = TempOutput::new(p)?;
        std::fs::write(tmp.path(), json)
            .map_err(|e| CliError::Output(format!("cannot write {}: {e}", p.display())))?;
        tmp.commit(o.force)?;
    }
    Ok(())
}
