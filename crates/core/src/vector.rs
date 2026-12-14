//! Vector paint and stroke types shared by layers and SVG assets.

use crate::{color::Rgba8, compile::Prop};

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

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GradientStop {
    /// In `[0, 1]`, non-decreasing across stops.
    pub offset: f64,
    pub color: Rgba8,
}

/// Fill paint in the layer's local pixel coordinates. Gradients interpolate
/// unpremultiplied sRGB and clamp outside the stop range.
#[derive(Debug, Clone, PartialEq)]
pub enum Fill {
    Solid(Rgba8),
    Linear {
        from: [f64; 2],
        to: [f64; 2],
        stops: Vec<GradientStop>,
    },
    Radial {
        center: [f64; 2],
        radius: f64,
        stops: Vec<GradientStop>,
    },
}

/// Explicit stroke, centered on the geometry and drawn after the fill.
#[derive(Debug, Clone, PartialEq)]
pub struct Stroke {
    pub color: Rgba8,
    /// Width in local pixels; 0 draws nothing (never a hairline).
    pub width: Prop,
    pub cap: StrokeCap,
    pub join: StrokeJoin,
    pub miter_limit: f64,
}
