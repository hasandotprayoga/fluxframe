//! Reference implementation of the timing-helper contract.
//!
//! Helpers (sequence, parallel, stagger, repeat/yoyo, reverse) are SDK
//! conveniences that compile to canonical keyframe tracks. JSON never
//! contains helpers. This module defines the exact expansion that every SDK
//! must reproduce; `packages/schema/fixtures/helpers/cases.json` holds the
//! shared contract cases (see docs/timing-helpers.md).
//!
//! Time arithmetic is specified so that implementations using IEEE-754
//! doubles agree: shifts are `t + offset`; repeat iteration `k` starts at
//! `k as f64 * duration`; stagger target `i` starts at `delay + i as f64 * each`;
//! sequence offsets accumulate `offset_k = offset_{k-1} + duration_{k-1} + gap`.

use std::collections::BTreeMap;

use thiserror::Error;

use crate::timeline::{Easing, Keyframe};

#[derive(Debug, Clone, PartialEq, Error)]
pub enum HelperError {
    #[error("a clip needs at least one keyframe")]
    EmptyClip,
    #[error("a clip must start at time 0 (use an offset or delay instead)")]
    ClipMustStartAtZero,
    #[error("clip keyframe times must be finite and strictly increasing")]
    NotIncreasing,
    #[error("clip {index} starts at value {next} but the previous clip ends at {prev}; sequences must be continuous")]
    Discontinuity { index: usize, prev: f64, next: f64 },
    #[error("repeat without yoyo needs a closed loop (first value {first} != last value {last})")]
    NotLoopClosed { first: f64, last: f64 },
    #[error("segment {index} uses a spring easing, which cannot be time-reversed")]
    SpringNotReversible { index: usize },
    #[error("{0} must be at least 1")]
    BadCount(&'static str),
    #[error("{0} must be finite and >= 0")]
    BadTime(&'static str),
    #[error("repeat needs a clip with duration > 0")]
    ZeroDuration,
    #[error("expansion exceeds {max} keyframes")]
    TooManyKeyframes { max: usize },
    #[error("property `{0}` is animated by more than one track")]
    DuplicateProperty(String),
}

impl HelperError {
    /// Stable identifier used by the contract fixtures.
    pub fn code(&self) -> &'static str {
        match self {
            HelperError::EmptyClip => "empty_clip",
            HelperError::ClipMustStartAtZero => "clip_must_start_at_zero",
            HelperError::NotIncreasing => "not_increasing",
            HelperError::Discontinuity { .. } => "discontinuity",
            HelperError::NotLoopClosed { .. } => "not_loop_closed",
            HelperError::SpringNotReversible { .. } => "spring_not_reversible",
            HelperError::BadCount(_) => "bad_count",
            HelperError::BadTime(_) => "bad_time",
            HelperError::ZeroDuration => "zero_duration",
            HelperError::TooManyKeyframes { .. } => "too_many_keyframes",
            HelperError::DuplicateProperty(_) => "duplicate_property",
        }
    }
}

/// Keyframes relative to the clip start (first time is exactly 0).
#[derive(Debug, Clone, PartialEq)]
pub struct Clip {
    keyframes: Vec<Keyframe>,
}

impl Clip {
    pub fn new(keyframes: Vec<Keyframe>) -> Result<Self, HelperError> {
        let first = keyframes.first().ok_or(HelperError::EmptyClip)?;
        if first.time != 0.0 {
            return Err(HelperError::ClipMustStartAtZero);
        }
        let ok = keyframes
            .iter()
            .all(|k| k.time.is_finite() && k.value.is_finite())
            && keyframes.windows(2).all(|w| w[0].time < w[1].time);
        if !ok {
            return Err(HelperError::NotIncreasing);
        }
        Ok(Self { keyframes })
    }

    pub fn keyframes(&self) -> &[Keyframe] {
        &self.keyframes
    }

    pub fn duration(&self) -> f64 {
        self.keyframes.last().map_or(0.0, |k| k.time)
    }

    fn first_value(&self) -> f64 {
        self.keyframes.first().map_or(0.0, |k| k.value)
    }

    fn last_value(&self) -> f64 {
        self.keyframes.last().map_or(0.0, |k| k.value)
    }

    /// Absolute track keyframes starting at `offset` seconds.
    pub fn at(&self, offset: f64) -> Result<Vec<Keyframe>, HelperError> {
        check_time("offset", offset)?;
        Ok(self
            .keyframes
            .iter()
            .map(|k| Keyframe {
                time: k.time + offset,
                ..*k
            })
            .collect())
    }
}

fn check_time(what: &'static str, v: f64) -> Result<(), HelperError> {
    if v.is_finite() && v >= 0.0 {
        Ok(())
    } else {
        Err(HelperError::BadTime(what))
    }
}

/// Play `clip` backwards: times `d - t` in reverse order, each segment keeps
/// its time-reversed easing (`Easing::reversed`). The new last keyframe's
/// easing is `linear` (unused). Springs are rejected.
pub fn reverse(clip: &Clip) -> Result<Clip, HelperError> {
    let ks = clip.keyframes();
    let n = ks.len();
    let d = clip.duration();
    let mut out = Vec::with_capacity(n);
    for j in 0..n {
        let src = &ks[n - 1 - j];
        let easing = if j + 1 < n {
            // Segment j of the result is original segment n-2-j, reversed.
            let seg = n - 2 - j;
            ks[seg]
                .easing
                .reversed()
                .ok_or(HelperError::SpringNotReversible { index: seg })?
        } else {
            Easing::Linear
        };
        out.push(Keyframe {
            time: d - src.time,
            value: src.value,
            easing,
        });
    }
    Clip::new(out)
}

/// Append `next` (already shifted to start at `start`) to `out`, which ends at
/// `out_end` with value `prev`. Continuity is required; at the joint the
/// outgoing easing becomes `next`'s first easing (gap 0) or `linear` (hold).
fn append(
    out: &mut Vec<Keyframe>,
    next: &Clip,
    start: f64,
    index: usize,
) -> Result<(), HelperError> {
    let ks = next.keyframes();
    let Some(last) = out.last_mut() else {
        out.extend(ks.iter().map(|k| Keyframe {
            time: k.time + start,
            ..*k
        }));
        return Ok(());
    };
    if last.value != next.first_value() {
        return Err(HelperError::Discontinuity {
            index,
            prev: last.value,
            next: next.first_value(),
        });
    }
    let skip = if last.time == start {
        last.easing = ks[0].easing;
        1
    } else {
        last.easing = Easing::Linear;
        0
    };
    out.extend(ks[skip..].iter().map(|k| Keyframe {
        time: k.time + start,
        ..*k
    }));
    Ok(())
}

fn bounded(out: &[Keyframe], max: usize) -> Result<(), HelperError> {
    if out.len() > max {
        Err(HelperError::TooManyKeyframes { max })
    } else {
        Ok(())
    }
}

/// Play clips one after another with `gap` seconds between them.
pub fn sequence(clips: &[Clip], gap: f64, max_keyframes: usize) -> Result<Clip, HelperError> {
    check_time("gap", gap)?;
    let mut out: Vec<Keyframe> = Vec::new();
    let mut offset = 0.0;
    for (i, c) in clips.iter().enumerate() {
        if i > 0 {
            offset = offset + clips[i - 1].duration() + gap;
        }
        append(&mut out, c, offset, i)?;
        bounded(&out, max_keyframes)?;
    }
    Clip::new(out)
}

/// Play `clip` `count` times in total. With `yoyo`, odd iterations play the
/// reversed clip; without it the clip must end where it starts.
pub fn repeat(
    clip: &Clip,
    count: u32,
    yoyo: bool,
    max_keyframes: usize,
) -> Result<Clip, HelperError> {
    if count < 1 {
        return Err(HelperError::BadCount("count"));
    }
    let d = clip.duration();
    if count > 1 && d <= 0.0 {
        return Err(HelperError::ZeroDuration);
    }
    if !yoyo && count > 1 && clip.first_value() != clip.last_value() {
        return Err(HelperError::NotLoopClosed {
            first: clip.first_value(),
            last: clip.last_value(),
        });
    }
    let n = clip.keyframes().len();
    let estimate = (count as usize)
        .saturating_mul(n.saturating_sub(1))
        .saturating_add(1);
    if estimate > max_keyframes {
        return Err(HelperError::TooManyKeyframes { max: max_keyframes });
    }
    let back = if yoyo && count > 1 {
        Some(reverse(clip)?)
    } else {
        None
    };
    let mut out = Vec::with_capacity(estimate);
    for k in 0..count {
        let c = match (&back, k % 2) {
            (Some(b), 1) => b,
            _ => clip,
        };
        append(&mut out, c, f64::from(k) * d, k as usize)?;
    }
    Clip::new(out)
}

/// One absolute track per target: target `i` starts at `delay + i * each`.
pub fn stagger(
    clip: &Clip,
    count: u32,
    delay: f64,
    each: f64,
) -> Result<Vec<Vec<Keyframe>>, HelperError> {
    if count < 1 {
        return Err(HelperError::BadCount("count"));
    }
    check_time("delay", delay)?;
    check_time("each", each)?;
    (0..count)
        .map(|i| clip.at(delay + f64::from(i) * each))
        .collect()
}

/// Combine tracks for different properties of one layer; a property may
/// appear only once (conflicting tracks are rejected, never merged).
pub fn parallel(
    tracks: Vec<(String, Vec<Keyframe>)>,
) -> Result<BTreeMap<String, Vec<Keyframe>>, HelperError> {
    let mut out = BTreeMap::new();
    for (prop, kfs) in tracks {
        if out.contains_key(&prop) {
            return Err(HelperError::DuplicateProperty(prop));
        }
        out.insert(prop, kfs);
    }
    Ok(out)
}

#[cfg(test)]
mod tests;
