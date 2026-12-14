//! Path following (P2.5): a layer's position moves along a path by a
//! progress value (0–1 of the path length). The path is flattened once at
//! compile time into a polyline with cumulative lengths, so sampling is a
//! pure, platform-independent function (no renderer involved).

use crate::{compile::Prop, path_data::PathCmd};

/// Pieces per curve segment. Fixed (not adaptive) so the polyline does not
/// depend on float tolerances; 32 keeps the chord error far below a pixel for
/// curves up to a few thousand pixels.
const CURVE_PIECES: u32 = 32;

#[derive(Debug, Clone, PartialEq)]
pub struct MotionPath {
    /// Polyline vertices; a new contour starts where `jump` is true (no
    /// length between it and the previous vertex).
    points: Vec<(f64, f64)>,
    jump: Vec<bool>,
    /// Cumulative length at each vertex.
    lengths: Vec<f64>,
    pub progress: Prop,
    /// Add the path tangent angle (degrees, clockwise) to the rotation.
    pub auto_orient: bool,
}

/// Position and tangent angle on a path.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PathPoint {
    pub x: f64,
    pub y: f64,
    /// Degrees, clockwise in y-down space (0 = +x).
    pub angle: f64,
}

impl MotionPath {
    /// `None` if the path has no vertices.
    pub fn new(cmds: &[PathCmd], progress: Prop, auto_orient: bool) -> Option<Self> {
        let mut points = Vec::new();
        let mut jump = Vec::new();
        let (mut cur, mut start) = ((0.0, 0.0), (0.0, 0.0));
        let mut push = |p: (f64, f64), j: bool, points: &mut Vec<(f64, f64)>| {
            points.push(p);
            jump.push(j);
        };
        for c in cmds {
            match *c {
                PathCmd::MoveTo(x, y) => {
                    cur = (x, y);
                    start = cur;
                    push(cur, true, &mut points);
                }
                PathCmd::LineTo(x, y) => {
                    cur = (x, y);
                    push(cur, false, &mut points);
                }
                PathCmd::QuadTo(x1, y1, x, y) => {
                    let p0 = cur;
                    for k in 1..=CURVE_PIECES {
                        let t = f64::from(k) / f64::from(CURVE_PIECES);
                        let u = 1.0 - t;
                        let p = (
                            u * u * p0.0 + 2.0 * u * t * x1 + t * t * x,
                            u * u * p0.1 + 2.0 * u * t * y1 + t * t * y,
                        );
                        push(p, false, &mut points);
                    }
                    cur = (x, y);
                }
                PathCmd::CubicTo(x1, y1, x2, y2, x, y) => {
                    let p0 = cur;
                    for k in 1..=CURVE_PIECES {
                        let t = f64::from(k) / f64::from(CURVE_PIECES);
                        let u = 1.0 - t;
                        let (a, b, c2, d) =
                            (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
                        let p = (
                            a * p0.0 + b * x1 + c2 * x2 + d * x,
                            a * p0.1 + b * y1 + c2 * y2 + d * y,
                        );
                        push(p, false, &mut points);
                    }
                    cur = (x, y);
                }
                PathCmd::Close => {
                    cur = start;
                    push(cur, false, &mut points);
                }
            }
        }
        if points.is_empty() {
            return None;
        }
        let mut lengths = Vec::with_capacity(points.len());
        let mut total = 0.0;
        for i in 0..points.len() {
            if i > 0 && !jump[i] {
                let (a, b) = (points[i - 1], points[i]);
                total += (b.0 - a.0).hypot(b.1 - a.1);
            }
            lengths.push(total);
        }
        Some(Self {
            points,
            jump,
            lengths,
            progress,
            auto_orient,
        })
    }

    pub fn length(&self) -> f64 {
        self.lengths.last().copied().unwrap_or(0.0)
    }

    /// Point at `fraction` (clamped to [0, 1]) of the path length.
    pub fn point_at(&self, fraction: f64) -> PathPoint {
        let total = self.length();
        let n = self.points.len();
        let first = self.points[0];
        if total <= 0.0 || n < 2 {
            return PathPoint {
                x: first.0,
                y: first.1,
                angle: 0.0,
            };
        }
        let s = fraction.clamp(0.0, 1.0) * total;
        // First vertex whose cumulative length reaches `s` and that ends a
        // piece with length (skips contour jumps and zero-length pieces).
        let mut i = self.lengths.partition_point(|&l| l < s).clamp(1, n - 1);
        while i < n - 1 && (self.jump[i] || self.lengths[i] <= self.lengths[i - 1]) {
            i += 1;
        }
        while i > 1 && (self.jump[i] || self.lengths[i] <= self.lengths[i - 1]) {
            i -= 1;
        }
        let (a, b) = (self.points[i - 1], self.points[i]);
        let seg = self.lengths[i] - self.lengths[i - 1];
        let k = if seg > 0.0 {
            ((s - self.lengths[i - 1]) / seg).clamp(0.0, 1.0)
        } else {
            0.0
        };
        PathPoint {
            x: a.0 + (b.0 - a.0) * k,
            y: a.1 + (b.1 - a.1) * k,
            angle: (b.1 - a.1).atan2(b.0 - a.0).to_degrees(),
        }
    }

    /// Point at the sampled progress at time `t`.
    pub fn sample(&self, t: f64) -> PathPoint {
        self.point_at(self.progress.sample(t))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::path_data::parse_path_data;

    fn mp(d: &str) -> MotionPath {
        let cmds = parse_path_data(d, 1000).expect("path");
        MotionPath::new(&cmds, Prop::Static(0.0), false).expect("non-empty")
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn lines_measure_exactly_and_skip_contour_jumps() {
        let p = mp("M0 0 H100 M100 50 H200");
        assert!(close(p.length(), 200.0));
        let q = p.point_at(0.25);
        assert!(close(q.x, 50.0) && close(q.y, 0.0) && close(q.angle, 0.0));
        // Halfway is the end of the first contour (the jump has no length).
        let h = p.point_at(0.75);
        assert!(close(h.x, 150.0) && close(h.y, 50.0));
        let end = p.point_at(2.0);
        assert!(close(end.x, 200.0) && close(end.y, 50.0));
        // Clockwise angle in y-down space: going down is +90°.
        let v = mp("M0 0 V10").point_at(0.5);
        assert!(close(v.angle, 90.0));
    }

    #[test]
    fn closed_square_and_quarter_circle() {
        let sq = mp("M0 0 H10 V10 H0 Z");
        assert!(close(sq.length(), 40.0));
        let p = sq.point_at(0.875); // on the closing edge going up
        assert!(close(p.x, 0.0) && close(p.y, 5.0) && close(p.angle, -90.0));
        // Cubic quarter circle of radius 100: length ≈ π/2·100 (Bézier
        // approximation error ~0.03%).
        let k = 0.552_284_749_8 * 100.0;
        let arc = mp(&format!("M100 0 C100 {k} {k} 100 0 100"));
        let want = std::f64::consts::FRAC_PI_2 * 100.0;
        assert!(
            (arc.length() - want).abs() / want < 1e-3,
            "{}",
            arc.length()
        );
        let mid = arc.point_at(0.5);
        let r = mid.x.hypot(mid.y);
        assert!(
            (r - 100.0).abs() < 0.1 && (mid.x - mid.y).abs() < 1e-6,
            "{mid:?}"
        );
        assert!((mid.angle - 135.0).abs() < 3.0, "{}", mid.angle);
    }

    #[test]
    fn degenerate_paths_stay_put() {
        let p = mp("M5 7");
        assert_eq!(
            p.point_at(0.5),
            PathPoint {
                x: 5.0,
                y: 7.0,
                angle: 0.0
            }
        );
        let z = mp("M5 7 L5 7");
        assert_eq!(z.point_at(1.0).x, 5.0);
    }
}
