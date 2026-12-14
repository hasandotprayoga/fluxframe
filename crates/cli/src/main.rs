//! `fluxframe` command line interface.
//!
//! Exit codes: 0 success, 1 output/IO error (e.g. output exists without
//! --force), 2 invalid input or usage, 3 asset error, 4 render error,
//! 5 encoder error (FFmpeg/ffprobe missing, failed or output validation),
//! 130 interrupted (SIGINT).

mod output;
mod preview;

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
    AudioInput, AudioPlan, EncodeError, EncoderConfig, Expected, FfmpegEncoder, ProbeInfo,
    VideoCodec,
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
    /// Measure text with the composition's fonts (JSON on stdout). Same
    /// shaping as rendering: widths match the drawn glyphs.
    Measure {
        composition: PathBuf,
        /// Measure an existing text layer by id.
        #[arg(long, conflicts_with_all = ["text", "batch"])]
        layer: Option<String>,
        /// Measure this text (needs --font and --size).
        #[arg(long, conflicts_with = "batch", requires_all = ["font", "size"])]
        text: Option<String>,
        #[arg(long)]
        font: Option<String>,
        #[arg(long)]
        size: Option<f64>,
        #[arg(long)]
        max_width: Option<f64>,
        #[arg(long)]
        line_height: Option<f64>,
        #[arg(long)]
        letter_spacing: Option<f64>,
        #[arg(long)]
        italic: bool,
        /// JSONL file: one text-layer object per line (`text` or `runs`,
        /// `fontFamily`, `fontSize`, optional `maxWidth`, `lineHeight`,
        /// `letterSpacing`, `fontStyle`, `align`, `fallbackFamilies`). Prints
        /// one JSON result per line.
        #[arg(long)]
        batch: Option<PathBuf>,
    },
    /// Serve a local preview page (127.0.0.1 only): scrub, play, and
    /// automatic reload when the composition file changes.
    Preview {
        composition: PathBuf,
        /// TCP port (0 picks a free one; the URL is printed).
        #[arg(long, default_value_t = 8787)]
        port: u16,
        /// Used only to decode video layers.
        #[arg(long, default_value = "ffmpeg")]
        ffmpeg_path: PathBuf,
        /// Used only to probe video assets.
        #[arg(long, default_value = "ffprobe")]
        ffprobe_path: PathBuf,
    },
    /// Render a contact sheet: chosen frames scaled into one PNG grid.
    Sheet {
        composition: PathBuf,
        #[arg(short, long)]
        output: PathBuf,
        /// Comma-separated times in seconds (e.g. 0,1.5,4).
        #[arg(long, value_delimiter = ',', conflicts_with_all = ["every", "count"])]
        at: Vec<f64>,
        /// One cell every N seconds from 0.
        #[arg(long, conflicts_with = "count")]
        every: Option<f64>,
        /// N cells evenly spaced over the duration (default 10 when neither
        /// --at nor --every is given).
        #[arg(long)]
        count: Option<u32>,
        /// Cells per row.
        #[arg(long, default_value_t = 5)]
        cols: u32,
        /// Cell width in pixels (height keeps the aspect ratio).
        #[arg(long, default_value_t = 384)]
        width: u32,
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
    /// Render a video: H.264 MP4 (AAC audio), ProRes 4444 MOV (PCM audio)
    /// or VP9 WebM (Opus audio). The codec follows the output extension
    /// (.mp4, .mov, .webm) unless `--codec` is given. Transparent
    /// backgrounds need .mov or .webm.
    Render {
        composition: PathBuf,
        #[arg(short, long)]
        output: PathBuf,
        /// h264, prores4444 or vp9 (default: from the output extension, else h264).
        #[arg(long)]
        codec: Option<String>,
        /// Render threads (1 = serial reference path; 2..=64 = bounded parallel
        /// pipeline with in-order delivery; output is pixel-identical).
        /// Default: min(4, available CPU threads).
        #[arg(long)]
        workers: Option<u32>,
        /// x264 preset (H.264 only).
        #[arg(long, default_value = "fast")]
        preset: String,
        /// Constant rate factor: H.264 0-51 (default 20), VP9 0-63 (default 24).
        /// ProRes has none.
        #[arg(long)]
        crf: Option<u8>,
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
        Command::Measure {
            composition,
            layer,
            text,
            font,
            size,
            max_width,
            line_height,
            letter_spacing,
            italic,
            batch,
        } => {
            let request = text.map(|t| {
                let mut o = serde_json::json!({"text": t, "fontFamily": font, "fontSize": size});
                for (k, v) in [
                    ("maxWidth", max_width),
                    ("lineHeight", line_height),
                    ("letterSpacing", letter_spacing),
                ] {
                    if let Some(v) = v {
                        o[k] = serde_json::json!(v);
                    }
                }
                if italic {
                    o["fontStyle"] = serde_json::json!("italic");
                }
                o
            });
            measure(&composition, layer.as_deref(), request, batch.as_deref())
        }
        Command::Preview {
            composition,
            port,
            ffmpeg_path,
            ffprobe_path,
        } => {
            let tools = Tools {
                ffmpeg: ffmpeg_path,
                ffprobe: ffprobe_path,
                workers: 1,
            };
            let loader = |p: &Path| {
                load(p, &Limits::default(), &tools)
                    .map(|(r, ..)| r)
                    .map_err(|e| e.to_string())
            };
            preview::serve(&composition, port, &loader)
                .map_err(|e| CliError::Output(format!("preview server: {e}")))
        }
        Command::Sheet {
            composition,
            output,
            at,
            every,
            count,
            cols,
            width,
            force,
            ffmpeg_path,
            ffprobe_path,
        } => render_sheet(
            &composition,
            &output,
            &SheetOptions {
                at,
                every,
                count,
                cols,
                width,
                force,
            },
            &Tools {
                ffmpeg: ffmpeg_path,
                ffprobe: ffprobe_path,
                workers: 1,
            },
        ),
        Command::Render {
            composition,
            output,
            codec,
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
                match pick_codec(codec.as_deref(), &output) {
                    Err(e) => Err(e),
                    Ok(codec) => {
                        let opts = RenderOptions {
                            codec,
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

fn metrics_json(m: &fluxframe_renderer::TextMetrics) -> serde_json::Value {
    let r = |v: f32| (f64::from(v) * 1000.0).round() / 1000.0;
    serde_json::json!({
        "width": r(m.width),
        "height": r(m.height),
        "ink": {"left": r(m.ink[0]), "top": r(m.ink[1]), "right": r(m.ink[2]), "bottom": r(m.ink[3])},
        "lines": m.lines.iter().map(|l| serde_json::json!({
            "text": l.text, "left": r(l.left), "width": r(l.width),
            "baseline": r(l.baseline), "ascent": r(l.ascent), "descent": r(l.descent),
        })).collect::<Vec<_>>(),
        "clusters": m.clusters.iter().map(|c| serde_json::json!({
            "text": c.text, "line": c.line, "x": r(c.x), "width": r(c.width),
        })).collect::<Vec<_>>(),
    })
}

/// `measure`: an existing layer, or ad-hoc text layers built from the
/// requests with the composition's fonts (one layout pass for all).
fn measure(
    composition: &Path,
    layer: Option<&str>,
    request: Option<serde_json::Value>,
    batch: Option<&Path>,
) -> Result<(), CliError> {
    let tools = Tools {
        ffmpeg: PathBuf::from("ffmpeg"),
        ffprobe: PathBuf::from("ffprobe"),
        workers: 1,
    };
    if let Some(id) = layer {
        let (r, _, _, _) = load(composition, &Limits::default(), &tools)?;
        let m = r
            .text_metrics(id)
            .ok_or_else(|| CliError::Invalid(format!("no text layer with id {id:?}")))?;
        println!("{}", metrics_json(&m));
        return Ok(());
    }
    let requests: Vec<serde_json::Value> = match (request, batch) {
        (Some(r), _) => vec![r],
        (None, Some(path)) => {
            let text = std::fs::read_to_string(path)
                .map_err(|e| CliError::Invalid(format!("cannot read {}: {e}", path.display())))?;
            text.lines()
                .enumerate()
                .filter(|(_, l)| !l.trim().is_empty())
                .map(|(i, l)| {
                    serde_json::from_str(l).map_err(|e| {
                        CliError::Invalid(format!("{}:{}: {e}", path.display(), i + 1))
                    })
                })
                .collect::<Result<_, _>>()?
        }
        (None, None) => {
            return Err(CliError::Invalid(
                "measure needs --layer, --text (with --font and --size) or --batch".to_string(),
            ))
        }
    };
    let src = std::fs::read_to_string(composition)
        .map_err(|e| CliError::Invalid(format!("cannot read {}: {e}", composition.display())))?;
    let mut comp: serde_json::Value = serde_json::from_str(&src)
        .map_err(|e| CliError::Invalid(format!("{}: {e}", composition.display())))?;
    // Keep only font assets; text layers measured on a canvas wide enough.
    let fonts: serde_json::Map<String, serde_json::Value> = comp["assets"]
        .as_object()
        .map(|a| {
            a.iter()
                .filter(|(_, v)| v["type"] == "font")
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect()
        })
        .unwrap_or_default();
    let mut layers = Vec::with_capacity(requests.len());
    for (i, req) in requests.iter().enumerate() {
        let mut l = req.clone();
        let o = l
            .as_object_mut()
            .ok_or_else(|| CliError::Invalid(format!("request {} is not a JSON object", i + 1)))?;
        o.insert("id".into(), serde_json::json!(format!("m{i}")));
        o.insert("type".into(), serde_json::json!("text"));
        o.entry("color").or_insert(serde_json::json!("#FFFFFF"));
        layers.push(l);
    }
    comp["assets"] = serde_json::Value::Object(fonts);
    comp["layers"] = serde_json::Value::Array(layers);
    if let Some(o) = comp.as_object_mut() {
        o.remove("audio");
    }
    let canonical = composition
        .canonicalize()
        .map_err(|e| CliError::Invalid(format!("cannot resolve {}: {e}", composition.display())))?;
    let root = canonical.parent().unwrap_or(Path::new("."));
    let limits = Limits::default();
    let scene = fluxframe_core::compile_composition(&comp.to_string(), root, &limits).map_err(
        |e| match e {
            // Point at the request instead of the synthetic layer list.
            LoadError::Invalid(issues) => CliError::Invalid(
                issues
                    .iter()
                    .map(|i| request_path(&i.path) + ": " + &i.message)
                    .collect::<Vec<_>>()
                    .join("\n"),
            ),
            other => other.into(),
        },
    )?;
    let r = SkiaCpuRenderer::new(scene, &limits).map_err(|e| match e {
        SetupError::Content { path, message } => {
            CliError::Invalid(format!("{}: {message}", request_path(&path)))
        }
        other => other.into(),
    })?;
    for i in 0..requests.len() {
        let m = r
            .text_metrics(&format!("m{i}"))
            .ok_or_else(|| CliError::Invalid(format!("request {}: not measured", i + 1)))?;
        println!("{}", metrics_json(&m));
    }
    Ok(())
}

/// `$.layers[3].fontSize` -> `request 4: fontSize`.
fn request_path(path: &str) -> String {
    let Some(rest) = path.strip_prefix("$.layers[") else {
        return path.to_string();
    };
    match rest.split_once(']') {
        Some((n, field)) => match n.parse::<usize>() {
            Ok(i) => format!("request {}{}", i + 1, field.replacen('.', ": ", 1)),
            Err(_) => path.to_string(),
        },
        None => path.to_string(),
    }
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

struct SheetOptions {
    at: Vec<f64>,
    every: Option<f64>,
    count: Option<u32>,
    cols: u32,
    width: u32,
    force: bool,
}

/// Most cells in one sheet.
const MAX_SHEET_CELLS: usize = 200;

/// Frame indices for a sheet (time t -> frame floor(t * fps), clamped).
fn sheet_frames(o: &SheetOptions, fps: u32, n: u32, duration: f64) -> Result<Vec<u32>, CliError> {
    let to_frame = |t: f64| ((t * f64::from(fps) + 1e-9).floor().max(0.0) as u32).min(n - 1);
    let times: Vec<f64> = if !o.at.is_empty() {
        o.at.clone()
    } else if let Some(step) = o.every {
        if !(step.is_finite() && step > 0.0) {
            return Err(CliError::Invalid(format!(
                "--every must be > 0 (got {step})"
            )));
        }
        let k = (duration / step)
            .ceil()
            .max(1.0)
            .min(MAX_SHEET_CELLS as f64 + 1.0) as usize;
        (0..k)
            .map(|i| i as f64 * step)
            .filter(|t| *t < duration)
            .collect()
    } else {
        let c = o.count.unwrap_or(10).max(1);
        // Evenly spaced from the first to the last frame.
        let last = f64::from(n - 1);
        return Ok((0..c)
            .map(|i| {
                if c == 1 {
                    0
                } else {
                    (last * f64::from(i) / f64::from(c - 1)).round() as u32
                }
            })
            .collect());
    };
    if let Some(bad) = times
        .iter()
        .find(|t| !(t.is_finite() && **t >= 0.0 && **t <= duration))
    {
        return Err(CliError::Invalid(format!(
            "--at time {bad} is outside the composition (0..={duration} s)"
        )));
    }
    if times.len() > MAX_SHEET_CELLS {
        return Err(CliError::Invalid(format!(
            "{} cells requested; a sheet holds at most {MAX_SHEET_CELLS}",
            times.len()
        )));
    }
    Ok(times.into_iter().map(to_frame).collect())
}

fn render_sheet(
    composition: &Path,
    output: &Path,
    o: &SheetOptions,
    tools: &Tools,
) -> Result<(), CliError> {
    check_writable(output, o.force)?;
    if o.cols == 0 || !(16..=4096).contains(&o.width) {
        return Err(CliError::Invalid(
            "--cols must be >= 1 and --width in 16..=4096".to_string(),
        ));
    }
    let (mut r, _, _, _) = load(composition, &Limits::default(), tools)?;
    let scene = r.scene();
    let (size, fps, n, duration) = (scene.size, scene.fps, scene.frame_count, scene.duration);
    let frames = sheet_frames(o, fps, n, duration)?;
    if frames.len() > MAX_SHEET_CELLS {
        return Err(CliError::Invalid(format!(
            "{} cells requested; a sheet holds at most {MAX_SHEET_CELLS}",
            frames.len()
        )));
    }
    let mut pixels = Vec::with_capacity(frames.len());
    for &f in &frames {
        let mut buf = vec![0u8; size.rgba_byte_len()];
        r.render_frame(f, &mut buf)?;
        pixels.push(buf);
    }
    // Neutral gutter so cells stay visible on any background.
    let gray = fluxframe_core::Rgba8 {
        r: 32,
        g: 32,
        b: 32,
        a: 255,
    };
    let (sheet_size, sheet) =
        fluxframe_renderer::contact_sheet(size, &pixels, o.cols, o.width, 8, gray)?;
    let png = encode_png(sheet_size, &sheet)?;
    let tmp = TempOutput::new(output)?;
    std::fs::write(tmp.path(), &png)
        .map_err(|e| CliError::Output(format!("cannot write {}: {e}", tmp.path().display())))?;
    tmp.commit(o.force)?;
    let cells: Vec<String> = frames
        .iter()
        .map(|f| format!("{:.3}s", f64::from(*f) / f64::from(fps)))
        .collect();
    eprintln!(
        "wrote {} ({} cells, {}x{}, row-major): {}",
        output.display(),
        frames.len(),
        sheet_size.width(),
        sheet_size.height(),
        cells.join(" ")
    );
    Ok(())
}

/// `--codec`, else the output extension, else H.264. A `--codec` that
/// disagrees with a known extension is rejected.
fn pick_codec(flag: Option<&str>, output: &Path) -> Result<VideoCodec, CliError> {
    let by_ext = VideoCodec::for_extension(output);
    let Some(name) = flag else {
        return Ok(by_ext.unwrap_or(VideoCodec::H264));
    };
    let codec = VideoCodec::parse(name).ok_or_else(|| {
        CliError::Invalid(format!(
            "--codec {name:?}: expected one of {}",
            VideoCodec::ALL.map(VideoCodec::name).join(", ")
        ))
    })?;
    match by_ext {
        Some(e) if e != codec => Err(CliError::Invalid(format!(
            "--codec {} writes .{} files, but the output ends in .{}",
            codec.name(),
            codec.extension(),
            e.extension()
        ))),
        _ => Ok(codec),
    }
}

struct RenderOptions {
    codec: VideoCodec,
    workers: u32,
    preset: String,
    crf: Option<u8>,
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
    codec: &'static str,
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
    /// Present when the composition sets `loudness`.
    #[serde(skip_serializing_if = "Option::is_none")]
    loudness: Option<LoudnessStats>,
}

#[derive(Serialize, Clone, Copy)]
struct LoudnessStats {
    target_lufs: f64,
    true_peak_ceiling_dbtp: f64,
    /// Mix before the gain (FFmpeg loudnorm analysis); null for silence.
    measured_lufs: Option<f64>,
    measured_true_peak_dbtp: Option<f64>,
    gain_db: f64,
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
        let length = clip
            .duration
            .unwrap_or(f64::INFINITY)
            .min(info.duration - clip.trim_start)
            .min(scene.duration - clip.start);
        if clip.fade_in + clip.fade_out > length + 1e-9 {
            return Err(CliError::AudioAsset(format!(
                "$.audio[{i}].fadeOut: fadeIn + fadeOut ({:.3} s) exceed the {:.3} s that {:?} plays",
                clip.fade_in + clip.fade_out,
                length,
                clip.asset_id
            )));
        }
        tracks.push(AudioInput {
            path: clip.path.clone(),
            demuxer: info.demuxer,
            start: clip.start,
            trim_start: clip.trim_start,
            duration: clip.duration,
            gain_db: clip.gain_db,
            fade_in: clip.fade_in,
            fade_out: clip.fade_out,
            length,
        });
    }
    Ok(Some(AudioPlan {
        tracks,
        frames: scene.frame_count,
        master_gain_db: 0.0,
    }))
}

/// Measure the mix and set the plan's master gain to reach the target.
fn normalize_loudness(
    plan: &mut AudioPlan,
    l: fluxframe_core::Loudness,
    fps: u32,
    ffmpeg: &Path,
) -> Result<LoudnessStats, CliError> {
    let m = fluxframe_encoder::measure_loudness(ffmpeg, plan, fps)?;
    let gain = fluxframe_encoder::loudness_gain(m, l.target, l.true_peak);
    plan.master_gain_db = gain;
    let finite = |v: f64| v.is_finite().then_some(v);
    match finite(m.integrated).filter(|i| *i > -70.0) {
        None => eprintln!("warning: loudness: the audio mix is silent; no gain applied"),
        Some(i) => {
            eprintln!(
                "loudness: mix {i:.1} LUFS, true peak {:.1} dBTP; gain {gain:+.2} dB",
                m.true_peak
            );
            if gain < l.target - i - 0.05 {
                eprintln!(
                    "warning: loudness: the {:.1} dBTP true-peak ceiling limits the gain; \
                     the mix reaches {:.1} LUFS instead of {:.1}",
                    l.true_peak,
                    i + gain,
                    l.target
                );
            }
        }
    }
    Ok(LoudnessStats {
        target_lufs: l.target,
        true_peak_ceiling_dbtp: l.true_peak,
        measured_lufs: finite(m.integrated),
        measured_true_peak_dbtp: finite(m.true_peak),
        gain_db: gain,
    })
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
    let alpha = renderer.scene().background.a < 255;
    if alpha && !o.codec.supports_alpha() {
        return Err(CliError::Invalid(
            "$.background: \"transparent\" needs an alpha output, and H.264 MP4 has none; render to .mov (ProRes 4444) or .webm (VP9), or PNG RGBA frames with `fluxframe frame`".to_string(),
        ));
    }
    let scene: CompiledScene = renderer.scene().clone();
    let (w, h) = (scene.size.width(), scene.size.height());
    let mut audio = audio_plan(&scene, &o.ffprobe_path)?;
    if audio.is_some() {
        warn_old_ffmpeg(&o.ffmpeg_path);
    }
    let loudness = match (&mut audio, scene.loudness) {
        (Some(plan), Some(l)) => Some(normalize_loudness(plan, l, scene.fps, &o.ffmpeg_path)?),
        _ => None,
    };
    let audio_tracks = audio.as_ref().map_or(0, |p| p.tracks.len());
    let crf = o.crf.unwrap_or(o.codec.default_crf());
    let config = EncoderConfig {
        ffmpeg: o.ffmpeg_path.clone(),
        width: w,
        height: h,
        fps: scene.fps,
        codec: o.codec,
        alpha,
        preset: o.preset.clone(),
        crf,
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
    verify(&info, &Expected::of(&config, scene.frame_count))?;
    let audio_info = probe_audio_stream(&o.ffprobe_path, tmp.path())?;
    match (&audio_info, audio_tracks) {
        (Some(a), n) if n > 0 => verify_audio(a, o.codec, scene.fps, scene.frame_count)?,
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
        "wrote {}: {} frames, {}x{} @ {} fps, {:.3} s, {} {}{}, {} bytes in {:.2} s ({:.1} fps end-to-end)",
        output.display(),
        info.frames,
        w,
        h,
        scene.fps,
        info.duration,
        o.codec.name(),
        info.pix_fmt,
        if info.alpha { " with alpha" } else { "" },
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
            codec: o.codec.name(),
            preset: o.preset.clone(),
            crf,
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
                loudness,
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
