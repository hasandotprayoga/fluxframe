# ADR 0007 — Compositing order, effects, masks, blend modes and offscreen budget (M2B.3)

Status: accepted (M2B.3), 2026-12-14

## Decisions
1. **Order (normative):** content → group `clipPath` → `effects` in list order → group `mask` → `opacity` → `blendMode` into the parent. This is the MOTION_GRAPHICS.md order. Tests prove it: blur spreads past a clip, a mask removes blurred content, and opacity applies to content and shadow together.
2. **Isolation:** a node gets an offscreen layer when it has effects, a non-normal blend mode, or (for groups) opacity < 1 or a mask. Leaf opacity without these is still folded into the paints, so M1/M2 output is unchanged. All 51 earlier goldens stayed pixel-identical.
3. **Layer stack:** `L1(alpha, blend) → L2(image filter) → clip + content`. After L2 is restored, the mask is drawn as a full-clip layer composited with `DstIn` (transparent outside the path, so the group is cleared there; anti-aliased edges are multiplied exactly once). Without a mask, a single layer carries the filter, alpha and blend.
4. **Effects:** `blur {sigma}` is Skia `image_filters::blur` with Decal tiling (transparent outside). `shadow {dx, dy, sigma, color}` is `image_filters::drop_shadow` (shadow beneath content). Effects are chained in list order; sigma and offsets are in local pixels, so they scale with the layer. `effects[i].sigma` is animatable. A sigma of 0 makes blur an identity and shadow sharp. Limits: 8 effects, sigma ≤ 100, |dx|,|dy| ≤ 1000.
5. **Blend modes:** `normal` = SrcOver, `multiply`, `screen`, `add` = Skia `Plus` (premultiplied sum, clamped). They are tested against closed-form formulas at opacity 1 and 0.5 (±1.5/255). A group's blend applies to its isolated result.
6. **Clip and mask:** static paths in the group's local coordinates (same path-data subset as `path` layers), anti-aliased. `mask.opacity` scales coverage. Luminance, inverted and image masks are deferred, as the spec says.
7. **Offscreen budget:** `Limits::max_offscreen_bytes`, default 256 MiB per frame (the spec's job budget, applied per frame because frames are rendered serially). Every layer is charged **before** `save_layer`. The charge is (device clip bounds + effect padding mapped by the current matrix's max scale)² × 4 bytes. Filter layers are charged 3× (layer + up to two filter result surfaces). Siblings release their charge, so only nested live layers add up. Exceeding the budget is `RenderError::OffscreenBudget` (CLI exit 4). Nothing is allocated past the budget, and the canvas is restored to its base save count. `render --stats-json` reports `offscreen_peak_bytes`.

## Evidence on what the budget estimate means
The estimate is an accounting bound derived from the scene, not a measurement of Skia's allocator. On a deliberately heavy 1080x1920 scene (3 nested isolated groups, blur/shadow with sigma up to 40, two masks) the estimate peaked at 136.6 MiB. Peak RSS was 798 MiB, against 632–647 MiB for the effect-free bench A scene, a difference of about 150–165 MiB. That difference also includes allocator high-water and FFmpeg variance, so it is consistent in order of magnitude with the estimate, not an exact match. Skia's resource cache stayed at 0 bytes (measured).

## Consequences
- CPU blur at large sigma on full-HD layers is slow: 2.8 fps end-to-end on the heavy scene. That is input for M3 profiling (for example, tighter layer bounds from content bounds).
- Layers are sized to the clip, not the content. Content-bounded layers are a possible M3 optimization and must keep pixel equivalence.
