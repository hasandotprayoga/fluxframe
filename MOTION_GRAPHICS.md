# Motion graphics technical specification — v0.2

Status: proposed contract, not implemented. Companion to PRD.md.

## Product positioning
FluxFrame targets programmable 2D motion graphics, kinetic typography, animated infographics, product ads and UI explainers. It is not a browser, general NLE or After Effects clone. Amended 2026-12-14 (owner approval, docs/plans/3d.md): it supports 2.5D motion design (flat layers placed in 3D and seen through a camera, ADR 0022) and, planned in 3D.2, simple CPU-rendered solids. It remains no general 3D engine: there is no scene import beyond what the plan lists, no physics and no GPU requirement. Native rendering and validated data are differentiators; performance superiority must be measured. Preserve local-first CPU fallback.

## Canonical scene model
Extend existing v1 JSON additively. Strict validation and explicit defaults apply. All coordinates are pixels, time seconds, rotation clockwise degrees, color sRGB #RRGGBB or #RRGGBBAA. Array order is back-to-front. Every node has unique id, type, optional start/end, x/y, scaleX/scaleY, rotation, opacity, anchor and animations. Existing uniform scale remains supported; reject simultaneous uniform and axis-specific tracks if ambiguous. Groups contain children; transforms compose parent × translation × rotation × scale × anchor offset. Visibility intersects ancestors. Group opacity applies to the isolated composited group. No arbitrary expressions, scripts or network resources.

### New node types and styles
- ellipse: width/height; rect adds cornerRadius; path: SVG path-data subset M/L/H/V/C/Q/Z (relative forms allowed if tested). Unsupported commands return errors. Fill rule nonzero/evenodd. Stroke width, cap, join, miter limit; no implicit stroke.
- fill: solid color or linear/radial gradient with local pixel coordinates and ordered stops in [0,1]. Existing color remains shorthand; reject simultaneous color/fill. Gradient geometry is static initially; color/stop animation deferred.
- svg: local asset, explicit bounds and fit; restricted static SVG subset. Reject scripts, external references, foreignObject and unsupported constructs. No SVG animation.
- group: children, optional clipPath in local coordinates, optional alpha mask from local path with fill opacity. Mask is applied to isolated group; luminance/inverted/image masks deferred.
- effects: ordered list of blur (sigma in pixels) and shadow (dx,dy,sigma,color). Apply to isolated node/group after local clipping, then mask, then opacity and blend into parent. Bound offscreen allocation including effect padding. Normal, multiply, screen and add blend modes; define add via Skia plus and test. Default normal.
- text: explicit registered font, fontSize, optional maxWidth, lineHeight in pixels, align left/center/right, direction auto/ltr/rtl. Use Skia paragraph shaping; preserve grapheme clusters and ligatures. No system fallback in deterministic fixtures; explicit ordered font fallback. Missing glyph policy must be documented. Per-cluster animation uses shaped cluster bounds, not individual Unicode code points; preserve shaping, reject unsupported complex cases with actionable errors rather than corrupting text. Rich text and text-on-path deferred.

## Animation contract
Keep existing numeric keyframes. Add x/y, scaleX/Y, rotation, opacity, strokeWidth, cornerRadius and effect sigma as explicitly typed animatable properties where applicable. Unknown properties fail validation. Color interpolation, path morphing and gradient animation are later features. Track times are composition-relative; nested timeline SDK helpers flatten offsets into canonical tracks. No overlapping tracks on same property. Before/after clamp. Outgoing easing controls segment. Cubic Bezier uses x control points in [0,1], finite y controls, deterministic bounded root solver. Opacity clamps to [0,1]; scale may overshoot. Reject invalid geometric values or document clamp policy per property.

Spring easing: analytic damped oscillator with mass >0, stiffness >0, damping >0, initial velocity zero for MVP; under/critical/overdamped cases. Evaluate from absolute segment time; normalize endpoint to 1, reject near-zero normalization denominator, document overshoot and endpoint behavior. No stateful simulation. Stagger, repeat, reverse, yoyo, sequence and parallel are SDK compilation helpers producing finite keyframe tracks, with explicit repeat count and bounded expansion. For spring segments reversed by SDK, preserve time-reversed easing rather than silently substituting forward easing. If unsupported, reject. Per-cluster animation is a text-specific track template with cluster index delay; cluster order is visual order, with explicit documentation for RTL. Seeded procedural animation, path-following, trim paths, morphing, motion blur and particles are P2 experiments, not MVP promises.

### Proposed example (validate against final schema before publishing)
```json
{
  "version": 1, "width": 1080, "height": 1920, "fps": 60,
  "duration": 4, "background": "#101029",
  "layers": [
    {"id":"shape","type":"rect","x":780,"y":600,"width":260,"height":260,"anchor":"center","cornerRadius":48,
     "fill":{"type":"linear","from":[0,0],"to":[260,260],"stops":[{"offset":0,"color":"#C4B5FD"},{"offset":1,"color":"#7C3AED"}]},
     "animations":[{"property":"rotation","keyframes":[{"time":0,"value":0,"easing":"easeOutCubic"},{"time":1.4,"value":135}]}]},
    {"id":"title","type":"text","text":"Motion. Reimagined.","fontFamily":"Demo Sans","fontSize":76,"color":"#FFFFFF","x":80,"y":900,"maxWidth":900,
     "animations":[{"property":"opacity","keyframes":[{"time":0.5,"value":0,"easing":"easeOutCubic"},{"time":1.7,"value":1}]}]}
  ]
}
```
Font must be registered as specified in PRD; example is illustrative, not an executable fixture yet.

## SDK design
Provide typed node builders and timeline helpers inspired by animation libraries, not API compatibility. Timeline.from/to/sequence/parallel/stagger/repeat compile to JSON; resolve initial values explicitly, reject conflicting tracks. Rust remains authoritative for validation and sampling. SDK must not implement an independent export renderer. Generate schema fixtures and validate both sides. Preview is optional later; use shared evaluation semantics and pinned fonts/assets.

## M2B implementation gates
- M2B.1 Vector: paths, ellipse, rounded rect, gradients, stroke, restricted SVG. Gate: golden frames for fill rules, transforms, gradients and invalid SVG.
- M2B.2 Animation: cubic Bezier, analytic spring, nested groups and timing helpers contract. Gate: endpoint tests, spring damping cases, random-order frame sampling equals sequential pixels; invalid/duplicate tracks rejected.
- M2B.3 Compositing: clipping, alpha masks, group opacity, blur/shadow, blend modes. Gate: overlapping translucent shapes and masked effects match documented order; offscreen memory bounded.
- M2B.4 Typography: multiline shaping, explicit fallback, per-cluster animation. Gate: Latin ligatures, combining marks, RTL and missing glyph fixtures; unsupported cases documented. SDK helper implementation may be completed in M4, but canonical fixtures must exist now.
- M2B.5 Showcase: four-second brand reveal, kinetic typography, animated chart, product ad and UI card transition. Gate: render PNG samples and valid MP4; document exact supported features and measured baseline. Stop for approval after each sub-gate.

## Performance and safety
Cache immutable decoded assets, shaped text and static subtrees; never reuse across changed masks, blend dependencies, transform-sensitive rasterization or color spaces. Track cache bytes and evict under budget. Render frames in arbitrary order; encoder receives ordered frames. Limit path commands, gradient stops, nesting depth, keyframes, text length, decoded assets and offscreen surface bytes; proposed defaults 10k path commands/node, 64 stops, depth 32, 100k total keyframes, 16k text code points/node, 256 MiB offscreen budget/job. Validate before allocation. Profile CPU before GPU. Incremental rendering is P2: invalidate affected time ranges and dependencies, cache lossless frames or independently encoded segments with compatible settings; full re-encode fallback. Zero-copy is P3 research; do not equate GPU readback with zero-copy.

## References to verify during implementation
- https://skia.org/docs/
- https://docs.rs/skia-safe/latest/skia_safe/
- https://gsap.com/docs/v3/ (API inspiration only)
- https://skia.org/docs/user/modules/skottie/ (optional Lottie adapter P2)
- https://github.com/DioxusLabs/taffy (optional layout P2)
