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

#[cfg(test)]
mod tests {
    use super::*;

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
