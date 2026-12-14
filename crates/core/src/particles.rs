//! Seeded particles (P2.5). Every particle is a closed-form function of time:
//! no simulation state, so any frame can be rendered alone and the result
//! does not depend on render order. Random values come from a counter-based
//! hash of (seed, particle, channel), identical on every platform.

use crate::color::Rgba8;

pub const MAX_PARTICLES: u32 = 10_000;
pub const MAX_PARTICLE_COLORS: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParticleShape {
    Circle,
    Square,
}

/// Inclusive range; a value is `min + u · (max − min)` for a seeded `u`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Range {
    pub min: f64,
    pub max: f64,
}

impl Range {
    pub fn fixed(v: f64) -> Self {
        Self { min: v, max: v }
    }
    fn at(self, u: f64) -> f64 {
        self.min + u * (self.max - self.min)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ParticleSystem {
    pub seed: u32,
    pub count: u32,
    /// Spawn area in layer coordinates: x, y, width, height.
    pub emitter: [f64; 4],
    /// Composition seconds of the first spawn, and the spawn window length
    /// (0 = all particles at once).
    pub emit_start: f64,
    pub emit_duration: f64,
    pub lifetime: Range,
    /// Pixels per second.
    pub speed: Range,
    /// Degrees, clockwise from +x (y-down).
    pub direction: Range,
    /// Pixels per second², applied to every particle.
    pub gravity: (f64, f64),
    /// Diameter (circle) or side (square), pixels.
    pub size: Range,
    /// Degrees per second.
    pub spin: Range,
    pub colors: Vec<Rgba8>,
    pub shape: ParticleShape,
    /// Last fraction of the lifetime over which opacity fades to 0.
    pub fade_out: f64,
}

/// One live particle at a given time.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Particle {
    pub x: f64,
    pub y: f64,
    pub size: f64,
    /// Degrees.
    pub rotation: f64,
    pub opacity: f64,
    pub color: Rgba8,
}

/// SplitMix64 finalizer of a (seed, particle, channel) counter, mapped to
/// [0, 1) with 53 bits. Pure integer math, identical everywhere.
fn unit(seed: u32, particle: u32, channel: u32) -> f64 {
    let mut z = (u64::from(seed) << 32 | u64::from(particle))
        .wrapping_mul(0x9E37_79B9_7F4A_7C15)
        .wrapping_add(u64::from(channel).wrapping_mul(0xD1B5_4A32_D192_ED03))
        // Offset so the all-zero input does not map to 0.
        .wrapping_add(0x632B_E59B_D9B4_E019);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^= z >> 31;
    (z >> 11) as f64 * (1.0 / (1u64 << 53) as f64)
}

impl ParticleSystem {
    /// Spawn time of particle `i`: stratified over the window (one particle
    /// per slot, jittered inside its slot), so the flow is even.
    fn spawn(&self, i: u32) -> f64 {
        let n = f64::from(self.count.max(1));
        self.emit_start + self.emit_duration * (f64::from(i) + unit(self.seed, i, 0)) / n
    }

    /// Indices that can be alive at `t` (spawn in `[t - max life, t]`).
    fn candidates(&self, t: f64) -> std::ops::Range<u32> {
        if self.emit_duration <= 0.0 {
            return 0..self.count;
        }
        let slot = self.emit_duration / f64::from(self.count.max(1));
        let lo = ((t - self.lifetime.max - self.emit_start) / slot).floor() - 1.0;
        let hi = ((t - self.emit_start) / slot).ceil() + 1.0;
        let clamp = |v: f64| v.clamp(0.0, f64::from(self.count)) as u32;
        clamp(lo)..clamp(hi)
    }

    /// Particle `i` at composition time `t`, if alive.
    pub fn particle(&self, i: u32, t: f64) -> Option<Particle> {
        let age = t - self.spawn(i);
        let u = |k| unit(self.seed, i, k);
        let life = self.lifetime.at(u(1));
        if age < 0.0 || age >= life || life <= 0.0 {
            return None;
        }
        let [ex, ey, ew, eh] = self.emitter;
        let dir = self.direction.at(u(4)).to_radians();
        let speed = self.speed.at(u(5));
        let (gx, gy) = self.gravity;
        let f = age / life;
        let opacity = if self.fade_out > 0.0 && f > 1.0 - self.fade_out {
            ((1.0 - f) / self.fade_out).clamp(0.0, 1.0)
        } else {
            1.0
        };
        let colors = self.colors.len().max(1);
        let ci = ((u(7) * colors as f64) as usize).min(colors - 1);
        Some(Particle {
            x: ex + u(2) * ew + speed * dir.cos() * age + 0.5 * gx * age * age,
            y: ey + u(3) * eh + speed * dir.sin() * age + 0.5 * gy * age * age,
            size: self.size.at(u(6)).max(0.0),
            rotation: u(8) * 360.0 + self.spin.at(u(9)) * age,
            opacity,
            color: self
                .colors
                .get(ci)
                .copied()
                .unwrap_or(Rgba8::rgb(255, 255, 255)),
        })
    }

    /// Live particles at composition time `t`, in index order.
    pub fn at(&self, t: f64) -> impl Iterator<Item = Particle> + '_ {
        self.candidates(t).filter_map(move |i| self.particle(i, t))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PINNED_0: f64 = f64::from_bits(4601392058129027946);
    const PINNED_1: f64 = f64::from_bits(4602941608189098843);

    fn system(count: u32, emit: f64) -> ParticleSystem {
        ParticleSystem {
            seed: 7,
            count,
            emitter: [0.0, 0.0, 10.0, 0.0],
            emit_start: 0.0,
            emit_duration: emit,
            lifetime: Range { min: 0.5, max: 1.0 },
            speed: Range {
                min: 10.0,
                max: 20.0,
            },
            direction: Range {
                min: 0.0,
                max: 360.0,
            },
            gravity: (0.0, 50.0),
            size: Range::fixed(4.0),
            spin: Range::fixed(0.0),
            colors: vec![Rgba8::rgb(255, 0, 0), Rgba8::rgb(0, 0, 255)],
            shape: ParticleShape::Circle,
            fade_out: 0.5,
        }
    }

    #[test]
    fn unit_is_deterministic_uniform_and_seed_dependent() {
        // Pinned: the generator must never change silently (golden-like).
        assert_eq!(unit(0, 0, 0).to_bits(), PINNED_0.to_bits());
        assert_eq!(unit(42, 7, 3).to_bits(), PINNED_1.to_bits());
        assert_ne!(unit(1, 0, 0), unit(2, 0, 0));
        assert_ne!(unit(1, 0, 0), unit(1, 1, 0));
        assert_ne!(unit(1, 0, 0), unit(1, 0, 1));
        let n = 100_000;
        let mean = (0..n).map(|i| unit(3, i, 5)).sum::<f64>() / f64::from(n);
        assert!((mean - 0.5).abs() < 0.01, "mean {mean}");
        assert!((0..n)
            .map(|i| unit(3, i, 5))
            .all(|u| (0.0..1.0).contains(&u)));
    }

    #[test]
    fn candidate_window_matches_a_full_scan() {
        for emit in [0.0, 0.01, 2.0] {
            let s = system(500, emit);
            for k in 0..60 {
                let t = f64::from(k) * 0.06 - 0.3;
                let full: Vec<Particle> = (0..s.count).filter_map(|i| s.particle(i, t)).collect();
                assert_eq!(s.at(t).collect::<Vec<_>>(), full, "emit {emit}, t {t}");
            }
        }
    }

    #[test]
    fn particles_follow_closed_form_and_fade() {
        let s = system(1, 0.0);
        let p0: Vec<Particle> = s.at(0.0).collect();
        assert_eq!(p0.len(), 1);
        assert_eq!(p0[0].opacity, 1.0);
        let life = s.lifetime.at(unit(7, 0, 1));
        let late: Vec<Particle> = s.at(life * 0.9).collect();
        assert!((late[0].opacity - 0.2).abs() < 1e-9, "{}", late[0].opacity);
        assert_eq!(s.at(life).count(), 0);
        // Same t, same particles, regardless of what was sampled before.
        let a: Vec<Particle> = s.at(0.3).collect();
        let _ = s.at(0.9).count();
        assert_eq!(a, s.at(0.3).collect::<Vec<_>>());
    }
}
