use crate::error::CoreError;

/// Maximum width or height in pixels (PRD §5 default limit).
pub const MAX_DIMENSION: u32 = 4096;
/// Maximum total pixel count per frame (PRD §5 default limit, 16M).
pub const MAX_PIXELS: u64 = 16 * 1024 * 1024;

/// Configurable resource limits (PRD §5 defaults).
#[derive(Debug, Clone, PartialEq)]
pub struct Limits {
    pub max_duration_seconds: f64,
    pub max_nodes: usize,
    /// Maximum layer nesting depth (top-level layers are depth 1).
    pub max_depth: usize,
    pub max_total_keyframes: usize,
    pub max_text_chars: usize,
    pub max_composition_bytes: u64,
    pub max_asset_file_bytes: u64,
    pub max_decoded_asset_bytes: u64,
    /// Path commands per path layer or per SVG path/polyline.
    pub max_path_commands: usize,
    pub max_svg_bytes: u64,
    pub max_svg_elements: usize,
    /// Live offscreen layer bytes per frame (isolation, effects, masks).
    pub max_offscreen_bytes: u64,
    /// Static raster cache per renderer (filtered effect layers reused while
    /// their subtree is unchanged). 0 disables reuse; output is identical.
    pub max_raster_cache_bytes: u64,
    /// Audio tracks per composition.
    pub max_audio_tracks: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_duration_seconds: 300.0,
            max_nodes: 10_000,
            max_depth: 32,
            max_total_keyframes: 100_000,
            max_text_chars: 16_384,
            max_composition_bytes: 16 * 1024 * 1024,
            max_asset_file_bytes: 64 * 1024 * 1024,
            max_decoded_asset_bytes: 256 * 1024 * 1024,
            max_path_commands: 10_000,
            max_svg_bytes: 4 * 1024 * 1024,
            max_svg_elements: 10_000,
            max_offscreen_bytes: 256 * 1024 * 1024,
            max_raster_cache_bytes: 128 * 1024 * 1024,
            max_audio_tracks: 64,
        }
    }
}

/// Validated output frame dimensions in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameSize {
    width: u32,
    height: u32,
}

impl FrameSize {
    pub fn new(width: u32, height: u32) -> Result<Self, CoreError> {
        let in_range = |v: u32| (1..=MAX_DIMENSION).contains(&v);
        if !in_range(width)
            || !in_range(height)
            || u64::from(width) * u64::from(height) > MAX_PIXELS
        {
            return Err(CoreError::InvalidFrameSize { width, height });
        }
        Ok(Self { width, height })
    }

    pub fn width(self) -> u32 {
        self.width
    }

    pub fn height(self) -> u32 {
        self.height
    }

    /// Bytes of a tightly packed RGBA8888 frame (bounded by MAX_PIXELS * 4).
    pub fn rgba_byte_len(self) -> usize {
        self.width as usize * self.height as usize * 4
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_size_accepts_limits() {
        assert!(FrameSize::new(1, 1).is_ok());
        assert!(FrameSize::new(4096, 4096).is_ok());
        assert_eq!(
            FrameSize::new(320, 240).map(FrameSize::rgba_byte_len),
            Ok(307_200)
        );
    }

    #[test]
    fn frame_size_rejects_out_of_range() {
        for (w, h) in [(0, 240), (320, 0), (4097, 1), (1, 4097)] {
            assert_eq!(
                FrameSize::new(w, h),
                Err(CoreError::InvalidFrameSize {
                    width: w,
                    height: h
                })
            );
        }
    }
}
