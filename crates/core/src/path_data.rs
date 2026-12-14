//! SVG path-data subset parser: M/L/H/V/C/Q/Z and their relative forms.
//!
//! Output is absolute, normalized commands (`H`/`V` become `LineTo`). Arcs (A)
//! and smooth curves (S/T) are rejected with an explicit error. Grammar
//! follows SVG 1.1 path data: implicit repetition of the previous command,
//! `,`/whitespace separators, numbers like `-.5e-3`, and "10-5" / ".5.5"
//! compaction.

use thiserror::Error;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PathCmd {
    MoveTo(f64, f64),
    LineTo(f64, f64),
    QuadTo(f64, f64, f64, f64),
    CubicTo(f64, f64, f64, f64, f64, f64),
    Close,
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum PathDataError {
    #[error("path data is empty")]
    Empty,
    #[error("path data must start with a moveto (M/m) command")]
    MissingMoveTo,
    #[error("unsupported path command '{0}' at offset {1} (supported: M L H V C Q Z, absolute or relative; arcs A and smooth curves S/T are not supported)")]
    Unsupported(char, usize),
    #[error("unexpected character '{0}' at offset {1}")]
    Unexpected(char, usize),
    #[error("command '{0}' at offset {1} expects {2} numbers per segment")]
    MissingArgs(char, usize, usize),
    #[error("invalid or non-finite number at offset {0}")]
    BadNumber(usize),
    #[error("path has {0} commands; limit is {1}")]
    TooManyCommands(usize, usize),
}

struct Lexer<'a> {
    s: &'a [u8],
    i: usize,
}

impl Lexer<'_> {
    fn skip_ws(&mut self, allow_comma: bool) {
        let mut comma = false;
        while let Some(&c) = self.s.get(self.i) {
            if c == b' ' || c == b'\t' || c == b'\n' || c == b'\r' || c == b'\x0C' {
                self.i += 1;
            } else if allow_comma && c == b',' && !comma {
                comma = true;
                self.i += 1;
            } else {
                break;
            }
        }
    }

    fn peek(&self) -> Option<u8> {
        self.s.get(self.i).copied()
    }

    fn at_number(&self) -> bool {
        matches!(self.peek(), Some(b'0'..=b'9' | b'.' | b'-' | b'+'))
    }

    fn number(&mut self) -> Result<f64, PathDataError> {
        let start = self.i;
        let mut j = self.i;
        let s = self.s;
        if matches!(s.get(j), Some(b'+' | b'-')) {
            j += 1;
        }
        let int_start = j;
        while matches!(s.get(j), Some(b'0'..=b'9')) {
            j += 1;
        }
        let mut digits = j > int_start;
        if s.get(j) == Some(&b'.') {
            j += 1;
            let frac_start = j;
            while matches!(s.get(j), Some(b'0'..=b'9')) {
                j += 1;
            }
            digits |= j > frac_start;
        }
        if !digits {
            return Err(PathDataError::BadNumber(start));
        }
        if matches!(s.get(j), Some(b'e' | b'E')) {
            let mut k = j + 1;
            if matches!(s.get(k), Some(b'+' | b'-')) {
                k += 1;
            }
            let exp_start = k;
            while matches!(s.get(k), Some(b'0'..=b'9')) {
                k += 1;
            }
            if k > exp_start {
                j = k;
            }
        }
        let text =
            std::str::from_utf8(&s[start..j]).map_err(|_| PathDataError::BadNumber(start))?;
        let v: f64 = text.parse().map_err(|_| PathDataError::BadNumber(start))?;
        if !v.is_finite() {
            return Err(PathDataError::BadNumber(start));
        }
        self.i = j;
        Ok(v)
    }
}

/// Parse SVG path data into absolute commands, rejecting more than `max_commands`.
pub fn parse_path_data(d: &str, max_commands: usize) -> Result<Vec<PathCmd>, PathDataError> {
    let mut lx = Lexer {
        s: d.as_bytes(),
        i: 0,
    };
    let mut out: Vec<PathCmd> = Vec::new();
    let (mut cx, mut cy) = (0.0_f64, 0.0_f64); // current point
    let (mut sx, mut sy) = (0.0_f64, 0.0_f64); // subpath start
    let mut cmd: Option<(u8, usize)> = None;

    lx.skip_ws(false);
    if lx.peek().is_none() {
        return Err(PathDataError::Empty);
    }
    loop {
        lx.skip_ws(false);
        let Some(c) = lx.peek() else { break };
        let at = lx.i;
        if c.is_ascii_alphabetic() {
            lx.i += 1;
            match c.to_ascii_uppercase() {
                b'M' | b'L' | b'H' | b'V' | b'C' | b'Q' | b'Z' => {}
                _ => return Err(PathDataError::Unsupported(c as char, at)),
            }
            if out.is_empty() && !c.eq_ignore_ascii_case(&b'M') {
                return Err(PathDataError::MissingMoveTo);
            }
            cmd = Some((c, at));
        } else if lx.at_number() {
            // Implicit repetition of the previous command.
            match cmd {
                None => return Err(PathDataError::MissingMoveTo),
                Some((b'Z' | b'z', _)) => return Err(PathDataError::Unexpected(c as char, at)),
                _ => {}
            }
        } else {
            return Err(PathDataError::Unexpected(c as char, at));
        }
        let Some((c, cat)) = cmd else {
            return Err(PathDataError::MissingMoveTo);
        };
        let rel = c.is_ascii_lowercase();
        let upper = c.to_ascii_uppercase();
        let argc = match upper {
            b'M' | b'L' => 2,
            b'H' | b'V' => 1,
            b'C' => 6,
            b'Q' => 4,
            _ => 0,
        };
        if upper == b'Z' {
            out.push(PathCmd::Close);
            cx = sx;
            cy = sy;
            // A number may not directly follow Z without a new command.
            cmd = Some((c, cat));
            lx.skip_ws(false);
            if lx.at_number() {
                return Err(PathDataError::Unexpected(
                    lx.peek().unwrap_or(b'?') as char,
                    lx.i,
                ));
            }
            continue;
        }
        let mut a = [0.0_f64; 6];
        for (k, slot) in a.iter_mut().take(argc).enumerate() {
            lx.skip_ws(k > 0);
            if !lx.at_number() {
                return Err(PathDataError::MissingArgs(c as char, cat, argc));
            }
            *slot = lx.number()?;
        }
        let (ox, oy) = if rel { (cx, cy) } else { (0.0, 0.0) };
        let p = match upper {
            b'M' => {
                cx = a[0] + ox;
                cy = a[1] + oy;
                sx = cx;
                sy = cy;
                // Subsequent pairs after a moveto are implicit linetos.
                cmd = Some((if rel { b'l' } else { b'L' }, cat));
                PathCmd::MoveTo(cx, cy)
            }
            b'L' => {
                cx = a[0] + ox;
                cy = a[1] + oy;
                PathCmd::LineTo(cx, cy)
            }
            b'H' => {
                cx = a[0] + ox;
                PathCmd::LineTo(cx, cy)
            }
            b'V' => {
                cy = a[0] + oy;
                PathCmd::LineTo(cx, cy)
            }
            b'C' => {
                let p = PathCmd::CubicTo(
                    a[0] + ox,
                    a[1] + oy,
                    a[2] + ox,
                    a[3] + oy,
                    a[4] + ox,
                    a[5] + oy,
                );
                cx = a[4] + ox;
                cy = a[5] + oy;
                p
            }
            _ => {
                let p = PathCmd::QuadTo(a[0] + ox, a[1] + oy, a[2] + ox, a[3] + oy);
                cx = a[2] + ox;
                cy = a[3] + oy;
                p
            }
        };
        out.push(p);
        if out.len() > max_commands {
            return Err(PathDataError::TooManyCommands(out.len(), max_commands));
        }
        lx.skip_ws(true);
    }
    if out.is_empty() {
        return Err(PathDataError::Empty);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use PathCmd::*;

    fn p(d: &str) -> Result<Vec<PathCmd>, PathDataError> {
        parse_path_data(d, 10_000)
    }

    #[test]
    fn absolute_and_relative() {
        assert_eq!(
            p("M10 20 L30 40 H50 V60 Z"),
            Ok(vec![
                MoveTo(10.0, 20.0),
                LineTo(30.0, 40.0),
                LineTo(50.0, 40.0),
                LineTo(50.0, 60.0),
                Close
            ])
        );
        assert_eq!(
            p("m10 20 l5 5 h10 v-5 z m1 1 l1 0"),
            Ok(vec![
                MoveTo(10.0, 20.0),
                LineTo(15.0, 25.0),
                LineTo(25.0, 25.0),
                LineTo(25.0, 20.0),
                Close,
                MoveTo(11.0, 21.0), // relative to subpath start after Z
                LineTo(12.0, 21.0),
            ])
        );
        assert_eq!(
            p("M0 0 C1 2 3 4 5 6 c1 1 2 2 3 3 Q7 7 8 8 q1 0 2 2"),
            Ok(vec![
                MoveTo(0.0, 0.0),
                CubicTo(1.0, 2.0, 3.0, 4.0, 5.0, 6.0),
                CubicTo(6.0, 7.0, 7.0, 8.0, 8.0, 9.0),
                QuadTo(7.0, 7.0, 8.0, 8.0),
                QuadTo(9.0, 8.0, 10.0, 10.0),
            ])
        );
    }

    #[test]
    fn implicit_repeats_and_compact_numbers() {
        assert_eq!(
            p("M0,0 10,10 20-5L1.5.5-.5e1,2"),
            Ok(vec![
                MoveTo(0.0, 0.0),
                LineTo(10.0, 10.0),
                LineTo(20.0, -5.0),
                LineTo(1.5, 0.5),
                LineTo(-5.0, 2.0)
            ])
        );
        assert_eq!(p("m1 1 2 2"), Ok(vec![MoveTo(1.0, 1.0), LineTo(3.0, 3.0)]));
    }

    #[test]
    fn errors() {
        assert_eq!(p(""), Err(PathDataError::Empty));
        assert_eq!(p("   "), Err(PathDataError::Empty));
        assert_eq!(p("L1 1"), Err(PathDataError::MissingMoveTo));
        assert_eq!(p("1 1"), Err(PathDataError::MissingMoveTo));
        assert_eq!(
            p("M0 0 A1 1 0 0 1 5 5"),
            Err(PathDataError::Unsupported('A', 5))
        );
        assert_eq!(p("M0 0 S1 1 2 2"), Err(PathDataError::Unsupported('S', 5)));
        assert_eq!(p("M0 0 t1 1"), Err(PathDataError::Unsupported('t', 5)));
        assert_eq!(p("M0 0 L1"), Err(PathDataError::MissingArgs('L', 5, 2)));
        assert_eq!(
            p("M0 0 C1 1 2 2 3"),
            Err(PathDataError::MissingArgs('C', 5, 6))
        );
        assert_eq!(p("M0 0 Z 5"), Err(PathDataError::Unexpected('5', 7)));
        assert_eq!(p("M0 0 L1 1 #"), Err(PathDataError::Unexpected('#', 10)));
        assert_eq!(p("M0 0 L. 1"), Err(PathDataError::BadNumber(6)));
        assert_eq!(p("M0 0 L1e999 1"), Err(PathDataError::BadNumber(6)));
        assert_eq!(p("M0,,0"), Err(PathDataError::MissingArgs('M', 0, 2)));
        assert_eq!(
            parse_path_data("M0 0 1 1 2 2", 2),
            Err(PathDataError::TooManyCommands(3, 2))
        );
    }
}
