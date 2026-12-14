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
    pub fn padding(&self, t: f64) -> f64 {
        let s = 3.0 * self.sigma().sample(t).max(0.0);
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
