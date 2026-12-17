# FluxFrame — Product Requirements & Technical Design

Status: Draft v0.2 | Target: local-first, browserless 2D motion graphics engine

## 1. Product vision
Build an open-source candidate programmable 2D motion graphics engine for developers and AI agents. Accept a declarative, versioned JSON scene graph and export deterministic video without Chromium. Prioritize measurable throughput, predictable memory, and developer experience over CSS compatibility. FluxFrame is a working name; availability and licensing have not been checked.

### Users and use cases
- Developers generating product ads, social videos, subtitles, and motion graphics from templates.
- AI agents generating validated compositions rather than executable code.
- SaaS operators rendering batches locally or on workers.

### Success metrics
- Export a valid H.264 MP4 from JSON using a CLI on macOS ARM64 and Linux CPU.
- Deterministic frame pixels on the same backend, fonts, assets and build.
- Benchmark against Remotion and HyperFrames with equivalent scenes and encoding settings.
- Stretch target: 30 seconds at 1080x1920, 60 fps in <=15 seconds end-to-end (120 output fps). This is an unverified aspiration, not a release guarantee. First establish CPU baseline; do not claim superiority without evidence.

## 2. Scope and priorities
P0 proof of concept: solid background, rectangle, text, PNG/JPEG image, position/scale/opacity animation, single-frame PNG, silent MP4, CLI, profiling. CPU only.
P1 MVP: versioned schema, groups, rotation, clipping, keyframes, vector paths, gradients, masks, shadows, blur, blend modes, spring/stagger animation, shaped multiline text and per-cluster text animation, asset caching, bounded parallel rendering, audio mixing, TypeScript SDK, tests and docs. See MOTION_GRAPHICS.md for normative details.
P2: video layers, GPU Metal/Vulkan, hardware encoding, browser preview, advanced typography and transitions.
P3: zero-copy GPU interop, distributed rendering, studio, AI generation, batch API and commercial cloud. No accounts, billing, marketplace, web editor, arbitrary JS or HTML execution in P0/P1.

## 3. Architecture decisions
- Rust stable workspace; skia-safe CPU raster first. Serde/serde_json for schema; Clap for CLI; Rayon only after serial baseline; tracing for diagnostics; thiserror for typed errors. Pin tested versions and commit Cargo.lock.
- FFmpeg and ffprobe external binaries, discovered via PATH or explicit flags. No shell interpolation; use std::process::Command. Review FFmpeg build/codec licensing before distribution.
- TypeScript SDK emits JSON; initial integration invokes CLI via child_process.spawn. napi-rs is optional after profiling proves need.
- GPU backend behind feature flags; do not require GPU or browser to run default CLI. CanvasKit preview and Nuxt 4/Tailwind/Shadcn Vue/Pinia are future options, not MVP dependencies.
- Consider FFrames as prior art; audit license and code before reuse. No copying without compliance.

```mermaid
flowchart TD
 A[JSON / TypeScript SDK / AI] --> B[Validate and compile scene]
 B --> C[Resolve assets and fonts]
 C --> D[Evaluate timeline at frame index]
 D --> E[Skia CPU renderer]
 E --> F[Bounded ordered frame queue]
 F --> G[FFmpeg rawvideo stdin]
 G --> H[MP4 output]
 C --> I[Audio inputs P1]
 I --> G
 D --> J[PNG snapshot]
```

## 4. Repository
```
fluxframe/
  Cargo.toml
  Cargo.lock
  crates/core/       # schema, validation, timeline, compiled scene
  crates/renderer/   # renderer interface, Skia CPU, assets
  crates/encoder/    # FFmpeg process and output validation
  crates/cli/        # executable fluxframe
  packages/schema/   # JSON Schema and fixtures
  packages/sdk/      # TypeScript SDK (P1)
  examples/          # compositions and licensed assets
  benchmarks/        # harness, fixtures, raw results
  docs/              # ADRs, setup, schema and usage
  PRD.md
```
Avoid splitting into more crates until boundaries justify it. Keep core independent of Skia and FFmpeg.

## 5. Composition contract v1
```json
{
  "version": 1,
  "width": 1080,
  "height": 1920,
  "fps": 60,
  "duration": 5,
  "background": "#101010",
  "assets": {"photo": {"type": "image", "src": "assets/product.png"}},
  "layers": [
    {"id":"photo", "type":"image", "asset":"photo", "x":540,"y":700,"width":800,"height":800,"anchor":"center","fit":"contain"},
    {"id":"title","type":"text","text":"Hello World","x":540,"y":1400,"fontSize":80,"fontFamily":"Demo Sans","color":"#ffffff","anchor":"center","animations":[{"property":"opacity","keyframes":[{"time":0,"value":0,"easing":"linear"},{"time":1,"value":1}]}]}
  ]
}
```
- Time in seconds; integer fps 1–120 initially. Frame count = ceil(duration * fps); sample frame i at i/fps, i in [0,N). Encoded duration N/fps. Use integer frame indices as canonical clock; document rounding.
- Pixels, top-left origin, positive x right/y down; rotation clockwise degrees; scale defaults 1, opacity 1, rotation 0, anchor top-left. Center anchor refers to local bounds. Array order is back-to-front. Groups (P1) inherit transform and opacity; group opacity must composite as a group, not independently per child.
- Layer visibility [start,end), defaults [0,duration). Keyframe time is composition-relative. Before/after track clamp to first/last value; easing belongs to outgoing segment. Strictly increasing keyframe times. Reject duplicate tracks per property. Support linear, easeInQuad, easeOutCubic, easeInOutCubic; numeric properties only initially.
- Node types P0: rect (width,height,color), image (asset,width,height,fit contain/cover/stretch), text (text,fontFamily,fontSize,color). Text uses explicit bundled font; no silent system font fallback in benchmark. Define text bounds from measured glyph layout. Multiline and shaping P1; unsupported scripts must be documented.
- Validate unknown fields, unsupported versions, duplicate IDs, missing assets, nonfinite numbers, invalid colors, dimensions, time ranges, opacity, and invalid keyframes. Error includes JSON path. Schema and Rust validation must agree; golden fixtures for both.
- Default limits: dimensions <=4096 each, <=16M pixels, duration <=300s, <=1000 nodes, <=256MB decoded assets per job (configurable). Local relative assets only; canonicalize and reject escapes from project root including symlinks. No network fetch or arbitrary code execution. Explicit font registry documented in project setup.

## 6. Rendering pipeline
1. Parse and validate JSON, resolve assets relative to composition directory, decode once, compile immutable scene and tracks.
2. For each frame index evaluate properties directly; no dependence on previous frame. Draw background and visible nodes with Skia save/restore, transforms and clipping. Use explicit sRGB, opaque output for MP4; alpha PNG optional later.
3. CPU raster surface per worker. Read pixels with explicit RGBA8888 layout and stride; pack rows if needed. Ensure premultiplied alpha is composited before encoding. Never assume native channel order.
4. Serial render first. P1 bounded worker pool: schedule contiguous windows, reorder by frame index, write ordered frames to encoder; cap in-flight buffers by memory budget. No unbounded Vec of frames. Backpressure and cancellation on writer failure.
5. Cache decoded images, fonts, text layout and static raster subtrees. Cache keys include asset identity, dimensions, style, backend and relevant transforms. Do not cache final composited layers across changing blend/clip dependencies. Add cache hit/miss metrics and pixel equivalence tests.
6. FFmpeg consumes raw RGBA via stdin. Example (silent P0):
```sh
ffmpeg -hide_banner -loglevel error -f rawvideo -pixel_format rgba -video_size 1080x1920 -framerate 60 -i pipe:0 -an -c:v libx264 -preset fast -crf 20 -pix_fmt yuv420p -movflags +faststart output.tmp.mp4
```
Require even dimensions for yuv420p MP4 or reject with clear message. Drain stderr concurrently, close stdin, await exit, verify with ffprobe, atomically rename temp file on success. Clean partial files on failure. Refuse overwrite unless --force. Handle broken pipe and SIGINT. Do not hide errors.
7. P1 audio: explicit local audio tracks with start, trim, gain; resample to 48kHz, mix with silence and trim/pad to N/fps, AAC output. Test offset and duration; no reliance on -shortest alone. P2 video layers need decode/seek cache and timestamp handling (including VFR).

### Renderer interface (conceptual)
```
Renderer::render_frame(compiled_scene, frame_index, target_buffer) -> Result<FrameStats>
Encoder::write_frame(index, rgba_bytes) -> Result<()>
Encoder::finish() -> Result<OutputMetadata>
```
Implementation may adjust ownership/lifetimes. GPU contexts are thread-affine; do not assume CPU worker strategy applies to GPU. Zero-copy requires platform-specific texture/encoder interoperability and is not achieved by piping raw pixels to FFmpeg.

## 7. CLI and SDK
```
fluxframe validate demo.json
fluxframe frame demo.json --frame 0 -o frame.png
fluxframe render demo.json -o demo.mp4 --workers 1 --preset fast --crf 20
fluxframe render demo.json -o demo.mp4 --stats-json stats.json --force
```
P0 supports workers=1; reject unsupported values until P1. Optional --ffmpeg-path and --ffprobe-path. Logs/progress stderr; machine-readable stats file. Exit 0 success, 2 invalid input, 3 asset error, 4 render error, 5 encoder error (document other failures). Progress counts written frames, completion only after encoder succeeds.
P1 SDK: typed Composition, rect/text/image/group builders, keyframe helpers, validate(), render() spawning CLI without shell. Expose cancellation and progress. JSON is source of truth; no arbitrary callback execution in engine.

## 8. Performance and benchmarking
Primary machine: Apple M2 macOS ARM64; record RAM, OS, power mode, thermal state, tool versions. Linux CPU CI smoke test. Fixtures: A solid+animated rect; B product photo+animated text+logo; C multiple images/groups/opacity; D audio P1. Test 1080p landscape and portrait, 30/60 fps, 5/30 seconds. Use identical assets/fonts, motion, frame count, codec, CRF/preset and comparable visual output. If competitors cannot match settings, disclose differences. Run warm-up and >=3 measured trials; report median and range, cold start separately. Record wall time, render fps, encoder time, peak RSS, output bytes, CPU/GPU usage where available. Validate frame count, dimensions, duration, and sampled frame similarity. No speed claims without raw results. Profile before optimizing; distinguish render, readback, pipe backpressure and encoding. Track regressions on same machine; no flaky absolute timing assertions in CI.

## 9. Tests and acceptance criteria
- Unit: frame count and boundary sampling; easing endpoints; transform composition; visibility; schema errors; cache invalidation.
- Golden: pinned font/assets, PNG snapshots at first/middle/last frame; same backend exact pixels, cross-platform tolerance documented.
- Integration: CLI renders 2s 320x240 30fps fixture; ffprobe confirms 60 frames, H.264, correct dimensions, duration within one frame. Invalid JSON, missing image, missing FFmpeg, existing output, encoder failure produce nonzero exit and no final artifact.
- P1: workers 1 vs N identical pre-encode pixels and frame order; memory stays bounded as duration grows; audio alignment within one video frame; SDK produces valid composition.
- Security: traversal/symlink escape rejected, oversized input rejected, no shell injection, no remote URLs. Untrusted assets in hosted deployment require process isolation and resource limits; hosting out of scope.
- CI: cargo fmt --check, cargo clippy --workspace --all-targets -- -D warnings, cargo test --workspace; install documented FFmpeg and fonts. SDK typecheck/tests when added. No fabricated test or benchmark results.

## 10. Implementation milestones and gates
M0 (setup): inspect environment, verify Skia build and FFmpeg, document dependencies, create ADR and workspace. Gate: compile on target and render one PNG.
M1 (serial POC): rectangle/text/image, deterministic frame sampling, MP4 piping, CLI and tests. Gate: integration fixture passes; benchmark raw baseline recorded.
M2 (schema/timeline): versioned schema, validation, groups/keyframes, fixture suite. Gate: schema parity and golden tests.
M2B (motion graphics): implement the staged feature gates in MOTION_GRAPHICS.md after M2 and before M3. Gate: motion fixtures, random-access parity, visual tests and SDK contract fixtures pass.
M3 (performance): profiling, bounded parallel workers, cache, memory metrics. Gate: pixel equivalence and measured comparison; retain optimizations only with evidence.
M4 (MVP): audio, TS SDK, docs, Linux/macOS CI. Gate: acceptance suite and reproducible setup.
M5 (optional): Metal first on M2, Vulkan later, hardware encoding. Gate: measured gain and visual parity; CPU fallback retained.
M6 (optional): CanvasKit preview, Nuxt studio, AI JSON generation, cloud jobs. Separate PRDs before implementation.
Indicative schedule: POC 1–2 weeks; MVP 4–8+ weeks; GPU/studio exploratory. Estimates not commitments. Stop after each gate and report blockers.

## 11. Risks and unresolved decisions
- Skia build complexity, font shaping, color fidelity, FFmpeg licensing, binary distribution and platform differences.
- CPU/GPU copies and encoder bottlenecks may erase rendering gains. Benchmark first.
- Browser preview parity is not guaranteed; use shared fixtures and pinned assets.
- Resolved: the code is released under MIT OR Apache-2.0 (see LICENSE-MIT and LICENSE-APACHE). Dependency license audit, naming, monetization and hosting remain open.
- Exact package versions, API signatures and supported hardware must be verified during M0. No code has been implemented or tested as part of this PRD.

## 12. Motion graphics specification
MOTION_GRAPHICS.md is normative for M2B and extends the v1 composition contract. Its explicit semantics take precedence for new fields; existing v1 fields remain compatible. BENCHMARKS.md extends section 8. M0 and M1 remain unchanged.

## 13. Technical references
- https://github.com/rust-skia/rust-skia
- https://skia.org/
- https://ffmpeg.org/ffmpeg.html
- https://ffmpeg.org/ffprobe.html
- https://docs.rs/rayon/
- https://serde.rs/
- https://napi.rs/
- https://skia.org/docs/user/modules/canvaskit/
- https://wgpu.rs/
- https://docs.rs/fframes/latest/fframes/
- https://www.remotion.dev/docs/
- https://github.com/heygen-com/hyperframes
References are starting points from the design discussion; verify current documentation and licenses during implementation.
