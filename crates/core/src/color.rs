use crate::timeline::{Easing, Keyframe, Track};

/// Non-premultiplied sRGB color, 8 bits per channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Rgba8 {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Rgba8 {
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }

    pub const fn to_array(self) -> [u8; 4] {
        [self.r, self.g, self.b, self.a]
    }
}

/// Parse `#RRGGBB` or `#RRGGBBAA` (hex digits case-insensitive).
pub fn parse_color(s: &str) -> Option<Rgba8> {
    let hex = s.strip_prefix('#')?;
    if !(hex.len() == 6 || hex.len() == 8) || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let byte = |i: usize| u8::from_str_radix(hex.get(i..i + 2)?, 16).ok();
    Some(Rgba8 {
        r: byte(0)?,
        g: byte(2)?,
        b: byte(4)?,
        a: if hex.len() == 8 { byte(6)? } else { 255 },
    })
}

/// Animated color: one keyframe track per channel (r, g, b, a in 0..=255,
/// unpremultiplied sRGB) sharing times and easings. Channels are rounded to
/// the nearest integer and clamped after easing (Bézier/spring overshoot).
#[derive(Debug, Clone, PartialEq)]
pub struct ColorTrack {
    channels: [Track; 4],
}

impl ColorTrack {
    /// `None` if empty or times are not strictly increasing.
    pub fn new(keyframes: &[(f64, Rgba8, Easing)]) -> Option<Self> {
        let channel = |i: usize| {
            Track::new(
                keyframes
                    .iter()
                    .map(|(time, c, easing)| Keyframe {
                        time: *time,
                        value: f64::from(c.to_array()[i]),
                        easing: *easing,
                    })
                    .collect(),
            )
        };
        Some(Self {
            channels: [channel(0)?, channel(1)?, channel(2)?, channel(3)?],
        })
    }

    pub fn keyframe_count(&self) -> usize {
        self.channels[0].keyframes().len()
    }

    /// Pure function of `t`.
    pub fn sample(&self, t: f64) -> Rgba8 {
        let ch = |i: usize| self.channels[i].sample(t).round().clamp(0.0, 255.0) as u8;
        Rgba8 {
            r: ch(0),
            g: ch(1),
            b: ch(2),
            a: ch(3),
        }
    }
}

/// A color that is either fixed or animated.
#[derive(Debug, Clone, PartialEq)]
pub enum ColorProp {
    Static(Rgba8),
    Animated(ColorTrack),
}

impl ColorProp {
    pub fn sample(&self, t: f64) -> Rgba8 {
        match self {
            ColorProp::Static(c) => *c,
            ColorProp::Animated(track) => track.sample(t),
        }
    }

    pub fn is_animated(&self) -> bool {
        matches!(self, ColorProp::Animated(_))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn color_track_interpolates_channels_and_clamps() {
        let red = Rgba8::rgb(255, 0, 0);
        let blue = Rgba8 {
            r: 0,
            g: 0,
            b: 255,
            a: 0,
        };
        let t = ColorTrack::new(&[(0.0, red, Easing::Linear), (1.0, blue, Easing::Linear)])
            .expect("valid");
        assert_eq!(t.sample(-1.0), red);
        assert_eq!(
            t.sample(0.5),
            Rgba8 {
                r: 128,
                g: 0,
                b: 128,
                a: 128
            }
        );
        assert_eq!(t.sample(2.0), blue);
        // Overshooting easing is clamped per channel.
        let back = Easing::CubicBezier {
            x1: 0.3,
            y1: 2.0,
            x2: 0.6,
            y2: 1.0,
        };
        let o = ColorTrack::new(&[(0.0, red, back), (1.0, blue, Easing::Linear)]).expect("valid");
        // Before t = 1 the eased progress exceeds 1: blue saturates at 255
        // and red at 0 instead of wrapping.
        let mid = (1..20).map(|i| o.sample(f64::from(i) / 20.0));
        assert!(mid.clone().any(|c| c.b == 255 && c.r == 0));
        assert!(ColorTrack::new(&[]).is_none());
        assert!(
            ColorTrack::new(&[(1.0, red, Easing::Linear), (1.0, blue, Easing::Linear)]).is_none()
        );
    }

    #[test]
    fn parses_valid_colors() {
        assert_eq!(parse_color("#101010"), Some(Rgba8::rgb(16, 16, 16)));
        assert_eq!(
            parse_color("#7c3AED80"),
            Some(Rgba8 {
                r: 0x7c,
                g: 0x3a,
                b: 0xed,
                a: 0x80
            })
        );
    }

    #[test]
    fn rejects_invalid_colors() {
        for s in [
            "", "#", "101010", "#12345", "#1234567", "#GG0000", "#+1+1+1", "red", "#ééé",
        ] {
            assert_eq!(parse_color(s), None, "{s}");
        }
    }
}
