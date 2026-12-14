//! Video asset probing and decoding with FFmpeg (P2.4).
//!
//! Frames are decoded sequentially from the start of the file to raw RGBA
//! (`-fps_mode passthrough`, one output frame per decoded frame), so frame
//! `i` is always the `i`-th decoded frame, whatever path reached it. A
//! decoder streams forward; a request for an earlier frame restarts it.
//! There is no seeking: `-ss` results depend on keyframe placement, while a
//! full decode is deterministic.

use std::{
    collections::VecDeque,
    io::{ErrorKind, Read},
    path::{Path, PathBuf},
    process::{Child, ChildStdout, Command, Stdio},
    sync::{Arc, Mutex},
};

use fluxframe_core::{VideoError, VideoInfo, VideoSource};
use serde::Deserialize;

use crate::EncodeError;

/// Demuxers accepted for video assets (single-file containers only; never
/// playlists or concat, which could reference other files).
pub const VIDEO_DEMUXERS: [&str; 3] = ["mov", "matroska", "avi"];

/// Probed facts about a local video file.
#[derive(Debug, Clone, PartialEq)]
pub struct VideoAssetInfo {
    pub demuxer: String,
    pub info: VideoInfo,
}

#[derive(Deserialize)]
struct ProbeJson {
    #[serde(default)]
    streams: Vec<ProbeStream>,
    format: Option<ProbeFormat>,
}

#[derive(Deserialize)]
struct ProbeStream {
    codec_type: Option<String>,
    width: Option<u32>,
    height: Option<u32>,
    avg_frame_rate: Option<String>,
    nb_read_frames: Option<String>,
}

#[derive(Deserialize)]
struct ProbeFormat {
    format_name: Option<String>,
}

fn file_url(file: &Path) -> std::ffi::OsString {
    let mut url = std::ffi::OsString::from("file:");
    url.push(file.as_os_str());
    url
}

/// Parse an FFmpeg rational such as `30000/1001`; `None` for `0/0` or junk.
pub fn parse_rate(s: &str) -> Option<(u32, u32)> {
    let (n, d) = s.split_once('/')?;
    let (n, d) = (n.trim().parse::<u32>().ok()?, d.trim().parse::<u32>().ok()?);
    (n > 0 && d > 0).then_some((n, d))
}

/// Probe the first video stream. Frames are counted by decoding
/// (`-count_frames`), so the count matches what the decoder will deliver.
pub fn probe_video(ffprobe: &Path, file: &Path) -> Result<VideoAssetInfo, EncodeError> {
    let out = Command::new(ffprobe)
        .args(["-v", "error", "-protocol_whitelist", "file"])
        .args(["-select_streams", "v:0", "-count_frames"])
        .args([
            "-show_entries",
            "stream=codec_type,width,height,avg_frame_rate,nb_read_frames:format=format_name",
        ])
        .args(["-of", "json"])
        .arg(file_url(file))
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
    let names = parsed
        .format
        .and_then(|f| f.format_name)
        .unwrap_or_default();
    let demuxer = names
        .split(',')
        .find(|n| VIDEO_DEMUXERS.contains(n))
        .ok_or_else(|| {
            EncodeError::Probe(format!(
                "container {names:?} is not supported for video (allowed: {})",
                VIDEO_DEMUXERS.join(", ")
            ))
        })?
        .to_owned();
    let s = parsed
        .streams
        .into_iter()
        .find(|s| s.codec_type.as_deref() == Some("video"))
        .ok_or_else(|| EncodeError::Probe("no video stream".into()))?;
    let (fps_num, fps_den) = s
        .avg_frame_rate
        .as_deref()
        .and_then(parse_rate)
        .ok_or_else(|| EncodeError::Probe("unknown frame rate".into()))?;
    let frame_count = s
        .nb_read_frames
        .and_then(|n| n.parse::<u64>().ok())
        .filter(|&n| n > 0)
        .ok_or_else(|| EncodeError::Probe("no decodable frames".into()))?;
    Ok(VideoAssetInfo {
        demuxer,
        info: VideoInfo {
            width: s.width.unwrap_or(0),
            height: s.height.unwrap_or(0),
            fps_num,
            fps_den,
            frame_count,
        },
    })
}

/// Forward-streaming RGBA decoder for one video file.
pub struct VideoDecoder {
    ffmpeg: PathBuf,
    path: PathBuf,
    demuxer: String,
    info: VideoInfo,
    child: Option<(Child, ChildStdout)>,
    /// Index of the next frame the pipe will deliver.
    next: u64,
    /// Frame currently in `frame` (always `next - 1` when `Some`).
    have: Option<u64>,
    frame: Vec<u8>,
    scratch: Vec<u8>,
}

impl VideoDecoder {
    pub fn new(ffmpeg: &Path, path: &Path, asset: &VideoAssetInfo) -> Self {
        Self {
            ffmpeg: ffmpeg.to_owned(),
            path: path.to_owned(),
            demuxer: asset.demuxer.clone(),
            info: asset.info,
            child: None,
            next: 0,
            have: None,
            frame: Vec::new(),
            scratch: Vec::new(),
        }
    }

    fn stop(&mut self) {
        if let Some((mut child, stdout)) = self.child.take() {
            drop(stdout);
            let _ = child.kill();
            let _ = child.wait();
        }
        self.next = 0;
        self.have = None;
    }

    fn start(&mut self) -> Result<(), String> {
        self.stop();
        let mut child = Command::new(&self.ffmpeg)
            .args(["-nostdin", "-v", "error", "-protocol_whitelist", "file"])
            .args(["-f", &self.demuxer, "-i"])
            .arg(file_url(&self.path))
            .args(["-map", "0:v:0", "-an", "-sn", "-dn"])
            .args(["-fps_mode", "passthrough", "-pix_fmt", "rgba"])
            .args(["-f", "rawvideo", "pipe:1"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("cannot start {}: {e}", self.ffmpeg.display()))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| "decoder has no stdout".to_string())?;
        self.child = Some((child, stdout));
        Ok(())
    }

    /// RGBA of frame `index` (clamped to the last frame).
    pub fn frame(&mut self, index: u64) -> Result<&[u8], String> {
        let target = index.min(self.info.frame_count.saturating_sub(1));
        if self.have == Some(target) {
            return Ok(&self.frame);
        }
        if self.child.is_none() || self.next > target {
            self.start()?;
        }
        let bytes = self.info.rgba_bytes();
        while self.next <= target {
            // After a swap `scratch` holds the previous frame (or is empty).
            self.scratch.resize(bytes, 0);
            let Some((_, stdout)) = self.child.as_mut() else {
                return Err("decoder is not running".into());
            };
            match stdout.read_exact(&mut self.scratch) {
                Ok(()) => {}
                Err(e) if e.kind() == ErrorKind::UnexpectedEof => {
                    let got = self.next;
                    self.stop();
                    return Err(format!(
                        "decoding ended after {got} of {} frames",
                        self.info.frame_count
                    ));
                }
                Err(e) => {
                    self.stop();
                    return Err(format!("reading decoded frames: {e}"));
                }
            }
            std::mem::swap(&mut self.frame, &mut self.scratch);
            self.have = Some(self.next);
            self.next += 1;
        }
        Ok(&self.frame)
    }
}

impl Drop for VideoDecoder {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Decoders shared by all render threads: each frame is decoded once and
/// kept in a small ring of recent frames per asset. Render threads claim
/// frames in increasing order (see `parallel`), so requests arrive nearly in
/// order; a request older than the ring restarts that asset's decoder, which
/// is slow but returns the same frame (decoding is deterministic).
pub struct SharedVideoDecoders {
    ids: Vec<String>,
    infos: Vec<VideoInfo>,
    state: Mutex<Vec<AssetState>>,
}

struct AssetState {
    decoder: VideoDecoder,
    /// Recent frames, ascending indices (gaps after a forward jump).
    ring: VecDeque<(u64, Arc<Vec<u8>>)>,
    capacity: usize,
}

impl AssetState {
    fn get(&mut self, index: u64) -> Result<Arc<Vec<u8>>, String> {
        let target = index.min(self.decoder.info.frame_count.saturating_sub(1));
        if let Some((_, f)) = self.ring.iter().find(|(i, _)| *i == target) {
            return Ok(Arc::clone(f));
        }
        // Not in the ring: everything newer than `target` is dropped when the
        // decoder restarts; frames between are pushed as they stream past.
        if self.ring.back().is_some_and(|(i, _)| *i > target) {
            self.ring.clear();
        }
        let from = self.ring.back().map_or(0, |(i, _)| i + 1).max(
            // Skip frames far below `target` without keeping them.
            target.saturating_sub(self.capacity as u64 - 1),
        );
        for i in from..=target {
            let f = Arc::new(self.decoder.frame(i)?.to_vec());
            if self.ring.len() == self.capacity {
                self.ring.pop_front();
            }
            self.ring.push_back((i, f));
        }
        self.ring
            .back()
            .map(|(_, f)| Arc::clone(f))
            .ok_or_else(|| "no frame decoded".to_string())
    }
}

impl SharedVideoDecoders {
    /// `assets` in `CompiledScene::videos` order: (id, path, probe result).
    /// `ring` frames are kept per asset (at least 2); size it to the number of
    /// frames in flight so out-of-order requests stay in the ring.
    pub fn new(
        ffmpeg: &Path,
        assets: &[(String, PathBuf, VideoAssetInfo)],
        ring: usize,
    ) -> Arc<Self> {
        Arc::new(Self {
            ids: assets.iter().map(|(id, _, _)| id.clone()).collect(),
            infos: assets.iter().map(|(_, _, a)| a.info).collect(),
            state: Mutex::new(
                assets
                    .iter()
                    .map(|(_, path, info)| AssetState {
                        decoder: VideoDecoder::new(ffmpeg, path, info),
                        ring: VecDeque::new(),
                        capacity: ring.max(2),
                    })
                    .collect(),
            ),
        })
    }

    /// A per-thread handle implementing [`VideoSource`].
    pub fn handle(self: &Arc<Self>) -> FfmpegVideoSource {
        FfmpegVideoSource {
            shared: Arc::clone(self),
            current: vec![None; self.infos.len()],
        }
    }

    fn frame(&self, asset: usize, index: u64) -> Result<Arc<Vec<u8>>, VideoError> {
        let id = self.ids.get(asset).cloned().unwrap_or_default();
        let err = |message: String| VideoError::Decode {
            asset: id.clone(),
            message,
        };
        let mut st = self
            .state
            .lock()
            .map_err(|_| err("decoder state poisoned by a panic".into()))?;
        let a = st
            .get_mut(asset)
            .ok_or_else(|| err("unknown asset index".into()))?;
        a.get(index).map_err(err)
    }
}

/// Per-thread [`VideoSource`] over [`SharedVideoDecoders`].
pub struct FfmpegVideoSource {
    shared: Arc<SharedVideoDecoders>,
    /// Frame last returned per asset (keeps the borrowed bytes alive).
    current: Vec<Option<Arc<Vec<u8>>>>,
}

impl VideoSource for FfmpegVideoSource {
    fn info(&self, asset: usize) -> Option<VideoInfo> {
        self.shared.infos.get(asset).copied()
    }

    fn frame(&mut self, asset: usize, index: u64) -> Result<&[u8], VideoError> {
        let f = self.shared.frame(asset, index)?;
        let slot = self.current.get_mut(asset).ok_or(VideoError::Decode {
            asset: asset.to_string(),
            message: "unknown asset index".into(),
        })?;
        Ok(slot.insert(f).as_slice())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clip() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../packages/schema/fixtures/valid/assets/clip.avi")
    }

    /// RGBA of pixel (x, y) in a 32-pixel-wide frame.
    fn px(f: &[u8], x: usize, y: usize) -> [u8; 4] {
        let o = (y * 32 + x) * 4;
        [f[o], f[o + 1], f[o + 2], f[o + 3]]
    }

    /// Uses `ffmpeg`/`ffprobe` from PATH and the generated AVI fixture
    /// (frame i: green = 40 + 16 i, white block starting at x = 2 i).
    #[test]
    fn decoder_streams_restarts_and_clamps_exactly() {
        let asset = probe_video(Path::new("ffprobe"), &clip()).expect("probe");
        assert_eq!(asset.demuxer, "avi");
        assert_eq!(
            (asset.info.width, asset.info.height, asset.info.frame_count),
            (32, 24, 12)
        );
        assert_eq!((asset.info.fps_num, asset.info.fps_den), (12, 1));
        let mut d = VideoDecoder::new(Path::new("ffmpeg"), &clip(), &asset);
        let mut seen = Vec::new();
        for i in [0u64, 1, 5, 5, 11, 3, 40, 0] {
            let f = d.frame(i).expect("frame").to_vec();
            assert_eq!(f.len(), 32 * 24 * 4);
            let want = i.min(11) as u8;
            assert_eq!(px(&f, 0, 0), [0, 40 + 16 * want, 200, 255], "frame {i}");
            assert_eq!(px(&f, 2 * usize::from(want), 9), [255; 4], "block of {i}");
            seen.push((want, f));
        }
        // Same index, same bytes, whatever path (forward, restart, clamp).
        for (a, fa) in &seen {
            for (b, fb) in &seen {
                assert_eq!(a == b, fa == fb);
            }
        }
    }

    #[test]
    fn shared_ring_serves_out_of_order_requests_identically() {
        let asset = probe_video(Path::new("ffprobe"), &clip()).expect("probe");
        let assets = vec![("clip".to_string(), clip(), asset.clone())];
        let mut direct = VideoDecoder::new(Path::new("ffmpeg"), &clip(), &asset);
        let shared = SharedVideoDecoders::new(Path::new("ffmpeg"), &assets, 3);
        let (mut a, mut b) = (shared.handle(), shared.handle());
        // In-ring reordering, a jump past the ring, a request older than the
        // ring (restart) and clamping past the end.
        for (h, i) in [
            (0, 2u64),
            (1, 1),
            (0, 0),
            (1, 3),
            (0, 9),
            (1, 8),
            (0, 2),
            (1, 30),
        ] {
            let src = if h == 0 { &mut a } else { &mut b };
            let got = src.frame(0, i).expect("shared").to_vec();
            assert_eq!(got, direct.frame(i).expect("direct"), "frame {i}");
        }
    }

    #[test]
    fn parse_rate_accepts_fractions_only() {
        assert_eq!(parse_rate("30000/1001"), Some((30000, 1001)));
        assert_eq!(parse_rate("25/1"), Some((25, 1)));
        assert_eq!(parse_rate("0/0"), None);
        assert_eq!(parse_rate("30"), None);
        assert_eq!(parse_rate("a/b"), None);
    }
}
