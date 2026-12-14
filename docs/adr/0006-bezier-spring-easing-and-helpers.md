# ADR 0006 — Cubic Bézier, analytic spring, clamp policy and timing helpers (M2B.2)

Status: accepted (M2B.2), 2026-12-14

## Context
MOTION_GRAPHICS.md requires cubic Bézier and spring easings with deterministic evaluation and random access. It also requires a documented clamp policy, and stagger/repeat/reverse/yoyo/sequence/parallel helpers that compile to finite canonical tracks.

## Decisions
1. **Easing JSON:** either a name (unchanged) or an object `{"type": "cubicBezier", x1, y1, x2, y2}` / `{"type": "spring", mass, stiffness, damping}`. A custom serde visitor dispatches on string vs map, so unknown names, unknown types and extra fields are parse errors at the keyframe's `easing` path. Limits: `x1, x2 ∈ [0,1]`, `y1, y2 ∈ [-100, 100]`, mass `(0, 1000]`, stiffness `(0, 1e6]`, damping `(0, 1e5]`.
2. **Bézier solver:** x(s) is monotonic when x1, x2 ∈ [0,1], so x→s uses **64 fixed bisection steps** (no Newton iteration, no early exit). The result is a pure function of the input, bit-identical on every call, and has no failure modes (including vertical tangents).
3. **Spring:** a damped oscillator released from rest (v₀ = 0). Closed forms are used for ζ < 1, ζ = 1 and ζ > 1. The overdamped form uses decaying exponentials only (`e^{-(a∓g)t}`), so it cannot overflow. It is continuous with the critical case (tested at ζ = 1 + 5·10⁻⁸). The spring is evaluated at **absolute seconds since the segment start**, so a longer segment does not stretch it. Progress is normalized by the response at the segment end, which makes the segment end exactly at the next keyframe value. That gives a velocity discontinuity if the spring hasn't settled; this is documented, not hidden. A segment whose end response is < 10⁻⁶ is rejected at validation. No state is carried between frames.
4. **Clamp policy** (applied at sampling, after easing): opacity is clamped to [0,1]; `scale`, `scaleX`, `scaleY` to ≥ 0 (a negative result means invisible, never mirrored); `cornerRadius` to [0, min(w,h)/2]; `strokeWidth` ≤ 0 means no stroke. `x`, `y` and `rotation` are not clamped. Keyframe *values* are still range-checked as before; only the eased overshoot between keyframes can leave the range.
5. **`scaleX`/`scaleY`:** new static and animatable properties that multiply with `scale` (effective `scale·scaleX`, `scale·scaleY`). They were added because MOTION_GRAPHICS.md lists them as typed animatable properties.
6. **Timing helpers** stay outside the JSON. `fluxframe_core::helpers` is the reference expansion, with exactly specified arithmetic. A shared case file (`fixtures/helpers/cases.json`, 22 cases with hand-written expectations) is the contract for future SDKs. Reversing a spring is rejected (`spring_not_reversible`) rather than approximated. Non-yoyo repeat and sequences require continuity, because the canonical format cannot represent a jump.
7. **Nested groups:** M2 already implements them with inherited transforms, visibility and isolated opacity. M2B.2 adds no group features. The random-order-equals-sequential golden test covers the new fixtures.

## Consequences
- Easing evaluation remains a pure function of `(u, segment duration)`, so random access is unaffected.
- `Easing` is no longer `Eq` (it has float parameters).
- Not implemented: initial spring velocity, color/path interpolation, per-cluster text tracks (M2B.4), and the SDK itself (M4).
