//! Compositing model (M2B.3).
//!
//! Order per node, documented in docs/adr/0007-compositing.md:
//! content → group `clipPath` → `effects` in list order → group `mask`
//! → `opacity` → `blendMode` into the parent.

use crate::{color::Rgba8, compile::Prop, path_data::PathCmd, vector::FillRule};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BlendMode {
    #[default]
    Normal,
    Multiply,
    Screen,
    /// Additive (Skia `Plus`): `min(1, src + dst)` per premultiplied channel.
    Add,
}

/// How blur and drop-shadow effects are computed (composition-wide).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BlurQuality {
    /// Full-resolution Gaussian: the pixel-exact reference.
    #[default]
    Exact,
    /// Sigma >= `FAST_BLUR_MIN_SIGMA` is blurred at 1/k resolution
    /// (k = 2 below sigma 24, else 4) and scaled back, so the reduced sigma
    /// stays >= 5 (Skia's box approximation is coarse below that); smaller
    /// sigmas stay exact. Deterministic, but not pixel-identical to `Exact`.
    Fast,
}

/// Smallest sigma that `BlurQuality::Fast` downsamples.
pub const FAST_BLUR_MIN_SIGMA: f64 = 10.0;

impl BlurQuality {
    /// Downsampling factor for a blur of `sigma` (`None` = full resolution).
    pub fn factor(self, sigma: f64) -> Option<f64> {
        match self {
            BlurQuality::Fast if sigma >= 24.0 => Some(4.0),
            BlurQuality::Fast if sigma >= FAST_BLUR_MIN_SIGMA => Some(2.0),
            _ => None,
        }
    }
}

/// Maximum entries in a node's `effects` list.
pub const MAX_EFFECTS: usize = 8;
/// Maximum blur/shadow sigma in local pixels.
pub const MAX_SIGMA: f64 = 100.0;
/// Maximum shadow offset per axis in local pixels.
pub const MAX_SHADOW_OFFSET: f64 = 1000.0;

#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    /// Gaussian blur of the isolated node; transparent outside (decal edges).
    Blur { sigma: Prop },
    /// Drop shadow from the isolated node's alpha, drawn beneath it.
    Shadow {
        dx: f64,
        dy: f64,
        sigma: Prop,
        color: Rgba8,
    },
}

impl Effect {
    pub fn sigma(&self) -> &Prop {
        match self {
            Effect::Blur { sigma } | Effect::Shadow { sigma, .. } => sigma,
        }
    }

    /// Local-pixel padding the effect may add around its input at time `t`
    /// (3 sigma plus the shadow offset), used to bound offscreen layers.
    pub fn padding(&self, t: f64, quality: BlurQuality) -> f64 {
        let sigma = self.sigma().sample(t).max(0.0);
        // Rescaling with linear sampling spreads by up to k pixels.
        let s = 3.0 * sigma + quality.factor(sigma).unwrap_or(0.0);
        match self {
            Effect::Blur { .. } => s,
            Effect::Shadow { dx, dy, .. } => s + dx.abs().max(dy.abs()),
        }
    }
}

/// Static path in the group's local coordinates.
#[derive(Debug, Clone, PartialEq)]
pub struct LocalPath {
    pub commands: Vec<PathCmd>,
    pub fill_rule: FillRule,
}

/// Alpha mask: the group is multiplied by the coverage of `path` times `opacity`.
#[derive(Debug, Clone, PartialEq)]
pub struct Mask {
    pub path: LocalPath,
    pub opacity: f64,
}
