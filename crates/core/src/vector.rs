//! Vector paint and stroke types shared by layers and SVG assets.

use crate::{color::ColorProp, compile::Prop};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FillRule {
    #[default]
    NonZero,
    EvenOdd,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StrokeCap {
    #[default]
    Butt,
    Round,
    Square,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StrokeJoin {
    #[default]
    Miter,
    Round,
    Bevel,
}

#[derive(Debug, Clone, PartialEq)]
pub struct GradientStop {
    /// In `[0, 1]`, non-decreasing across stops.
    pub offset: f64,
    pub color: ColorProp,
}

/// Fill paint in the layer's local pixel coordinates. Gradients interpolate
/// unpremultiplied sRGB and clamp outside the stop range.
#[derive(Debug, Clone, PartialEq)]
pub enum Fill {
    Solid(ColorProp),
    Linear {
        from: [f64; 2],
        to: [f64; 2],
        stops: Vec<GradientStop>,
    },
    /// `radius` is `[rx, ry]` (equal for a circle), both > 0.
    Radial {
        center: [f64; 2],
        radius: [f64; 2],
        stops: Vec<GradientStop>,
    },
    /// A tile repeated in both directions: `tile` drawn stretched into
    /// `size`, shifted by `offset` (layer-local pixels, animatable).
    Pattern {
        tile: PatternTile,
        size: [f64; 2],
        offset: [Prop; 2],
    },
}

/// Source of a pattern tile (index into the scene's assets of that type).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PatternTile {
    Svg(usize),
    Image(usize),
}

/// Explicit stroke, centered on the geometry and drawn after the fill.
#[derive(Debug, Clone, PartialEq)]
pub struct Stroke {
    pub color: ColorProp,
    /// Width in local pixels; 0 draws nothing (never a hairline).
    pub width: Prop,
    pub cap: StrokeCap,
    pub join: StrokeJoin,
    pub miter_limit: f64,
    /// Draw only part of the stroke (P2.2). `None` draws all of it.
    pub trim: Option<Trim>,
    /// Dash pattern, applied to the trimmed stroke. `None` = solid.
    pub dash: Option<Dash>,
}

/// Maximum entries in `stroke.dash`.
pub const MAX_DASH: usize = 16;

/// Dash pattern: alternating on/off lengths in local pixels (always an even
/// count; an odd authored list is repeated twice, as in SVG). `offset`
/// shifts the pattern along the path (positive = towards the start).
#[derive(Debug, Clone, PartialEq)]
pub struct Dash {
    pub intervals: Vec<f64>,
    pub offset: Prop,
}

/// Stroke trim, as fractions of the total path length (all contours in
/// order). `start` and `end` are clamped to [0, 1] when sampled; `offset`
/// shifts the visible segment along the path and wraps around it.
#[derive(Debug, Clone, PartialEq)]
pub struct Trim {
    pub start: Prop,
    pub end: Prop,
    pub offset: Prop,
}

impl Trim {
    /// The visible segment at `t` as `(from, length)`, with `from` in [0, 1)
    /// and `length` in [0, 1]. A segment that runs past 1 wraps to 0.
    pub fn segment(&self, t: f64) -> (f64, f64) {
        let start = self.start.sample(t).clamp(0.0, 1.0);
        let end = self.end.sample(t).clamp(0.0, 1.0);
        let length = (end - start).max(0.0);
        let from = (start + self.offset.sample(t)).rem_euclid(1.0);
        // rem_euclid can return 1.0 for tiny negative inputs.
        (if from >= 1.0 { 0.0 } else { from }, length)
    }
}

#[cfg(test)]
mod trim_tests {
    use super::*;

    fn trim(start: f64, end: f64, offset: f64) -> Trim {
        Trim {
            start: Prop::Static(start),
            end: Prop::Static(end),
            offset: Prop::Static(offset),
        }
    }

    #[test]
    fn segment_clamps_wraps_and_empties() {
        assert_eq!(trim(0.25, 0.75, 0.0).segment(0.0), (0.25, 0.5));
        assert_eq!(trim(0.0, 0.4, 0.8).segment(0.0).0, 0.8);
        // Offsets wrap in both directions.
        let (from, len) = trim(0.0, 0.25, -0.25).segment(0.0);
        assert!((from - 0.75).abs() < 1e-12 && (len - 0.25).abs() < 1e-12);
        assert_eq!(trim(0.5, 0.5, 3.0).segment(0.0), (0.5, 0.0));
        // end before start draws nothing; out-of-range values are clamped.
        assert_eq!(trim(0.8, 0.2, 0.0).segment(0.0).1, 0.0);
        assert_eq!(trim(-1.0, 2.0, 0.0).segment(0.0), (0.0, 1.0));
        // Tiny negative offsets never produce from == 1.
        assert!(trim(0.0, 0.5, -1e-18).segment(0.0).0 < 1.0);
    }
}
