# ADR 0016 — Path following and seeded particles (P2.5)

Status: accepted (2026-12-14, part of the owner-approved P2 motion sub-gates)

## Context
Two common motion-graphics needs: moving a layer along a curve, and particle effects such as sparks, confetti and dust. Both must stay random-access, so no particle simulation may step from frame to frame. They must also be deterministic on every platform and independent of the renderer.

## Decision: path following
- `"motionPath": {"d", "progress", "autoOrient"}` on any layer, including groups. The `motionProgress` track animates progress; it requires `motionPath` and follows the "static or track" rule (`motionPath.progress`).
- Position = `(x, y)` + the point at `progress` × length, in the parent's coordinates. `autoOrient` adds the tangent angle (clockwise degrees, y-down) to `rotation`. This is applied in `Node::state_at`, so bounds, the cache signature and motion blur all see it.
- The path is flattened in the core at compile time: lines as is, quadratic and cubic segments as 32 equal-parameter pieces. Cumulative lengths are stored, and lookup is a binary search plus linear interpolation. All contours count in order; a moveto adds no length; zero-length pieces are skipped for the tangent. The fixed piece count (not adaptive) keeps the polyline free of tolerance-dependent branches. The measured error on a quarter circle of radius 100 is below 0.1%.

## Decision: particles
- Layer `type: "particles"` with `particles: {count ≤ 10000, seed, emitter{x,y,width,height}, emitStart, emitDuration, lifetime, speed, direction, gravity, size, spin, colors (≤ 16), shape circle|square, fadeOut}`. Ranges are `[min, max]`, and `min ≤ max` is checked by the Rust validator.
- Random values come from `unit(seed, particle, channel)`, a SplitMix64 finalizer over a counter with an added offset so that the all-zero input does not map to 0. The output is 53 bits mapped to [0, 1). It uses only integer math. Two outputs are pinned in a unit test, so any change to the generator fails it.
- Particle `i` spawns at `emitStart + emitDuration × (i + u)/count`, one jittered slot per particle, for an even flow; `emitDuration` 0 is a burst. Its state is closed-form in its age: `p₀ + v·age + ½·g·age²`, rotation `θ₀ + spin·age`, and opacity falling linearly over the last `fadeOut` fraction of its life. Only indices whose spawn lies in `[t − max lifetime, t]` are evaluated. A test checks this window against a full scan.
- Particles are drawn in index order with per-particle alpha (no isolation layer). Their bounds are unknown, so layers stay unbounded. The cache hashes `t`.

## Evidence
- Core unit tests:
  - path: line lengths, contour jumps, tangent angles, a closed square, quarter-circle length and midpoint, degenerate paths;
  - particles: generator determinism and uniformity (mean of 100k ≈ 0.5), the candidate window against a full scan at 60 times × 3 emission windows, closed-form fade, and order independence.
- `motion-path` and `particles` goldens (particles combined with motion blur). The fixture-wide tests cover both: cache on/off, workers 1 vs N, random access.
- Timing (M2, 1080p60, 3 s, end-to-end with encode, 2 trials):
  - 1,000 particles: 1.17–1.22 s (w1), 1.11–1.18 s (w4);
  - 10,000 particles: 1.95–2.00 s (w1), 1.74–1.80 s (w4).

## Consequences
- Particles have no collisions, attractors, trails or sprites, and emitters do not move independently of the layer (animate the layer instead). Adding these later must keep the closed form.
- Changing the generator, the slot formula or the channel assignment changes every particle scene. Treat these as a versioned contract: the pinned values guard them.
