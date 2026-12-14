//! Video layers (P2.4): the decoding interface and the pure mapping from
//! composition time to source frame. Decoding lives outside the core (FFmpeg
//! in the encoder crate), so scene evaluation stays independent of it.

use thiserror::Error;

/// Facts about a video asset needed to map time to frames.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VideoInfo {
    pub width: u32,
    pub height: u32,
    /// Frame rate as a fraction (`avg_frame_rate`); the source is treated as
    /// constant frame rate.
    pub fps_num: u32,
    pub fps_den: u32,
    /// Decodable frames (counted by decoding, not estimated).
    pub frame_count: u64,
}

/// Tolerance for float time products that should land exactly on a frame.
const FRAME_EPSILON: f64 = 1e-9;

impl VideoInfo {
    /// Frame shown at `seconds` of source time: `floor(seconds × fps)`,
    /// clamped at 0, then wrapped (`looped`) or held on the last frame.
    pub fn frame_index(&self, seconds: f64, looped: bool) -> u64 {
        if self.frame_count == 0 || self.fps_den == 0 {
            return 0;
        }
        let fps = f64::from(self.fps_num) / f64::from(self.fps_den);
        let raw = (seconds.max(0.0) * fps + FRAME_EPSILON).floor();
        // `as` saturates: +inf and huge values become u64::MAX, NaN becomes 0.
        let idx = raw as u64;
        if looped {
            idx % self.frame_count
        } else {
            idx.min(self.frame_count - 1)
        }
    }

    pub fn rgba_bytes(&self) -> usize {
        self.width as usize * self.height as usize * 4
    }
}

#[derive(Debug, Error)]
pub enum VideoError {
    #[error("video asset {asset}: {message}")]
    Decode { asset: String, message: String },
    #[error("video layers need a video decoder (FFmpeg); none was configured")]
    NoDecoder,
}

/// Decoded frames for the scene's video assets (indices into
/// `CompiledScene::videos`). One instance per render thread. Frames must be
/// a pure function of `(asset, index)`: implementations may stream forward
/// and restart, but never return a different frame for the same index.
pub trait VideoSource {
    fn info(&self, asset: usize) -> Option<VideoInfo>;
    /// Unpremultiplied RGBA, `info.rgba_bytes()` long, rows top to bottom.
    fn frame(&mut self, asset: usize, index: u64) -> Result<&[u8], VideoError>;
}

/// Builds one [`VideoSource`] per render thread.
pub type VideoSourceFactory = dyn Fn() -> Result<Box<dyn VideoSource>, VideoError> + Sync;

#[cfg(test)]
mod tests {
    use super::*;

    fn info(num: u32, den: u32, frames: u64) -> VideoInfo {
        VideoInfo {
            width: 2,
            height: 2,
            fps_num: num,
            fps_den: den,
            frame_count: frames,
        }
    }

    #[test]
    fn frame_index_floors_holds_and_loops() {
        let v = info(30, 1, 10);
        assert_eq!(v.frame_index(0.0, false), 0);
        assert_eq!(v.frame_index(-1.0, false), 0);
        // Exactly on a frame boundary despite float error (0.1 * 30).
        assert_eq!(v.frame_index(0.1, false), 3);
        assert_eq!(v.frame_index(0.0999, false), 2);
        assert_eq!(v.frame_index(5.0, false), 9);
        assert_eq!(v.frame_index(10.0 / 30.0, true), 0);
        assert_eq!(v.frame_index(11.0 / 30.0, true), 1);
        // NTSC rate: frame 1001 of 30000/1001 starts at exactly 1001/(30000/1001) s.
        let ntsc = info(30000, 1001, 100_000);
        assert_eq!(ntsc.frame_index(1001.0 * 1001.0 / 30000.0, false), 1001);
        assert_eq!(info(30, 1, 0).frame_index(1.0, false), 0);
        assert_eq!(v.frame_index(f64::INFINITY, false), 9);
    }
}
