//! SVG path-data parser: all SVG 1.1 commands (M L H V C S Q T A Z), absolute
//! and relative.
//!
//! Output is absolute, normalized commands: `H`/`V` become `LineTo`, `S`/`T`
//! become cubics/quads with the reflected control point, and arcs `A` become
//! cubic Béziers (at most 90° each, SVG implementation notes F.6). Grammar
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
    #[error("unsupported path command '{0}' at offset {1} (supported: M L H V C S Q T A Z, absolute or relative)")]
    Unsupported(char, usize),
    #[error("arc flag at offset {0} must be 0 or 1")]
    BadFlag(usize),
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

    /// Arc flags are a single `0`/`1` and may be written without separators.
    fn flag(&mut self) -> Result<bool, PathDataError> {
        match self.peek() {
            Some(b'0') => {
                self.i += 1;
                Ok(false)
            }
            Some(b'1') => {
                self.i += 1;
                Ok(true)
            }
            _ => Err(PathDataError::BadFlag(self.i)),
        }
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
    // Second control point of the previous C/S (for S) or Q/T (for T).
    let mut last_cubic: Option<(f64, f64)> = None;
    let mut last_quad: Option<(f64, f64)> = None;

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
                b'M' | b'L' | b'H' | b'V' | b'C' | b'S' | b'Q' | b'T' | b'A' | b'Z' => {}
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
            b'S' | b'Q' => 4,
            b'T' => 2,
            b'A' => 7,
            _ => 0,
        };
        if upper == b'Z' {
            out.push(PathCmd::Close);
            cx = sx;
            cy = sy;
            last_cubic = None;
            last_quad = None;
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
        let mut a = [0.0_f64; 7];
        for (k, slot) in a.iter_mut().take(argc).enumerate() {
            lx.skip_ws(k > 0);
            if upper == b'A' && (k == 3 || k == 4) {
                *slot = if lx.flag()? { 1.0 } else { 0.0 };
                continue;
            }
            if !lx.at_number() {
                return Err(PathDataError::MissingArgs(c as char, cat, argc));
            }
            *slot = lx.number()?;
        }
        let (ox, oy) = if rel { (cx, cy) } else { (0.0, 0.0) };
        let (prev_cubic, prev_quad) = (last_cubic.take(), last_quad.take());
        if upper == b'A' {
            let (x2, y2) = (a[5] + ox, a[6] + oy);
            arc_to_cubics(
                &mut out,
                (cx, cy),
                (a[0], a[1], a[2]),
                (a[3] != 0.0, a[4] != 0.0),
                (x2, y2),
            );
            cx = x2;
            cy = y2;
            if out.len() > max_commands {
                return Err(PathDataError::TooManyCommands(out.len(), max_commands));
            }
            lx.skip_ws(true);
            continue;
        }
        // Reflection of the previous control point about the current point
        // (the current point itself if the previous command was not a curve
        // of the same kind).
        let reflect = |prev: Option<(f64, f64)>| match prev {
            Some((px, py)) => (2.0 * cx - px, 2.0 * cy - py),
            None => (cx, cy),
        };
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
            b'S' => {
                let (x1, y1) = reflect(prev_cubic);
                let p = PathCmd::CubicTo(x1, y1, a[0] + ox, a[1] + oy, a[2] + ox, a[3] + oy);
                last_cubic = Some((a[0] + ox, a[1] + oy));
                cx = a[2] + ox;
                cy = a[3] + oy;
                p
            }
            b'T' => {
                let (x1, y1) = reflect(prev_quad);
                last_quad = Some((x1, y1));
                cx = a[0] + ox;
                cy = a[1] + oy;
                PathCmd::QuadTo(x1, y1, cx, cy)
            }
            b'C' => {
                last_cubic = Some((a[2] + ox, a[3] + oy));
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
                last_quad = Some((a[0] + ox, a[1] + oy));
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

/// Append an elliptical arc from `from` to `to` as cubics (SVG F.6.5/F.6.6:
/// endpoint to center parameterization, radii scaled up if too small).
/// Zero radii give a line; identical endpoints give nothing.
fn arc_to_cubics(
    out: &mut Vec<PathCmd>,
    from: (f64, f64),
    (rx, ry, rotation_deg): (f64, f64, f64),
    (large_arc, sweep): (bool, bool),
    to: (f64, f64),
) {
    let ((x1, y1), (x2, y2)) = (from, to);
    if x1 == x2 && y1 == y2 {
        return;
    }
    let (mut rx, mut ry) = (rx.abs(), ry.abs());
    if rx == 0.0 || ry == 0.0 {
        out.push(PathCmd::LineTo(x2, y2));
        return;
    }
    let (sin, cos) = rotation_deg.to_radians().sin_cos();
    let (dx, dy) = ((x1 - x2) / 2.0, (y1 - y2) / 2.0);
    let (x1p, y1p) = (cos * dx + sin * dy, -sin * dx + cos * dy);
    let lambda = (x1p * x1p) / (rx * rx) + (y1p * y1p) / (ry * ry);
    if lambda > 1.0 {
        let k = lambda.sqrt();
        rx *= k;
        ry *= k;
    }
    let num = rx * rx * ry * ry - rx * rx * y1p * y1p - ry * ry * x1p * x1p;
    let den = rx * rx * y1p * y1p + ry * ry * x1p * x1p;
    let mut coef = if den > 0.0 {
        (num / den).max(0.0).sqrt()
    } else {
        0.0
    };
    if large_arc == sweep {
        coef = -coef;
    }
    let (cxp, cyp) = (coef * rx * y1p / ry, -coef * ry * x1p / rx);
    let (ccx, ccy) = (
        cos * cxp - sin * cyp + (x1 + x2) / 2.0,
        sin * cxp + cos * cyp + (y1 + y2) / 2.0,
    );
    let angle = |ux: f64, uy: f64, vx: f64, vy: f64| (ux * vy - uy * vx).atan2(ux * vx + uy * vy);
    let (ux, uy) = ((x1p - cxp) / rx, (y1p - cyp) / ry);
    let (vx, vy) = ((-x1p - cxp) / rx, (-y1p - cyp) / ry);
    let theta1 = angle(1.0, 0.0, ux, uy);
    let mut dtheta = angle(ux, uy, vx, vy);
    let tau = std::f64::consts::TAU;
    if !sweep && dtheta > 0.0 {
        dtheta -= tau;
    } else if sweep && dtheta < 0.0 {
        dtheta += tau;
    }
    let n = (dtheta.abs() / (tau / 4.0) - 1e-9).ceil().max(1.0);
    let d = dtheta / n;
    let t = 4.0 / 3.0 * (d / 4.0).tan();
    let map = |u: f64, v: f64| {
        (
            ccx + rx * cos * u - ry * sin * v,
            ccy + rx * sin * u + ry * cos * v,
        )
    };
    let count = n as usize; // 1..=4
    for i in 0..count {
        let a1 = theta1 + d * i as f64;
        let a2 = a1 + d;
        let (s1, c1) = a1.sin_cos();
        let (s2, c2) = a2.sin_cos();
        let p1 = map(c1 - t * s1, s1 + t * c1);
        let p2 = map(c2 + t * s2, s2 - t * c2);
        let end = if i + 1 == count {
            (x2, y2)
        } else {
            map(c2, s2)
        };
        out.push(PathCmd::CubicTo(p1.0, p1.1, p2.0, p2.1, end.0, end.1));
    }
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
        assert_eq!(p("M0 0 B1 1"), Err(PathDataError::Unsupported('B', 5)));
        assert_eq!(p("M0 0 A1 1 0 2 1 5 5"), Err(PathDataError::BadFlag(12)));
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

    #[test]
    fn smooth_curves_reflect_the_previous_control_point() {
        assert_eq!(
            p("M0 0 C0 10 10 10 10 0 S20 -10 20 0"),
            Ok(vec![
                MoveTo(0.0, 0.0),
                CubicTo(0.0, 10.0, 10.0, 10.0, 10.0, 0.0),
                CubicTo(10.0, -10.0, 20.0, -10.0, 20.0, 0.0),
            ])
        );
        // S after a non-cubic: the first control point is the current point.
        assert_eq!(
            p("M0 0 L5 5 s5 5 10 0"),
            Ok(vec![
                MoveTo(0.0, 0.0),
                LineTo(5.0, 5.0),
                CubicTo(5.0, 5.0, 10.0, 10.0, 15.0, 5.0),
            ])
        );
        assert_eq!(
            p("M0 0 Q5 10 10 0 T20 0 t10 0"),
            Ok(vec![
                MoveTo(0.0, 0.0),
                QuadTo(5.0, 10.0, 10.0, 0.0),
                QuadTo(15.0, -10.0, 20.0, 0.0),
                QuadTo(25.0, 10.0, 30.0, 0.0),
            ])
        );
    }

    fn end(c: &PathCmd) -> (f64, f64) {
        match *c {
            CubicTo(_, _, _, _, x, y) | LineTo(x, y) | MoveTo(x, y) | QuadTo(_, _, x, y) => (x, y),
            Close => (f64::NAN, f64::NAN),
        }
    }

    #[test]
    fn arcs_become_cubics_on_the_ellipse() {
        // Half circle of radius 10 from (0,0) to (20,0): the two sweeps pass
        // through (10, ±10).
        let cmds = p("M0 0 A10 10 0 0 1 20 0").expect("arc");
        assert_eq!(cmds.len(), 3, "180° = two 90° cubics");
        let mid = end(&cmds[1]);
        assert!(
            (mid.0 - 10.0).abs() < 1e-9 && (mid.1.abs() - 10.0).abs() < 1e-9,
            "{mid:?}"
        );
        assert_eq!(end(&cmds[2]), (20.0, 0.0));
        // The other sweep goes through the opposite side.
        let other = p("M0 0 A10 10 0 0 0 20 0").expect("arc");
        assert!((end(&other[1]).1 + mid.1).abs() < 1e-9);
        // Compact flags, relative form, radii too small (scaled up to 10).
        let compact = p("m0 0a1 1 0 0120 0").expect("compact");
        assert_eq!(compact.len(), 3);
        assert_eq!(end(&compact[2]), (20.0, 0.0));
        // Large arc of a 90° chord: 270° = three cubics.
        assert_eq!(p("M10 0 A10 10 0 1 1 0 10").expect("large").len(), 4);
        // Degenerate cases.
        assert_eq!(
            p("M0 0 A0 5 0 0 1 5 5"),
            Ok(vec![MoveTo(0.0, 0.0), LineTo(5.0, 5.0)])
        );
        assert_eq!(p("M5 5 A3 3 0 0 1 5 5"), Ok(vec![MoveTo(5.0, 5.0)]));
    }

    #[test]
    fn arc_cubics_stay_on_the_circle() {
        // Rotated ellipse with equal radii = circle. From (30,0) to (0,30) the
        // centre is (0,0) or (30,30); the large arc with sweep 1 (clockwise,
        // y-down) uses (30,30). Every cubic midpoint (t = 0.5) lies within
        // 0.03% of the radius.
        let cmds = p("M30 0 A30 30 45 1 1 0 30").expect("arc");
        assert_eq!(cmds.len(), 4, "270° = three cubics");
        let mut prev = (30.0, 0.0);
        for c in &cmds[1..] {
            let CubicTo(x1, y1, x2, y2, x, y) = *c else {
                panic!("cubic")
            };
            let mx = 0.125 * prev.0 + 0.375 * x1 + 0.375 * x2 + 0.125 * x;
            let my = 0.125 * prev.1 + 0.375 * y1 + 0.375 * y2 + 0.125 * y;
            let r = ((mx - 30.0).powi(2) + (my - 30.0).powi(2)).sqrt();
            assert!((r - 30.0).abs() < 30.0 * 3e-4, "midpoint radius {r}");
            prev = (x, y);
        }
    }
}
