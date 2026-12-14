//! FFmpeg process encoder and ffprobe validation.
//!
//! Frames are written as raw RGBA8888 to FFmpeg's stdin. No shell is ever
//! used: arguments are passed directly via `std::process::Command`. Stderr is
//! drained on a separate thread so FFmpeg can never block on a full pipe.

use std::{
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, ExitStatus, Stdio},
    thread::JoinHandle,
};

use serde::Deserialize;

pub mod video;
use thiserror::Error;

/// x264 presets accepted by `--preset`.
pub const X264_PRESETS: [&str; 10] = [
    "ultrafast",
    "superfast",
    "veryfast",
    "faster",
    "fast",
    "medium",
    "slow",
    "slower",
    "veryslow",
    "placebo",
];

/// Output audio: AAC-LC, stereo, 48 kHz.
pub const AUDIO_SAMPLE_RATE: u32 = 48_000;
pub const AUDIO_BITRATE: &str = "192k";

/// Demuxers accepted for audio assets (FFmpeg names). Inputs are opened with
/// this demuxer forced, the `file` protocol only, and a `file:` URL, so a
/// file name is never interpreted as a protocol or an image-sequence pattern.
pub const AUDIO_DEMUXERS: [&str; 7] = ["wav", "mp3", "flac", "ogg", "mov", "aiff", "aac"];

/// One local audio track to mix (validated placement from the core scene).
#[derive(Debug, Clone, PartialEq)]
pub struct AudioInput {
    pub path: PathBuf,
    /// FFmpeg demuxer, one of [`AUDIO_DEMUXERS`] (from [`probe_audio_asset`]).
    pub demuxer: String,
    pub start: f64,
    pub trim_start: f64,
    pub duration: Option<f64>,
    pub gain_db: f64,
    /// Fade-in seconds from the clip's first played sample (0 = none).
    pub fade_in: f64,
    /// Fade-out seconds ending at the clip's last played sample (0 = none).
    pub fade_out: f64,
    /// Seconds actually played (duration, source end and composition end
    /// applied); positions the fade-out.
    pub length: f64,
}

/// Audio mix for one output: tracks plus the exact video length in frames.
#[derive(Debug, Clone, PartialEq)]
pub struct AudioPlan {
    pub tracks: Vec<AudioInput>,
    pub frames: u32,
}

/// Seconds -> samples at 48 kHz, rounded to nearest (non-negative input).
fn samples(secs: f64) -> u64 {
    (secs * f64::from(AUDIO_SAMPLE_RATE)).round() as u64
}

/// Exact output audio length: `frames / fps` seconds, rounded to the nearest sample.
pub fn audio_samples_for(frames: u32, fps: u32) -> u64 {
    let fps = u64::from(fps.max(1));
    (u64::from(frames) * u64::from(AUDIO_SAMPLE_RATE) + fps / 2) / fps
}

impl AudioPlan {
    /// Filter graph: each input is resampled to 48 kHz stereo float, trimmed
    /// by sample counts, gained, delayed by its start in samples, then summed
    /// (no normalization) over a silent bed of exactly N samples. The bed
    /// fixes the length: the mix is trimmed and padded to N samples, so the
    /// output never depends on `-shortest` or on input lengths.
    pub fn filter_graph(&self, fps: u32) -> String {
        let n = audio_samples_for(self.frames, fps);
        let sr = AUDIO_SAMPLE_RATE;
        let mut g = String::new();
        for (i, t) in self.tracks.iter().enumerate() {
            let ts = samples(t.trim_start);
            let end = t
                .duration
                .map(|d| format!(":end_sample={}", ts + samples(d)))
                .unwrap_or_default();
            // Fades in clip samples (timestamps restart at 0 after the trim).
            let mut fades = String::new();
            let fade_in = samples(t.fade_in);
            if fade_in > 0 {
                fades.push_str(&format!("afade=t=in:start_sample=0:nb_samples={fade_in},"));
            }
            let fade_out = samples(t.fade_out);
            if fade_out > 0 {
                let from = samples(t.length).saturating_sub(fade_out);
                fades.push_str(&format!(
                    "afade=t=out:start_sample={from}:nb_samples={fade_out},"
                ));
            }
            g.push_str(&format!(
                "[{input}:a:0]aresample={sr},aformat=sample_fmts=fltp:sample_rates={sr}:channel_layouts=stereo,\
                 atrim=start_sample={ts}{end},asetpts=N/SR/TB,{fades}volume={gain:?}dB:precision=double,\
                 adelay=delays={delay}S:all=1[a{i}];",
                input = i + 1,
                gain = t.gain_db,
                delay = samples(t.start),
            ));
        }
        g.push_str(&format!(
            "anullsrc=r={sr}:cl=stereo,atrim=end_sample={n}[bed];[bed]"
        ));
        for i in 0..self.tracks.len() {
            g.push_str(&format!("[a{i}]"));
        }
        g.push_str(&format!(
            "amix=inputs={}:duration=first:dropout_transition=0:normalize=0,\
             atrim=end_sample={n},apad=whole_len={n}[aout]",
            self.tracks.len() + 1
        ));
        g
    }
}

/// Keep at most this much FFmpeg stderr for error messages.
const STDERR_LIMIT: usize = 64 * 1024;

#[derive(Debug, Error)]
pub enum EncodeError {
    #[error("invalid encoder configuration: {0}")]
    Config(String),
    #[error("cannot start {tool} ({path}): {source}")]
    Spawn {
        tool: &'static str,
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("frame {got} written out of order (expected frame {expected})")]
    OutOfOrder { expected: u32, got: u32 },
    #[error("frame buffer length {actual} does not match expected {expected}")]
    BufferSize { expected: usize, actual: usize },
    #[error(
        "ffmpeg stopped accepting frames ({source}); exit status: {status}; stderr:\n{stderr}"
    )]
    Pipe {
        #[source]
        source: std::io::Error,
        status: String,
        stderr: String,
    },
    #[error("ffmpeg failed with {status}; stderr:\n{stderr}")]
    Failed { status: String, stderr: String },
    #[error("ffprobe failed: {0}")]
    Probe(String),
    #[error("output validation failed: {0}")]
    Validation(String),
}

/// H.264 MP4 encoding parameters; `audio: None` writes a silent (video-only) file.
#[derive(Debug, Clone, PartialEq)]
pub struct EncoderConfig {
    pub ffmpeg: PathBuf,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub preset: String,
    pub crf: u8,
    pub audio: Option<AudioPlan>,
}

impl EncoderConfig {
    pub fn validate(&self) -> Result<(), EncodeError> {
        if !self.width.is_multiple_of(2) || !self.height.is_multiple_of(2) {
            return Err(EncodeError::Config(format!(
                "H.264 yuv420p MP4 requires even dimensions; got {}x{}",
                self.width, self.height
            )));
        }
        if !X264_PRESETS.contains(&self.preset.as_str()) {
            return Err(EncodeError::Config(format!(
                "unknown preset {:?}; expected one of {}",
                self.preset,
                X264_PRESETS.join(", ")
            )));
        }
        if self.crf > 51 {
            return Err(EncodeError::Config(format!(
                "crf {} must be in 0..=51",
                self.crf
            )));
        }
        if self.fps == 0 {
            return Err(EncodeError::Config("fps must be positive".into()));
        }
        if let Some(plan) = &self.audio {
            for t in &plan.tracks {
                if !AUDIO_DEMUXERS.contains(&t.demuxer.as_str()) {
                    return Err(EncodeError::Config(format!(
                        "audio demuxer {:?} is not allowed",
                        t.demuxer
                    )));
                }
                let times_ok = [t.start, t.trim_start]
                    .iter()
                    .all(|v| v.is_finite() && *v >= 0.0)
                    && t.duration.is_none_or(|d| d.is_finite() && d > 0.0)
                    && t.gain_db.is_finite();
                if !times_ok {
                    return Err(EncodeError::Config(format!(
                        "invalid audio placement for {}",
                        t.path.display()
                    )));
                }
            }
        }
        Ok(())
    }

    /// Full FFmpeg argument list (excluding the program). Color conversion is
    /// explicit: RGB -> BT.709 limited-range YUV 4:2:0, tagged as BT.709.
    pub fn args(&self, output: &Path) -> Vec<std::ffi::OsString> {
        let mut a: Vec<std::ffi::OsString> = [
            "-hide_banner",
            "-loglevel",
            "error",
            "-nostats",
            "-n",
            "-f",
            "rawvideo",
            "-pixel_format",
            "rgba",
        ]
        .iter()
        .map(Into::into)
        .collect();
        a.push("-video_size".into());
        a.push(format!("{}x{}", self.width, self.height).into());
        a.push("-framerate".into());
        a.push(self.fps.to_string().into());
        a.push("-i".into());
        a.push("pipe:0".into());
        if let Some(plan) = &self.audio {
            for t in &plan.tracks {
                for s in [
                    "-protocol_whitelist",
                    "file",
                    "-f",
                    t.demuxer.as_str(),
                    "-i",
                ] {
                    a.push(s.into());
                }
                let mut url = std::ffi::OsString::from("file:");
                url.push(t.path.as_os_str());
                a.push(url);
            }
            a.push("-filter_complex".into());
            a.push(plan.filter_graph(self.fps).into());
            for s in ["-map", "0:v:0", "-map", "[aout]"] {
                a.push(s.into());
            }
        } else {
            a.push("-an".into());
        }
        for s in [
            // FFmpeg 9 takes color tags from frame properties, so they are set in
            // the filter graph (setparams); output flags alone leave them "unknown".
            "-vf",
            "scale=out_color_matrix=bt709:out_range=tv,format=yuv420p,\
             setparams=color_primaries=bt709:color_trc=bt709:colorspace=bt709:range=tv",
            "-c:v",
            "libx264",
            "-preset",
        ] {
            a.push(s.into());
        }
        a.push(self.preset.clone().into());
        a.push("-crf".into());
        a.push(self.crf.to_string().into());
        for s in [
            "-pix_fmt",
            "yuv420p",
            "-colorspace",
            "bt709",
            "-color_primaries",
            "bt709",
            "-color_trc",
            "bt709",
            "-color_range",
            "tv",
            "-movflags",
            "+faststart",
            "-f",
            "mp4",
        ] {
            a.push(s.into());
        }
        if self.audio.is_some() {
            a.push("-c:a".into());
            a.push("aac".into());
            a.push("-b:a".into());
            a.push(AUDIO_BITRATE.into());
            a.push("-ar".into());
            a.push(AUDIO_SAMPLE_RATE.to_string().into());
            a.push("-ac".into());
            a.push("2".into());
        }
        a.push(output.as_os_str().to_owned());
        a
    }
}

/// A running FFmpeg process accepting ordered RGBA frames.
pub struct FfmpegEncoder {
    child: Option<Child>,
    stdin: Option<ChildStdin>,
    stderr: Option<JoinHandle<String>>,
    frame_len: usize,
    frames_written: u32,
}

fn spawn_stderr_drain(mut stderr: impl Read + Send + 'static) -> JoinHandle<String> {
    std::thread::spawn(move || {
        let mut kept: Vec<u8> = Vec::new();
        let mut buf = [0u8; 8192];
        loop {
            match stderr.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    kept.extend_from_slice(&buf[..n]);
                    if kept.len() > STDERR_LIMIT {
                        let cut = kept.len() - STDERR_LIMIT;
                        kept.drain(..cut);
                    }
                }
            }
        }
        String::from_utf8_lossy(&kept).trim().to_owned()
    })
}

fn status_string(s: Option<ExitStatus>) -> String {
    s.map(|s| s.to_string()).unwrap_or_else(|| "unknown".into())
}

impl FfmpegEncoder {
    /// Start FFmpeg writing to `output`, which must not exist (`-n`).
    pub fn spawn(config: &EncoderConfig, output: &Path) -> Result<Self, EncodeError> {
        config.validate()?;
        let mut cmd = Command::new(&config.ffmpeg);
        cmd.args(config.args(output))
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        // Own process group: a terminal Ctrl-C reaches only FluxFrame, which
        // then stops FFmpeg and removes partial output deterministically.
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            cmd.process_group(0);
        }
        let mut child = cmd.spawn().map_err(|source| EncodeError::Spawn {
            tool: "ffmpeg",
            path: config.ffmpeg.clone(),
            source,
        })?;
        let stdin = child.stdin.take();
        let stderr = child.stderr.take().map(spawn_stderr_drain);
        Ok(Self {
            child: Some(child),
            stdin,
            stderr,
            frame_len: config.width as usize * config.height as usize * 4,
            frames_written: 0,
        })
    }

    pub fn frames_written(&self) -> u32 {
        self.frames_written
    }

    /// Write frame `index`; frames must arrive in order starting at 0.
    pub fn write_frame(&mut self, index: u32, rgba: &[u8]) -> Result<(), EncodeError> {
        if index != self.frames_written {
            return Err(EncodeError::OutOfOrder {
                expected: self.frames_written,
                got: index,
            });
        }
        if rgba.len() != self.frame_len {
            return Err(EncodeError::BufferSize {
                expected: self.frame_len,
                actual: rgba.len(),
            });
        }
        let result = match self.stdin.as_mut() {
            Some(stdin) => stdin.write_all(rgba),
            None => Err(std::io::Error::new(
                std::io::ErrorKind::BrokenPipe,
                "stdin closed",
            )),
        };
        match result {
            Ok(()) => {
                self.frames_written += 1;
                Ok(())
            }
            Err(source) => {
                // FFmpeg exited or closed its input: collect its exit status and stderr.
                self.stdin = None;
                let status = self.child.as_mut().and_then(|c| c.wait().ok());
                let stderr = self.join_stderr();
                self.child = None;
                Err(EncodeError::Pipe {
                    source,
                    status: status_string(status),
                    stderr,
                })
            }
        }
    }

    fn join_stderr(&mut self) -> String {
        self.stderr
            .take()
            .and_then(|h| h.join().ok())
            .unwrap_or_default()
    }

    /// Close stdin and wait for FFmpeg to finish writing the file.
    pub fn finish(mut self) -> Result<(), EncodeError> {
        drop(self.stdin.take());
        let status = match self.child.take() {
            Some(mut c) => c.wait().map_err(|e| EncodeError::Failed {
                status: format!("wait error: {e}"),
                stderr: String::new(),
            })?,
            None => {
                return Err(EncodeError::Failed {
                    status: "not running".into(),
                    stderr: self.join_stderr(),
                })
            }
        };
        let stderr = self.join_stderr();
        if !status.success() {
            return Err(EncodeError::Failed {
                status: status.to_string(),
                stderr,
            });
        }
        Ok(())
    }

    /// Stop FFmpeg immediately (cancellation or upstream failure).
    pub fn abort(mut self) {
        self.kill();
    }

    fn kill(&mut self) {
        drop(self.stdin.take());
        if let Some(mut c) = self.child.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
        let _ = self.join_stderr();
    }
}

impl Drop for FfmpegEncoder {
    fn drop(&mut self) {
        // Never leave a running or zombie FFmpeg behind.
        self.kill();
    }
}

/// Facts about an encoded file reported by ffprobe.
#[derive(Debug, Clone, PartialEq)]
pub struct ProbeInfo {
    pub codec_name: String,
    pub width: u32,
    pub height: u32,
    pub pix_fmt: String,
    /// Counted video packets (`-count_packets`), equal to frames for H.264 without B-frame tricks.
    pub frames: u64,
    pub duration: f64,
    pub color_space: Option<String>,
    pub color_primaries: Option<String>,
    pub color_transfer: Option<String>,
    pub color_range: Option<String>,
}

#[derive(Deserialize)]
struct ProbeJson {
    #[serde(default)]
    streams: Vec<ProbeStream>,
    format: Option<ProbeFormat>,
}

#[derive(Deserialize)]
struct ProbeStream {
    codec_name: Option<String>,
    width: Option<u32>,
    height: Option<u32>,
    pix_fmt: Option<String>,
    nb_read_packets: Option<String>,
    color_space: Option<String>,
    color_primaries: Option<String>,
    color_transfer: Option<String>,
    color_range: Option<String>,
}

#[derive(Deserialize)]
struct ProbeFormat {
    duration: Option<String>,
}

/// Run ffprobe on `file` and parse the first video stream.
pub fn probe(ffprobe: &Path, file: &Path) -> Result<ProbeInfo, EncodeError> {
    let out = Command::new(ffprobe)
        .args([
            "-v", "error", "-select_streams", "v:0", "-count_packets",
            "-show_entries",
            "stream=codec_name,width,height,pix_fmt,nb_read_packets,color_space,color_primaries,color_transfer,color_range:format=duration",
            "-of", "json",
        ])
        .arg(file)
        .stdin(Stdio::null())
        .output()
        .map_err(|source| EncodeError::Spawn {
            tool: "ffprobe",
            path: ffprobe.to_owned(),
            source,
        })?;
    if !out.status.success() {
        return Err(EncodeError::Probe(format!(
            "{}: {}",
            out.status,
            String::from_utf8_lossy(&out.stderr).trim()
        )));
    }
    let parsed: ProbeJson = serde_json::from_slice(&out.stdout)
        .map_err(|e| EncodeError::Probe(format!("unparseable output: {e}")))?;
    let s = parsed
        .streams
        .into_iter()
        .next()
        .ok_or_else(|| EncodeError::Probe("no video stream".into()))?;
    let missing = |f: &str| EncodeError::Probe(format!("missing {f}"));
    Ok(ProbeInfo {
        codec_name: s.codec_name.ok_or_else(|| missing("codec_name"))?,
        width: s.width.ok_or_else(|| missing("width"))?,
        height: s.height.ok_or_else(|| missing("height"))?,
        pix_fmt: s.pix_fmt.unwrap_or_default(),
        frames: s
            .nb_read_packets
            .and_then(|n| n.parse().ok())
            .ok_or_else(|| missing("nb_read_packets"))?,
        duration: parsed
            .format
            .and_then(|f| f.duration)
            .and_then(|d| d.parse().ok())
            .ok_or_else(|| missing("format.duration"))?,
        color_space: s.color_space,
        color_primaries: s.color_primaries,
        color_transfer: s.color_transfer,
        color_range: s.color_range,
    })
}

/// Facts about a local audio asset needed to mix it.
#[derive(Debug, Clone, PartialEq)]
pub struct AudioAssetInfo {
    /// Forced demuxer for the encoder (one of [`AUDIO_DEMUXERS`]).
    pub demuxer: String,
    /// Container duration in seconds.
    pub duration: f64,
}

#[derive(Deserialize)]
struct AudioProbeJson {
    #[serde(default)]
    streams: Vec<AudioProbeStream>,
    format: Option<AudioProbeFormat>,
}

#[derive(Deserialize)]
struct AudioProbeStream {
    codec_type: Option<String>,
    codec_name: Option<String>,
    sample_rate: Option<String>,
    channels: Option<u32>,
    duration: Option<String>,
}

#[derive(Deserialize)]
struct AudioProbeFormat {
    format_name: Option<String>,
    duration: Option<String>,
}

fn run_probe(ffprobe: &Path, args: &[&str], file: &Path) -> Result<AudioProbeJson, EncodeError> {
    let mut url = std::ffi::OsString::from("file:");
    url.push(file.as_os_str());
    let out = Command::new(ffprobe)
        .args(["-v", "error", "-protocol_whitelist", "file"])
        .args(args)
        .args(["-of", "json"])
        .arg(url)
        .stdin(Stdio::null())
        .output()
        .map_err(|source| EncodeError::Spawn {
            tool: "ffprobe",
            path: ffprobe.to_owned(),
            source,
        })?;
    if !out.status.success() {
        return Err(EncodeError::Probe(format!(
            "{}: {}",
            out.status,
            String::from_utf8_lossy(&out.stderr).trim()
        )));
    }
    serde_json::from_slice(&out.stdout)
        .map_err(|e| EncodeError::Probe(format!("unparseable output: {e}")))
}

/// Oldest FFmpeg major version verified to produce sample-exact audio length
/// (tests `audio_*` in crates/cli/tests). FFmpeg 6.1 (Ubuntu 24.04) was
/// observed to yield 384 extra samples for a 144000-sample track.
pub const MIN_VERIFIED_FFMPEG_MAJOR: u32 = 9;

/// The version string from `ffmpeg -version` ("9.0.2", "n9.1-34-g0cad0744d7",
/// "6.1.1-3ubuntu5", ...), or `None` if FFmpeg cannot be run or the output
/// is unexpected.
pub fn ffmpeg_version(ffmpeg: &Path) -> Option<String> {
    let out = Command::new(ffmpeg)
        .args(["-hide_banner", "-version"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    let first = text.lines().next()?;
    let v = first
        .strip_prefix("ffmpeg version ")?
        .split_whitespace()
        .next()?;
    Some(v.to_string())
}

/// Major version of an FFmpeg version string; `None` for unparseable or
/// development builds ("N-123-g...").
pub fn ffmpeg_major(version: &str) -> Option<u32> {
    let v = version.strip_prefix('n').unwrap_or(version);
    let end = v.find(|c: char| !c.is_ascii_digit()).unwrap_or(v.len());
    let (digits, rest) = v.split_at(end);
    if digits.is_empty() || !(rest.is_empty() || rest.starts_with(['.', '-'])) {
        return None;
    }
    digits.parse().ok()
}

/// Probe an audio asset: it must contain an audio stream and be in an allowed
/// container. Returns the demuxer to force when encoding.
pub fn probe_audio_asset(ffprobe: &Path, file: &Path) -> Result<AudioAssetInfo, EncodeError> {
    let parsed = run_probe(
        ffprobe,
        &[
            "-select_streams",
            "a:0",
            "-show_entries",
            "stream=codec_type:format=format_name,duration",
        ],
        file,
    )?;
    if !parsed
        .streams
        .iter()
        .any(|s| s.codec_type.as_deref() == Some("audio"))
    {
        return Err(EncodeError::Probe("no audio stream".into()));
    }
    let format = parsed
        .format
        .ok_or_else(|| EncodeError::Probe("missing format".into()))?;
    let names = format.format_name.unwrap_or_default();
    let demuxer = names
        .split(',')
        .find(|n| AUDIO_DEMUXERS.contains(n))
        .ok_or_else(|| {
            EncodeError::Probe(format!(
                "container {names:?} is not supported for audio (allowed: {})",
                AUDIO_DEMUXERS.join(", ")
            ))
        })?
        .to_owned();
    let duration = format
        .duration
        .and_then(|d| d.parse::<f64>().ok())
        .filter(|d| d.is_finite() && *d > 0.0)
        .ok_or_else(|| EncodeError::Probe("unknown or zero duration".into()))?;
    Ok(AudioAssetInfo { demuxer, duration })
}

/// Facts about the encoded audio stream.
#[derive(Debug, Clone, PartialEq)]
pub struct AudioStreamInfo {
    pub codec_name: String,
    pub sample_rate: u32,
    pub channels: u32,
    pub duration: f64,
}

/// Probe the first audio stream of an encoded file (`None` if it has none).
pub fn probe_audio_stream(
    ffprobe: &Path,
    file: &Path,
) -> Result<Option<AudioStreamInfo>, EncodeError> {
    let parsed = run_probe(
        ffprobe,
        &[
            "-select_streams",
            "a:0",
            "-show_entries",
            "stream=codec_type,codec_name,sample_rate,channels,duration",
        ],
        file,
    )?;
    let Some(s) = parsed.streams.into_iter().next() else {
        return Ok(None);
    };
    let missing = |f: &str| EncodeError::Probe(format!("audio stream: missing {f}"));
    Ok(Some(AudioStreamInfo {
        codec_name: s.codec_name.ok_or_else(|| missing("codec_name"))?,
        sample_rate: s
            .sample_rate
            .and_then(|r| r.parse().ok())
            .ok_or_else(|| missing("sample_rate"))?,
        channels: s.channels.ok_or_else(|| missing("channels"))?,
        duration: s
            .duration
            .and_then(|d| d.parse().ok())
            .ok_or_else(|| missing("duration"))?,
    }))
}

/// Check the audio stream: AAC, 48 kHz stereo, duration within one video frame.
pub fn verify_audio(info: &AudioStreamInfo, fps: u32, frames: u32) -> Result<(), EncodeError> {
    let mut problems = Vec::new();
    if info.codec_name != "aac" {
        problems.push(format!("audio codec {} != aac", info.codec_name));
    }
    if info.sample_rate != AUDIO_SAMPLE_RATE {
        problems.push(format!(
            "audio sample rate {} != {AUDIO_SAMPLE_RATE}",
            info.sample_rate
        ));
    }
    if info.channels != 2 {
        problems.push(format!("audio channels {} != 2", info.channels));
    }
    let expected = f64::from(frames) / f64::from(fps.max(1));
    if (info.duration - expected).abs() > 1.0 / f64::from(fps.max(1)) {
        problems.push(format!(
            "audio duration {:.6}s not within one frame of {expected:.6}s",
            info.duration
        ));
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(EncodeError::Validation(problems.join("; ")))
    }
}

/// Check an encoded file against what was rendered: H.264, dimensions,
/// exact frame count and duration within one frame of `frames / fps`.
pub fn verify(
    info: &ProbeInfo,
    width: u32,
    height: u32,
    fps: u32,
    frames: u32,
) -> Result<(), EncodeError> {
    let mut problems = Vec::new();
    if info.codec_name != "h264" {
        problems.push(format!("codec {} != h264", info.codec_name));
    }
    if (info.width, info.height) != (width, height) {
        problems.push(format!(
            "dimensions {}x{} != {width}x{height}",
            info.width, info.height
        ));
    }
    if info.frames != u64::from(frames) {
        problems.push(format!("frame count {} != {frames}", info.frames));
    }
    let expected = f64::from(frames) / f64::from(fps);
    if (info.duration - expected).abs() > 1.0 / f64::from(fps) {
        problems.push(format!(
            "duration {:.6}s not within one frame of {expected:.6}s",
            info.duration
        ));
    }
    let tags = [
        ("color_space", &info.color_space, "bt709"),
        ("color_primaries", &info.color_primaries, "bt709"),
        ("color_transfer", &info.color_transfer, "bt709"),
        ("color_range", &info.color_range, "tv"),
    ];
    for (name, got, want) in tags {
        if got.as_deref() != Some(want) {
            problems.push(format!("{name} {got:?} != {want}"));
        }
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(EncodeError::Validation(problems.join("; ")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> EncoderConfig {
        EncoderConfig {
            ffmpeg: "ffmpeg".into(),
            width: 320,
            height: 240,
            fps: 30,
            preset: "fast".into(),
            crf: 20,
            audio: None,
        }
    }

    #[test]
    fn ffmpeg_major_parses_release_and_distro_versions() {
        assert_eq!(ffmpeg_major("9.0.2"), Some(9));
        assert_eq!(ffmpeg_major("n9.1-34-g0cad0744d7"), Some(9));
        assert_eq!(ffmpeg_major("6.1.1-3ubuntu5"), Some(6));
        assert_eq!(ffmpeg_major("8"), Some(8));
        assert_eq!(ffmpeg_major("N-121234-gabcdef"), None);
        assert_eq!(ffmpeg_major("git-2026"), None);
    }

    #[test]
    fn audio_samples_round_to_nearest() {
        assert_eq!(audio_samples_for(90, 30), 144_000);
        assert_eq!(audio_samples_for(1, 60), 800);
        assert_eq!(audio_samples_for(1, 7), 6857); // 6857.14
        assert_eq!(audio_samples_for(1, 9), 5333); // 5333.33
    }

    #[test]
    fn audio_graph_uses_exact_sample_counts() {
        let plan = AudioPlan {
            tracks: vec![AudioInput {
                path: "a.wav".into(),
                demuxer: "wav".into(),
                start: 1.0,
                trim_start: 0.25,
                duration: Some(0.5),
                gain_db: -6.0,
                fade_in: 0.0,
                fade_out: 0.0,
                length: 0.5,
            }],
            frames: 90,
        };
        let g = plan.filter_graph(30);
        assert!(
            g.contains("atrim=start_sample=12000:end_sample=36000"),
            "{g}"
        );
        assert!(g.contains("adelay=delays=48000S:all=1"), "{g}");
        assert!(g.contains("volume=-6.0dB"), "{g}");
        assert!(
            g.contains("anullsrc=r=48000:cl=stereo,atrim=end_sample=144000[bed]"),
            "{g}"
        );
        assert!(
            g.contains("amix=inputs=2:duration=first:dropout_transition=0:normalize=0"),
            "{g}"
        );
        assert!(
            g.ends_with("atrim=end_sample=144000,apad=whole_len=144000[aout]"),
            "{g}"
        );
        assert!(!g.contains("a.wav"), "paths never enter the filter graph");

        let c = EncoderConfig {
            audio: Some(plan),
            ..cfg()
        };
        assert!(c.validate().is_ok());
        let a: Vec<String> = c
            .args(Path::new("o.mp4"))
            .iter()
            .map(|s| s.to_string_lossy().into_owned())
            .collect();
        let i = a.iter().position(|s| s == "file:a.wav").expect("file: url");
        assert_eq!(
            &a[i - 5..i],
            ["-protocol_whitelist", "file", "-f", "wav", "-i"]
        );
        assert!(!a.iter().any(|s| s == "-an"));
        assert!(!a.iter().any(|s| s == "-shortest"));

        let mut bad = c.clone();
        if let Some(p) = bad.audio.as_mut() {
            p.tracks[0].demuxer = "image2".into();
        }
        assert!(bad.validate().is_err());
        assert!(cfg().args(Path::new("o.mp4")).iter().any(|s| s == "-an"));
    }

    #[test]
    fn config_validation() {
        assert!(cfg().validate().is_ok());
        assert!(EncoderConfig {
            width: 321,
            ..cfg()
        }
        .validate()
        .is_err());
        assert!(EncoderConfig {
            preset: "fast; rm -rf /".into(),
            ..cfg()
        }
        .validate()
        .is_err());
        assert!(EncoderConfig { crf: 52, ..cfg() }.validate().is_err());
    }

    #[test]
    fn args_are_separate_and_output_last() {
        let a = cfg().args(Path::new("out dir/x y.mp4"));
        assert_eq!(
            a.last().map(|s| s.to_string_lossy().into_owned()),
            Some("out dir/x y.mp4".into())
        );
        assert!(a.iter().any(|s| s == "320x240"));
        assert!(a.iter().any(|s| s == "-n"));
    }

    #[test]
    fn verify_checks_everything() {
        let ok = ProbeInfo {
            codec_name: "h264".into(),
            width: 320,
            height: 240,
            pix_fmt: "yuv420p".into(),
            frames: 60,
            duration: 2.0,
            color_space: Some("bt709".into()),
            color_primaries: Some("bt709".into()),
            color_transfer: Some("bt709".into()),
            color_range: Some("tv".into()),
        };
        assert!(verify(&ok, 320, 240, 30, 60).is_ok());
        assert!(verify(
            &ProbeInfo {
                frames: 59,
                ..ok.clone()
            },
            320,
            240,
            30,
            60
        )
        .is_err());
        assert!(verify(
            &ProbeInfo {
                duration: 2.05,
                ..ok.clone()
            },
            320,
            240,
            30,
            60
        )
        .is_err());
        assert!(verify(
            &ProbeInfo {
                codec_name: "hevc".into(),
                ..ok.clone()
            },
            320,
            240,
            30,
            60
        )
        .is_err());
        assert!(verify(
            &ProbeInfo {
                color_primaries: Some("unknown".into()),
                ..ok
            },
            320,
            240,
            30,
            60
        )
        .is_err());
    }

    #[test]
    fn missing_ffmpeg_is_spawn_error() {
        let c = EncoderConfig {
            ffmpeg: "/nonexistent/ffmpeg".into(),
            ..cfg()
        };
        let r = FfmpegEncoder::spawn(&c, Path::new("/tmp/unused.mp4"));
        assert!(matches!(r, Err(EncodeError::Spawn { tool: "ffmpeg", .. })));
    }
}
