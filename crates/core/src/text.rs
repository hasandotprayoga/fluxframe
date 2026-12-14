//! Text layout options and per-cluster animation (M2B.4).

use crate::compile::Prop;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TextAlign {
    #[default]
    Left,
    Center,
    Right,
}

/// Base paragraph direction. `Auto` is resolved from the first strong
/// character (see [`resolve_direction`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TextDirection {
    #[default]
    Auto,
    Ltr,
    Rtl,
}

/// Maximum `fallbackFamilies` entries per text layer.
pub const MAX_FALLBACK_FAMILIES: usize = 8;
/// Maximum `clusterAnimation.stagger` in seconds.
pub const MAX_CLUSTER_STAGGER: f64 = 60.0;

/// Resolve `Auto` with a simplified Unicode bidi rule P2/P3: the first
/// strong character decides. Strong RTL = Hebrew, Arabic, Syriac, Thaana,
/// NKo, Samaritan, Mandaic and their presentation forms; strong LTR = any
/// other alphabetic character. No strong character → LTR.
pub fn resolve_direction(dir: TextDirection, text: &str) -> TextDirection {
    if dir != TextDirection::Auto {
        return dir;
    }
    for c in text.chars() {
        if is_strong_rtl(c) {
            return TextDirection::Rtl;
        }
        if c.is_alphabetic() {
            return TextDirection::Ltr;
        }
    }
    TextDirection::Ltr
}

fn is_strong_rtl(c: char) -> bool {
    matches!(u32::from(c),
        0x0590..=0x08FF      // Hebrew, Arabic, Syriac, Arabic Supplement, Thaana, NKo, Samaritan, Mandaic, Arabic Extended
        | 0xFB1D..=0xFDFF    // Hebrew and Arabic presentation forms A
        | 0xFE70..=0xFEFF    // Arabic presentation forms B
        | 0x10800..=0x10FFF  // historic RTL scripts
        | 0x1E800..=0x1EFFF) // Mende Kikakui, Adlam, Arabic math
        && !c.is_numeric()
        && !c.is_whitespace()
}

/// Template tracks applied to every shaped cluster; cluster `i` (visual
/// order: lines top to bottom, left to right within a line) samples the
/// template at `t - i * stagger`. Values are relative: `x`/`y` offset the
/// cluster, `scale`/`rotation` act about the cluster's bounds center,
/// `opacity` multiplies the layer opacity.
#[derive(Debug, Clone, PartialEq)]
pub struct ClusterAnimation {
    pub stagger: f64,
    pub x: Prop,
    pub y: Prop,
    pub scale: Prop,
    pub rotation: Prop,
    pub opacity: Prop,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClusterState {
    pub dx: f64,
    pub dy: f64,
    pub scale: f64,
    pub rotation: f64,
    pub opacity: f64,
}

impl ClusterAnimation {
    /// Pure function of `(index, t)`; same clamp policy as layers.
    pub fn state(&self, index: usize, t: f64) -> ClusterState {
        let local = t - index as f64 * self.stagger;
        ClusterState {
            dx: self.x.sample(local),
            dy: self.y.sample(local),
            scale: self.scale.sample(local).max(0.0),
            rotation: self.rotation.sample(local),
            opacity: self.opacity.sample(local).clamp(0.0, 1.0),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_direction_uses_first_strong_character() {
        use TextDirection::*;
        assert_eq!(resolve_direction(Auto, "Hello שלום"), Ltr);
        assert_eq!(resolve_direction(Auto, "שלום Hello"), Rtl);
        assert_eq!(resolve_direction(Auto, "123 مرحبا"), Rtl, "digits are weak");
        assert_eq!(
            resolve_direction(Auto, "  ٣٤٥"),
            Ltr,
            "Arabic-Indic digits are not strong"
        );
        assert_eq!(resolve_direction(Auto, "!!!"), Ltr);
        assert_eq!(resolve_direction(Rtl, "Hello"), Rtl);
    }
}
