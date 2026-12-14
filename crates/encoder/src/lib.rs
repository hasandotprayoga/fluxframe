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

/// Output video codec and its container.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VideoCodec {
    /// H.264 yuv420p in MP4 with AAC audio (no alpha).
    H264,
    /// Apple ProRes 4444 (10-bit 4:4:4, optional alpha) in QuickTime MOV
    /// with 24-bit PCM audio.
    ProRes4444,
    /// VP9 (4:2:0, optional alpha) in WebM with Opus audio.
    Vp9,
}

impl VideoCodec {
    pub const ALL: [VideoCodec; 3] = [VideoCodec::H264, VideoCodec::ProRes4444, VideoCodec::Vp9];

    /// Name used by `--codec`.
    pub fn name(self) -> &'static str {
        match self {
            VideoCodec::H264 => "h264",
            VideoCodec::ProRes4444 => "prores4444",
            VideoCodec::Vp9 => "vp9",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.name() == name)
    }

    /// Output file extension (and FFmpeg muxer, except "mov").
    pub fn extension(self) -> &'static str {
        match self {
            VideoCodec::H264 => "mp4",
            VideoCodec::ProRes4444 => "mov",
            VideoCodec::Vp9 => "webm",
        }
    }

    /// Codec for an output path's extension (case-insensitive), if any.
    pub fn for_extension(path: &Path) -> Option<Self> {
        let ext = path.extension()?.to_str()?.to_ascii_lowercase();
        Self::ALL.into_iter().find(|c| c.extension() == ext)
    }

    /// Whether the codec can carry an alpha channel.
    pub fn supports_alpha(self) -> bool {
        !matches!(self, VideoCodec::H264)
    }

    /// Default `--crf` (ProRes has no CRF and ignores it).
    pub fn default_crf(self) -> u8 {
        match self {
            VideoCodec::H264 => 20,
            VideoCodec::ProRes4444 => 0,
            VideoCodec::Vp9 => 24,
        }
    }

    fn max_crf(self) -> u8 {
        match self {
            VideoCodec::H264 => 51,
            VideoCodec::ProRes4444 => 0,
            VideoCodec::Vp9 => 63,
        }
    }

    /// ffprobe `codec_name` of the video stream.
    fn probe_name(self) -> &'static str {
        match self {
            VideoCodec::H264 => "h264",
            VideoCodec::ProRes4444 => "prores",
            VideoCodec::Vp9 => "vp9",
        }
    }

    /// ffprobe `codec_name` of the audio stream.
    fn audio_probe_name(self) -> &'static str {
        match self {
            VideoCodec::H264 => "aac",
            VideoCodec::ProRes4444 => "pcm_s24le",
            VideoCodec::Vp9 => "opus",
        }
    }

    /// Pixel format written to the encoder.
    fn pix_fmt(self, alpha: bool) -> &'static str {
        match (self, alpha) {
            (VideoCodec::H264, _) => "yuv420p",
            (VideoCodec::ProRes4444, false) => "yuv444p10le",
            (VideoCodec::ProRes4444, true) => "yuva444p10le",
            (VideoCodec::Vp9, false) => "yuv420p",
            (VideoCodec::Vp9, true) => "yuva420p",
        }
    }

    /// Chroma subsampled formats need even dimensions.
    fn needs_even_size(self) -> bool {
        !matches!(self, VideoCodec::ProRes4444)
    }
}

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
    /// Gain applied to the whole mix (loudness normalization; 0 = none).
    pub master_gain_db: f64,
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
        let master = if self.master_gain_db == 0.0 {
            String::new()
        } else {
            format!("volume={:?}dB:precision=double,", self.master_gain_db)
        };
        g.push_str(&format!(
            "amix=inputs={}:duration=first:dropout_transition=0:normalize=0,\
             {master}atrim=end_sample={n},apad=whole_len={n}[aout]",
            self.tracks.len() + 1
        ));
        g
    }

    /// `-protocol_whitelist file -f DEMUXER -i file:PATH` for every track
    /// (inputs 1..; input 0 is the video pipe or unused).
    fn input_args(&self, a: &mut Vec<std::ffi::OsString>) {
        for t in &self.tracks {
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
    }
}

/// EBU R128 measurement of an audio mix.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MeasuredLoudness {
    /// Integrated loudness, LUFS (`-inf` for silence).
    pub integrated: f64,
    /// True peak, dBTP (`-inf` for silence).
    pub true_peak: f64,
}

/// Measure the mix of `plan` (before any master gain) with FFmpeg's
/// `loudnorm` filter in analysis mode. The video input is replaced by a
/// silent placeholder so the input numbering matches the encode.
pub fn measure_loudness(
    ffmpeg: &Path,
    plan: &AudioPlan,
    fps: u32,
) -> Result<MeasuredLoudness, EncodeError> {
    let unity = AudioPlan {
        master_gain_db: 0.0,
        ..plan.clone()
    };
    let mut a: Vec<std::ffi::OsString> = [
        "-hide_banner",
        "-nostats",
        "-loglevel",
        "info",
        "-f",
        "lavfi",
        "-i",
        "anullsrc=r=48000:cl=stereo",
    ]
    .iter()
    .map(Into::into)
    .collect();
    unity.input_args(&mut a);
    a.push("-filter_complex".into());
    a.push(
        format!(
            "{};[aout]loudnorm=print_format=json[m]",
            unity.filter_graph(fps)
        )
        .into(),
    );
    for s in ["-map", "[m]", "-f", "null", "-"] {
        a.push(s.into());
    }
    let out = Command::new(ffmpeg)
        .args(a)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .map_err(|source| EncodeError::Spawn {
            tool: "ffmpeg",
            path: ffmpeg.to_owned(),
            source,
        })?;
    let stderr = String::from_utf8_lossy(&out.stderr);
    if !out.status.success() {
        return Err(EncodeError::Failed {
            status: out.status.to_string(),
            stderr: tail(&stderr),
        });
    }
    parse_loudnorm(&stderr).ok_or_else(|| {
        EncodeError::Probe(format!(
            "loudness measurement: no loudnorm summary in FFmpeg output:\n{}",
            tail(&stderr)
        ))
    })
}

fn tail(s: &str) -> String {
    let start = s.len().saturating_sub(STDERR_LIMIT);
    let start = (start..=s.len())
        .find(|&i| s.is_char_boundary(i))
        .unwrap_or(s.len());
    s[start..].trim().to_owned()
}

#[derive(Deserialize)]
struct LoudnormJson {
    input_i: String,
    input_tp: String,
}

/// Parse the JSON block `loudnorm` prints after its "Parsed_loudnorm" line.
fn parse_loudnorm(stderr: &str) -> Option<MeasuredLoudness> {
    let at = stderr.rfind("Parsed_loudnorm")?;
    let rest = &stderr[at..];
    let open = rest.find('{')?;
    let close = rest[open..].find('}')? + open;
    let j: LoudnormJson = serde_json::from_str(&rest[open..=close]).ok()?;
    let num = |v: &str| v.trim().parse::<f64>().ok();
    Some(MeasuredLoudness {
        integrated: num(&j.input_i)?,
        true_peak: num(&j.input_tp)?,
    })
}

/// One linear gain (dB) that brings `m` to `target` LUFS without raising the
/// true peak above `ceiling` dBTP. Silence (or a mix too quiet to measure,
/// below -70 LUFS) gets no gain.
pub fn loudness_gain(m: MeasuredLoudness, target: f64, ceiling: f64) -> f64 {
    if !m.integrated.is_finite() || m.integrated <= -70.0 {
        return 0.0;
    }
    let gain = target - m.integrated;
    if m.true_peak.is_finite() {
        gain.min(ceiling - m.true_peak)
    } else {
        gain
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

/// Encoding parameters; `audio: None` writes a silent (video-only) file.
#[derive(Debug, Clone, PartialEq)]
pub struct EncoderConfig {
    pub ffmpeg: PathBuf,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub codec: VideoCodec,
    /// Keep the alpha channel (ProRes 4444 and VP9 only).
    pub alpha: bool,
    /// x264 preset (H.264 only).
    pub preset: String,
    /// Constant rate factor (H.264 0..=51, VP9 0..=63; unused by ProRes).
    pub crf: u8,
    pub audio: Option<AudioPlan>,
}

impl EncoderConfig {
    pub fn validate(&self) -> Result<(), EncodeError> {
        let codec = self.codec;
        if codec.needs_even_size()
            && (!self.width.is_multiple_of(2) || !self.height.is_multiple_of(2))
        {
            return Err(EncodeError::Config(format!(
                "{} {} requires even dimensions; got {}x{}",
                codec.name(),
                codec.pix_fmt(self.alpha),
                self.width,
                self.height
            )));
        }
        if self.alpha && !codec.supports_alpha() {
            return Err(EncodeError::Config(format!(
                "{} has no alpha channel; use prores4444 (.mov) or vp9 (.webm)",
                codec.name()
            )));
        }
        if codec == VideoCodec::H264 && !X264_PRESETS.contains(&self.preset.as_str()) {
            return Err(EncodeError::Config(format!(
                "unknown preset {:?}; expected one of {}",
                self.preset,
                X264_PRESETS.join(", ")
            )));
        }
        if self.crf > codec.max_crf() && codec != VideoCodec::ProRes4444 {
            return Err(EncodeError::Config(format!(
                "crf {} must be in 0..={} for {}",
                self.crf,
                codec.max_crf(),
                codec.name()
            )));
        }
        if self.fps == 0 {
            return Err(EncodeError::Config("fps must be positive".into()));
        }
        if let Some(plan) = &self.audio {
            if !plan.master_gain_db.is_finite() {
                return Err(EncodeError::Config(format!(
                    "master gain {} dB must be finite",
                    plan.master_gain_db
                )));
            }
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
    /// explicit: RGB -> BT.709 limited-range YUV, tagged as BT.709. Alpha is
    /// straight (unpremultiplied), as rendered.
    pub fn args(&self, output: &Path) -> Vec<std::ffi::OsString> {
        let codec = self.codec;
        let pix_fmt = codec.pix_fmt(self.alpha);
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
            plan.input_args(&mut a);
            a.push("-filter_complex".into());
            a.push(plan.filter_graph(self.fps).into());
            for s in ["-map", "0:v:0", "-map", "[aout]"] {
                a.push(s.into());
            }
        } else {
            a.push("-an".into());
        }
        // FFmpeg 9 takes color tags from frame properties, so they are set in
        // the filter graph (setparams); output flags alone leave them "unknown".
        a.push("-vf".into());
        a.push(
            format!(
                "scale=out_color_matrix=bt709:out_range=tv,format={pix_fmt},\
                 setparams=color_primaries=bt709:color_trc=bt709:colorspace=bt709:range=tv"
            )
            .into(),
        );
        let crf = self.crf.to_string();
        let video: Vec<&str> = match codec {
            VideoCodec::H264 => vec!["-c:v", "libx264", "-preset", &self.preset, "-crf", &crf],
            VideoCodec::ProRes4444 => {
                vec![
                    "-c:v",
                    "prores_ks",
                    "-profile:v",
                    "4444",
                    "-alpha_bits",
                    "16",
                ]
            }
            VideoCodec::Vp9 => vec![
                "-c:v",
                "libvpx-vp9",
                "-b:v",
                "0",
                "-crf",
                &crf,
                "-deadline",
                "good",
                "-cpu-used",
                "4",
                "-row-mt",
                "1",
            ],
        };
        for s in video {
            a.push(s.into());
        }
        for s in [
            "-pix_fmt",
            pix_fmt,
            "-colorspace",
            "bt709",
            "-color_primaries",
            "bt709",
            "-color_trc",
            "bt709",
            "-color_range",
            "tv",
        ] {
            a.push(s.into());
        }
        if codec != VideoCodec::Vp9 {
            a.push("-movflags".into());
            a.push("+faststart".into());
        }
        a.push("-f".into());
        a.push(codec.extension().into());
        if self.audio.is_some() {
            let audio: &[&str] = match codec {
                VideoCodec::H264 => &["-c:a", "aac", "-b:a", AUDIO_BITRATE],
                VideoCodec::ProRes4444 => &["-c:a", "pcm_s24le"],
                VideoCodec::Vp9 => &["-c:a", "libopus", "-b:a", AUDIO_BITRATE],
            };
            for s in audio {
                a.push((*s).into());
            }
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
    /// The stream carries alpha (a `yuva*` pixel format, or VP9 `alpha_mode=1`).
    pub alpha: bool,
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
    #[serde(default)]
    tags: std::collections::BTreeMap<String, String>,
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
            "stream=codec_name,width,height,pix_fmt,nb_read_packets,color_space,color_primaries,color_transfer,color_range:stream_tags=alpha_mode:format=duration",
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
    let pix_fmt = s.pix_fmt.unwrap_or_default();
    let alpha =
        pix_fmt.starts_with("yuva") || s.tags.get("alpha_mode").map(String::as_str) == Some("1");
    Ok(ProbeInfo {
        codec_name: s.codec_name.ok_or_else(|| missing("codec_name"))?,
        width: s.width.ok_or_else(|| missing("width"))?,
        height: s.height.ok_or_else(|| missing("height"))?,
        pix_fmt,
        alpha,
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
    /// Matroska/WebM keeps stream durations as a `DURATION` tag.
    #[serde(default)]
    tags: std::collections::BTreeMap<String, String>,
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
            "stream=codec_type,codec_name,sample_rate,channels,duration:stream_tags=DURATION",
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
            .or_else(|| s.tags.get("DURATION").and_then(|d| parse_hms(d)))
            .ok_or_else(|| missing("duration"))?,
    }))
}

/// "HH:MM:SS.fraction" (Matroska DURATION tag) -> seconds.
fn parse_hms(v: &str) -> Option<f64> {
    let mut parts = v.trim().split(':');
    let (h, m, sec) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() {
        return None;
    }
    let h: u32 = h.parse().ok()?;
    let m: u32 = m.parse().ok()?;
    let sec: f64 = sec.parse().ok()?;
    (m < 60 && (0.0..60.0).contains(&sec))
        .then(|| f64::from(h) * 3600.0 + f64::from(m) * 60.0 + sec)
}

/// Check the audio stream: the codec's audio format (AAC, PCM or Opus),
/// 48 kHz stereo, duration within one video frame.
pub fn verify_audio(
    info: &AudioStreamInfo,
    codec: VideoCodec,
    fps: u32,
    frames: u32,
) -> Result<(), EncodeError> {
    let mut problems = Vec::new();
    let want = codec.audio_probe_name();
    if info.codec_name != want {
        problems.push(format!("audio codec {} != {want}", info.codec_name));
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

/// What an encoded file must contain.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Expected {
    pub codec: VideoCodec,
    pub alpha: bool,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub frames: u32,
}

impl Expected {
    pub fn of(config: &EncoderConfig, frames: u32) -> Self {
        Expected {
            codec: config.codec,
            alpha: config.alpha,
            width: config.width,
            height: config.height,
            fps: config.fps,
            frames,
        }
    }
}

/// Check an encoded file against what was rendered: codec, alpha,
/// dimensions, exact frame count and duration within one frame of
/// `frames / fps`.
pub fn verify(info: &ProbeInfo, e: &Expected) -> Result<(), EncodeError> {
    let Expected {
        codec,
        alpha,
        width,
        height,
        fps,
        frames,
    } = *e;
    let mut problems = Vec::new();
    if info.codec_name != codec.probe_name() {
        problems.push(format!(
            "codec {} != {}",
            info.codec_name,
            codec.probe_name()
        ));
    }
    if info.alpha != alpha {
        problems.push(format!(
            "alpha channel {} (expected {})",
            if info.alpha { "present" } else { "missing" },
            if alpha { "present" } else { "none" }
        ));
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
            codec: VideoCodec::H264,
            alpha: false,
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
            master_gain_db: 0.0,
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

    fn exp() -> Expected {
        Expected {
            codec: VideoCodec::H264,
            alpha: false,
            width: 320,
            height: 240,
            fps: 30,
            frames: 60,
        }
    }

    #[test]
    fn verify_checks_everything() {
        let ok = ProbeInfo {
            codec_name: "h264".into(),
            width: 320,
            height: 240,
            pix_fmt: "yuv420p".into(),
            alpha: false,
            frames: 60,
            duration: 2.0,
            color_space: Some("bt709".into()),
            color_primaries: Some("bt709".into()),
            color_transfer: Some("bt709".into()),
            color_range: Some("tv".into()),
        };
        assert!(verify(&ok, &exp()).is_ok());
        assert!(verify(
            &ProbeInfo {
                frames: 59,
                ..ok.clone()
            },
            &exp()
        )
        .is_err());
        assert!(verify(
            &ProbeInfo {
                duration: 2.05,
                ..ok.clone()
            },
            &exp()
        )
        .is_err());
        assert!(verify(
            &ProbeInfo {
                codec_name: "hevc".into(),
                ..ok.clone()
            },
            &exp()
        )
        .is_err());
        assert!(verify(
            &ProbeInfo {
                color_primaries: Some("unknown".into()),
                ..ok
            },
            &exp()
        )
        .is_err());
    }

    fn args_of(c: &EncoderConfig) -> Vec<String> {
        c.args(Path::new("o"))
            .iter()
            .map(|s| s.to_string_lossy().into_owned())
            .collect()
    }

    #[test]
    fn codecs_pick_formats_and_validate_alpha() {
        assert_eq!(
            VideoCodec::parse("prores4444"),
            Some(VideoCodec::ProRes4444)
        );
        assert_eq!(VideoCodec::parse("av1"), None);
        assert_eq!(
            VideoCodec::for_extension(Path::new("a/b.WEBM")),
            Some(VideoCodec::Vp9)
        );
        assert_eq!(VideoCodec::for_extension(Path::new("x.mkv")), None);

        let prores = EncoderConfig {
            codec: VideoCodec::ProRes4444,
            alpha: true,
            width: 321,
            ..cfg()
        };
        assert!(prores.validate().is_ok(), "4:4:4 allows odd sizes");
        let a = args_of(&prores);
        for w in [
            ["-c:v", "prores_ks"],
            ["-profile:v", "4444"],
            ["-pix_fmt", "yuva444p10le"],
            ["-f", "mov"],
        ] {
            assert!(a.windows(2).any(|p| p == w), "{w:?} in {a:?}");
        }
        assert!(a.iter().any(|s| s.contains("format=yuva444p10le")));

        let vp9 = EncoderConfig {
            codec: VideoCodec::Vp9,
            alpha: true,
            crf: 63,
            ..cfg()
        };
        assert!(vp9.validate().is_ok());
        let a = args_of(&vp9);
        for w in [
            ["-c:v", "libvpx-vp9"],
            ["-crf", "63"],
            ["-pix_fmt", "yuva420p"],
            ["-f", "webm"],
        ] {
            assert!(a.windows(2).any(|p| p == w), "{w:?} in {a:?}");
        }
        assert!(!a.iter().any(|s| s == "-movflags"), "WebM has no movflags");
        assert!(EncoderConfig {
            crf: 64,
            ..vp9.clone()
        }
        .validate()
        .is_err());
        assert!(EncoderConfig { width: 321, ..vp9 }.validate().is_err());

        let h264_alpha = EncoderConfig {
            alpha: true,
            ..cfg()
        };
        assert!(h264_alpha.validate().is_err());
        let a = args_of(&cfg());
        assert!(a.windows(2).any(|p| p == ["-pix_fmt", "yuv420p"]));
    }

    #[test]
    fn audio_codec_follows_container_and_master_gain_enters_graph() {
        let plan = AudioPlan {
            tracks: vec![AudioInput {
                path: "a.wav".into(),
                demuxer: "wav".into(),
                start: 0.0,
                trim_start: 0.0,
                duration: None,
                gain_db: 0.0,
                fade_in: 0.0,
                fade_out: 0.0,
                length: 1.0,
            }],
            frames: 30,
            master_gain_db: -3.5,
        };
        assert!(plan
            .filter_graph(30)
            .contains("normalize=0,volume=-3.5dB:precision=double,atrim=end_sample=48000"));
        for (codec, want) in [
            (VideoCodec::H264, "aac"),
            (VideoCodec::ProRes4444, "pcm_s24le"),
            (VideoCodec::Vp9, "libopus"),
        ] {
            let c = EncoderConfig {
                codec,
                audio: Some(plan.clone()),
                ..cfg()
            };
            assert!(c.validate().is_ok());
            assert!(
                args_of(&c).windows(2).any(|p| p == ["-c:a", want]),
                "{codec:?}"
            );
        }
        let bad = EncoderConfig {
            audio: Some(AudioPlan {
                master_gain_db: f64::NAN,
                ..plan
            }),
            ..cfg()
        };
        assert!(bad.validate().is_err());
    }

    #[test]
    fn loudnorm_summary_parses_and_gain_respects_the_ceiling() {
        let log = "[Parsed_amix_3 @ 0x1] something {not json}\n\
            [Parsed_loudnorm_5 @ 0x600]\n{\n\t\"input_i\" : \"-23.40\",\n\t\"input_tp\" : \"-6.10\",\n\
            \t\"input_lra\" : \"1.00\",\n\t\"normalization_type\" : \"dynamic\"\n}\n";
        let m = parse_loudnorm(log).expect("parsed");
        assert_eq!((m.integrated, m.true_peak), (-23.4, -6.1));
        let silent = parse_loudnorm(
            "[Parsed_loudnorm_0 @ 0x1]\n{\"input_i\" : \"-inf\", \"input_tp\" : \"-inf\"}",
        )
        .expect("parsed");
        assert!(silent.integrated.is_infinite());
        assert_eq!(parse_loudnorm("no summary"), None);

        // Target reachable: +3.4 dB; ceiling-limited: -1 - (-6.1) = +5.1 dB
        // instead of +9.4 dB.
        assert!((loudness_gain(m, -20.0, 0.0) - 3.4).abs() < 1e-9);
        assert!((loudness_gain(m, -14.0, -1.0) - 5.1).abs() < 1e-9);
        // Attenuation is never limited by the ceiling.
        assert!((loudness_gain(m, -30.0, -1.0) + 6.6).abs() < 1e-9);
        assert_eq!(loudness_gain(silent, -14.0, -1.0), 0.0);
    }

    #[test]
    fn matroska_duration_tag_parses() {
        assert_eq!(parse_hms("00:00:02.008000000"), Some(2.008));
        assert_eq!(parse_hms("01:02:03.5"), Some(3723.5));
        assert_eq!(parse_hms("00:61:00"), None);
        assert_eq!(parse_hms("2.0"), None);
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
