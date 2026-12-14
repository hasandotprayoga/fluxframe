//! Deterministic, random-access timeline sampling.
//!
//! Canonical clock: integer frame index `i` in `[0, N)`, sampled at
//! `t = i / fps` seconds (f64). `N = ceil(duration * fps)` after snapping
//! near-integer products (see [`snap_frames`]).

/// Tolerance, in frames, used to snap `seconds * fps` products that are
/// within floating-point error of an integer (e.g. `0.1 * 30 = 3.0000000000000004`).
pub const FRAME_SNAP_EPSILON: f64 = 1e-6;

/// Snap `x` (a time expressed in frames) to the nearest integer when it is
/// within [`FRAME_SNAP_EPSILON`]; otherwise return it unchanged.
pub fn snap_frames(x: f64) -> f64 {
    let r = x.round();
    if (x - r).abs() <= FRAME_SNAP_EPSILON {
        r
    } else {
        x
    }
}

/// Frame count for a duration in seconds: `ceil(snap(duration * fps))`.
/// Returns `None` if the result does not fit in `u32`.
pub fn frame_count(duration: f64, fps: u32) -> Option<u32> {
    let n = snap_frames(duration * f64::from(fps)).ceil();
    if n.is_finite() && n >= 0.0 && n <= f64::from(u32::MAX) {
        Some(n as u32)
    } else {
        None
    }
}

/// Composition time of frame `index`.
pub fn frame_time(index: u32, fps: u32) -> f64 {
    f64::from(index) / f64::from(fps)
}

/// Easing applied to the segment that starts at a keyframe (outgoing).
///
/// JSON: a name (`"easeOutCubic"`) or an object
/// (`{"type": "cubicBezier", "x1", "y1", "x2", "y2"}`,
/// `{"type": "spring", "mass", "stiffness", "damping"}`).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Easing {
    #[default]
    Linear,
    EaseInQuad,
    EaseOutCubic,
    EaseInOutCubic,
    /// CSS-style cubic Bézier from (0,0) to (1,1); `x1`, `x2` in `[0, 1]`.
    CubicBezier {
        x1: f64,
        y1: f64,
        x2: f64,
        y2: f64,
    },
    /// Analytic damped spring released from rest (initial velocity 0),
    /// evaluated in absolute seconds since the segment start and normalized
    /// so the segment ends exactly at the next keyframe value.
    Spring {
        mass: f64,
        stiffness: f64,
        damping: f64,
    },
}

/// Bisection steps for the Bézier x→s inverse. Fixed count, so results are
/// bit-identical regardless of input history (2^-64 < f64 resolution on [0,1]).
const BEZIER_STEPS: u32 = 64;

/// Spring segments whose raw response at the segment end is below this are
/// rejected (normalization would divide by ~0).
pub const SPRING_MIN_END_RESPONSE: f64 = 1e-6;

impl Easing {
    /// Map normalized segment progress `u` in `[0, 1]` to eased progress.
    /// `duration` is the segment length in seconds (used by springs only).
    /// Every easing returns exactly 0 at `u <= 0` and exactly 1 at `u >= 1`;
    /// Bézier and spring may leave `[0, 1]` in between (overshoot).
    pub fn apply(self, u: f64, duration: f64) -> f64 {
        if u <= 0.0 {
            return 0.0;
        }
        if u >= 1.0 {
            return 1.0;
        }
        match self {
            Easing::Linear => u,
            Easing::EaseInQuad => u * u,
            Easing::EaseOutCubic => {
                let v = 1.0 - u;
                1.0 - v * v * v
            }
            Easing::EaseInOutCubic => {
                if u < 0.5 {
                    4.0 * u * u * u
                } else {
                    let v = -2.0 * u + 2.0;
                    1.0 - v * v * v / 2.0
                }
            }
            Easing::CubicBezier { x1, y1, x2, y2 } => {
                let bez = |a: f64, b: f64, s: f64| {
                    let m = 1.0 - s;
                    3.0 * m * m * s * a + 3.0 * m * s * s * b + s * s * s
                };
                // x(s) is non-decreasing for x1, x2 in [0, 1]: bisection is exact enough and bounded.
                let (mut lo, mut hi) = (0.0_f64, 1.0_f64);
                for _ in 0..BEZIER_STEPS {
                    let mid = 0.5 * (lo + hi);
                    if bez(x1, x2, mid) < u {
                        lo = mid;
                    } else {
                        hi = mid;
                    }
                }
                bez(y1, y2, 0.5 * (lo + hi))
            }
            Easing::Spring {
                mass,
                stiffness,
                damping,
            } => {
                let end = spring_response(mass, stiffness, damping, duration);
                spring_response(mass, stiffness, damping, u * duration) / end
            }
        }
    }

    /// Check that this easing can drive a segment of `duration` seconds.
    pub fn check_segment(self, duration: f64) -> Result<(), String> {
        if let Easing::Spring {
            mass,
            stiffness,
            damping,
        } = self
        {
            let end = spring_response(mass, stiffness, damping, duration);
            if !(end.is_finite() && end >= SPRING_MIN_END_RESPONSE) {
                return Err(format!(
                    "spring barely moves within this {duration} s segment (response {end:e} < {SPRING_MIN_END_RESPONSE:e}); lengthen the segment or stiffen the spring"
                ));
            }
        }
        Ok(())
    }

    /// Easing of the same segment played backwards in time:
    /// `g(u) = 1 - f(1 - u)`. Named easings map to exact equivalents
    /// (cubic Béziers with linear x). Springs are not time-reversible in the
    /// canonical format and return `None`.
    pub fn reversed(self) -> Option<Easing> {
        const T1: f64 = 1.0 / 3.0;
        const T2: f64 = 2.0 / 3.0;
        Some(match self {
            Easing::Linear => Easing::Linear,
            Easing::EaseInOutCubic => Easing::EaseInOutCubic, // point-symmetric
            // 1-(1-u)^2: Bernstein y coefficients (0, 2/3, 1, 1).
            Easing::EaseInQuad => Easing::CubicBezier {
                x1: T1,
                y1: T2,
                x2: T2,
                y2: 1.0,
            },
            // u^3: Bernstein y coefficients (0, 0, 0, 1).
            Easing::EaseOutCubic => Easing::CubicBezier {
                x1: T1,
                y1: 0.0,
                x2: T2,
                y2: 0.0,
            },
            Easing::CubicBezier { x1, y1, x2, y2 } => Easing::CubicBezier {
                x1: 1.0 - x2,
                y1: 1.0 - y2,
                x2: 1.0 - x1,
                y2: 1.0 - y1,
            },
            Easing::Spring { .. } => return None,
        })
    }
}

/// Raw response `1 - u(t)` of a unit spring released from rest at
/// displacement 1: `m u'' + c u' + k u = 0`, `u(0) = 1`, `u'(0) = 0`.
/// Under-, critically and over-damped closed forms; the over-damped form is
/// written with decaying exponentials only, so it never overflows.
fn spring_response(mass: f64, stiffness: f64, damping: f64, t: f64) -> f64 {
    let w0 = (stiffness / mass).sqrt();
    let zeta = damping / (2.0 * (stiffness * mass).sqrt());
    let a = zeta * w0; // decay rate
    let u = if zeta < 1.0 {
        let wd = w0 * (1.0 - zeta * zeta).sqrt();
        (-a * t).exp() * ((wd * t).cos() + a / wd * (wd * t).sin())
    } else if zeta == 1.0 {
        (-a * t).exp() * (1.0 + a * t)
    } else {
        let g = w0 * (zeta * zeta - 1.0).sqrt();
        // e^{-at} cosh(gt) = (e^{-(a-g)t} + e^{-(a+g)t}) / 2, likewise sinh.
        let (slow, fast) = ((-(a - g) * t).exp(), (-(a + g) * t).exp());
        let cosh = 0.5 * (slow + fast);
        let sinh = 0.5 * (slow - fast);
        cosh + a / g * sinh
    };
    1.0 - u
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Keyframe {
    pub time: f64,
    pub value: f64,
    pub easing: Easing,
}

/// A validated keyframe track: non-empty, strictly increasing finite times.
#[derive(Debug, Clone, PartialEq)]
pub struct Track {
    keyframes: Vec<Keyframe>,
}

impl Track {
    /// Smallest keyframe value (not the eased curve, which may overshoot).
    pub fn min_value(&self) -> f64 {
        self.keyframes
            .iter()
            .map(|k| k.value)
            .fold(f64::INFINITY, f64::min)
    }

    /// Returns `None` if empty, non-finite, or times not strictly increasing.
    pub fn new(keyframes: Vec<Keyframe>) -> Option<Self> {
        let finite = keyframes
            .iter()
            .all(|k| k.time.is_finite() && k.value.is_finite());
        let increasing = keyframes.windows(2).all(|w| w[0].time < w[1].time);
        (!keyframes.is_empty() && finite && increasing).then_some(Self { keyframes })
    }

    pub fn keyframes(&self) -> &[Keyframe] {
        &self.keyframes
    }

    /// Sample at composition time `t`. Clamps before the first and after the
    /// last keyframe. Pure function of `t`: no dependence on prior samples.
    pub fn sample(&self, t: f64) -> f64 {
        let ks = &self.keyframes;
        let (first, last) = match (ks.first(), ks.last()) {
            (Some(f), Some(l)) => (f, l),
            _ => return 0.0, // unreachable: constructor rejects empty tracks
        };
        if t <= first.time {
            return first.value;
        }
        if t >= last.time {
            return last.value;
        }
        // Index of the first keyframe with time > t; t is strictly inside the range.
        let next = ks.partition_point(|k| k.time <= t);
        let (a, b) = (&ks[next - 1], &ks[next]);
        let d = b.time - a.time;
        let u = (t - a.time) / d;
        a.value + (b.value - a.value) * a.easing.apply(u, d)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_count_rounding() {
        assert_eq!(frame_count(2.0, 30), Some(60));
        assert_eq!(frame_count(0.1, 30), Some(3)); // 3.0000000000000004 snaps to 3
        assert_eq!(frame_count(0.11, 30), Some(4)); // 3.3 -> ceil 4
        assert_eq!(frame_count(5.0, 60), Some(300));
        assert_eq!(frame_count(1.0 / 3.0, 30), Some(10));
        assert_eq!(frame_count(300.0, 120), Some(36_000));
    }

    #[test]
    fn boundary_sampling() {
        // Last sampled frame of a 2 s, 30 fps composition is at 59/30 s, never at 2.0 s.
        let n = frame_count(2.0, 30).unwrap_or(0);
        assert_eq!(frame_time(0, 30), 0.0);
        assert!(frame_time(n - 1, 30) < 2.0);
        assert_eq!(frame_time(30, 30), 1.0);
    }

    #[test]
    fn easing_endpoints_and_range() {
        for e in [
            Easing::Linear,
            Easing::EaseInQuad,
            Easing::EaseOutCubic,
            Easing::EaseInOutCubic,
        ] {
            assert_eq!(e.apply(0.0, 1.0), 0.0, "{e:?}");
            assert_eq!(e.apply(1.0, 1.0), 1.0, "{e:?}");
            for i in 0..=100 {
                let v = e.apply(f64::from(i) / 100.0, 1.0);
                assert!((0.0..=1.0).contains(&v), "{e:?} {v}");
            }
        }
        assert_eq!(Easing::EaseInOutCubic.apply(0.5, 1.0), 0.5);
        assert_eq!(Easing::EaseInQuad.apply(0.5, 1.0), 0.25);
        assert_eq!(Easing::EaseOutCubic.apply(0.5, 1.0), 0.875);
    }

    fn kf(time: f64, value: f64, easing: Easing) -> Keyframe {
        Keyframe {
            time,
            value,
            easing,
        }
    }

    #[test]
    fn track_clamps_and_uses_outgoing_easing() {
        let t = Track::new(vec![
            kf(1.0, 0.0, Easing::EaseInQuad),
            kf(2.0, 10.0, Easing::Linear),
            kf(3.0, 20.0, Easing::EaseOutCubic), // last easing unused
        ])
        .expect("valid");
        assert_eq!(t.sample(0.0), 0.0);
        assert_eq!(t.sample(1.0), 0.0);
        assert_eq!(t.sample(1.5), 2.5); // easeInQuad(0.5)=0.25
        assert_eq!(t.sample(2.0), 10.0);
        assert_eq!(t.sample(2.5), 15.0); // linear
        assert_eq!(t.sample(3.0), 20.0);
        assert_eq!(t.sample(99.0), 20.0);
    }

    #[test]
    fn track_rejects_invalid() {
        assert!(Track::new(vec![]).is_none());
        assert!(Track::new(vec![
            kf(1.0, 0.0, Easing::Linear),
            kf(1.0, 1.0, Easing::Linear)
        ])
        .is_none());
        assert!(Track::new(vec![
            kf(2.0, 0.0, Easing::Linear),
            kf(1.0, 1.0, Easing::Linear)
        ])
        .is_none());
        assert!(Track::new(vec![kf(f64::NAN, 0.0, Easing::Linear)]).is_none());
    }

    #[test]
    fn random_access_equals_sequential() {
        let t = Track::new(vec![
            kf(0.0, 0.0, Easing::EaseInOutCubic),
            kf(1.0, 100.0, Easing::Linear),
        ])
        .expect("valid");
        let seq: Vec<f64> = (0..60).map(|i| t.sample(frame_time(i, 60))).collect();
        for i in (0..60).rev() {
            assert_eq!(
                t.sample(frame_time(i, 60)).to_bits(),
                seq[i as usize].to_bits()
            );
        }
    }

    fn bez(x1: f64, y1: f64, x2: f64, y2: f64) -> Easing {
        Easing::CubicBezier { x1, y1, x2, y2 }
    }

    fn spring(mass: f64, stiffness: f64, damping: f64) -> Easing {
        Easing::Spring {
            mass,
            stiffness,
            damping,
        }
    }

    #[test]
    fn cubic_bezier() {
        // Linear control points reproduce identity.
        let lin = bez(1.0 / 3.0, 1.0 / 3.0, 2.0 / 3.0, 2.0 / 3.0);
        for i in 0..=20 {
            let u = f64::from(i) / 20.0;
            assert!((lin.apply(u, 1.0) - u).abs() < 1e-12, "{u}");
        }
        // CSS `ease` reference values (x→y), checked against the closed form.
        let ease = bez(0.25, 0.1, 0.25, 1.0);
        assert_eq!(ease.apply(0.0, 1.0), 0.0);
        assert_eq!(ease.apply(1.0, 1.0), 1.0);
        let y = ease.apply(0.5, 1.0);
        assert!((y - 0.802_403_387_330_758).abs() < 1e-9, "{y}");
        // Overshoot (y outside [0,1]) is allowed; endpoints stay exact.
        let back = bez(0.34, 1.56, 0.64, 1.0);
        assert!((0..100).any(|i| back.apply(f64::from(i) / 100.0, 1.0) > 1.0));
        // Vertical tangents (x1 = 0, x2 = 1) are fine for bisection.
        let steep = bez(0.0, 1.0, 1.0, 0.0);
        let v = steep.apply(0.5, 1.0);
        assert!((v - 0.5).abs() < 1e-9, "{v}");
        // Deterministic: bit-identical repeated evaluation.
        assert_eq!(
            ease.apply(0.37, 1.0).to_bits(),
            ease.apply(0.37, 1.0).to_bits()
        );
    }

    #[test]
    fn spring_damping_cases() {
        // Underdamped (zeta = 10 / (2*sqrt(100)) = 0.5): overshoots, endpoint exactly 1.
        let under = spring(1.0, 100.0, 10.0);
        let max = (0..=1000)
            .map(|i| under.apply(f64::from(i) / 1000.0, 2.0))
            .fold(f64::MIN, f64::max);
        assert!(max > 1.1, "underdamped should overshoot: {max}");
        // Analytic first peak at t = pi/wd: 1 + exp(-zeta*pi/sqrt(1-zeta^2)) before normalization.
        let wd = 10.0 * (1.0_f64 - 0.25).sqrt();
        let peak_raw = 1.0 + (-0.5 * std::f64::consts::PI / (0.75_f64).sqrt()).exp();
        let end_raw = super::spring_response(1.0, 100.0, 10.0, 2.0);
        let peak = under.apply(std::f64::consts::PI / wd / 2.0, 2.0);
        assert!((peak - peak_raw / end_raw).abs() < 1e-12, "{peak}");
        // Critically damped (zeta = 1) and overdamped (zeta = 2): monotonic, no overshoot.
        for e in [spring(1.0, 100.0, 20.0), spring(1.0, 100.0, 40.0)] {
            let vals: Vec<f64> = (0..=200)
                .map(|i| e.apply(f64::from(i) / 200.0, 1.0))
                .collect();
            assert!(vals.windows(2).all(|w| w[1] >= w[0]), "{e:?} not monotonic");
            assert!(
                vals.iter().all(|v| (0.0..=1.0).contains(v)),
                "{e:?} overshoots"
            );
            assert_eq!(vals[0], 0.0);
            assert_eq!(vals[200], 1.0);
        }
        // Critical closed form: 1 - e^{-10t}(1 + 10t).
        let crit = super::spring_response(1.0, 100.0, 20.0, 0.1);
        assert!((crit - (1.0 - (-1.0_f64).exp() * 2.0)).abs() < 1e-15);
        // Near-critical overdamped is continuous with critical.
        let near = super::spring_response(1.0, 100.0, 20.000_001, 0.1);
        assert!((near - crit).abs() < 1e-6);
        // Strongly overdamped over a long segment: no overflow.
        assert!(super::spring_response(1.0, 1.0, 10_000.0, 300.0).is_finite());
        // Absolute time: the same spring over a longer segment differs (not stretched).
        assert_ne!(under.apply(0.25, 1.0), under.apply(0.25, 2.0));
    }

    #[test]
    fn spring_segment_check() {
        assert!(spring(1.0, 100.0, 10.0).check_segment(1.0).is_ok());
        assert!(spring(1000.0, 0.001, 1.0).check_segment(0.001).is_err());
        assert!(Easing::Linear.check_segment(1e-9).is_ok());
    }

    #[test]
    fn reversed_easings_mirror_in_time() {
        for e in [
            Easing::Linear,
            Easing::EaseInQuad,
            Easing::EaseOutCubic,
            Easing::EaseInOutCubic,
            bez(0.25, 0.1, 0.25, 1.0),
            bez(0.34, 1.56, 0.64, 1.0),
        ] {
            let r = e.reversed().expect("reversible");
            for i in 0..=50 {
                let u = f64::from(i) / 50.0;
                let want = 1.0 - e.apply(1.0 - u, 1.0);
                assert!((r.apply(u, 1.0) - want).abs() < 1e-9, "{e:?} at {u}");
            }
        }
        assert_eq!(spring(1.0, 100.0, 10.0).reversed(), None);
    }
}
