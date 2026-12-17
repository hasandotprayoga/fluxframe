# FluxFrame progress

## Plane-space effect cache for 3D layers (2026-12-15) — status: DONE on macOS
ADR 0024. This is option 2 of `video-generator/docs/fluxframe-blur-3d.md`, requested by the owner.
- **Implemented:**
  - `draw_cached_local()` and `local_plan()` in `crates/renderer/src/lib.rs`. Under a projective matrix, content and effects are rendered in the layer plane at a scale rounded up to a quarter octave, then projected. Opacity is applied at the blit.
  - The cache key (`cache::signature(..., local)`) has no camera, own transform or opacity.
  - Fallback to the device path if the layer reaches behind the viewer, or if the offscreen would exceed 8192 px a side or 2× the clip area.
- **Tests:** two new tests in `three_d.rs`:
  - `plane_space_effects_match_a_scaled_2d_layer`: a card at z=200 with shadow and blur against a 2D card scaled by the projection factor. Measured max delta 12, about 1 % of pixels over 2; tolerance 16 and 2 %. The old device path gave ≤ 6.
  - `a_moving_camera_reuses_plane_space_effect_images`: panning camera plus fade. Cached equals uncached, and ≥ 7 hits in 10 frames.
  - No golden changed: no valid fixture has effects on a projective 3D plane.
- **Measured** (`--workers 2`, 1080x1920, release, this Mac; single runs, not benchmarks):

  | File | end-to-end fps, previous fix → now | cache hits now |
  |---|---|---|
  | bench 4_3d_kamera_gerak (render fps) | 25.7 → 132.4 | 522 / 540 |
  | bench b_3d_z200_8elips (render fps, 3 runs) | 269.7 → 270–275 | 464 / 480 |
  | bench 3_3d_kamera_diam (render fps, 3 runs) | 121.9 → 187–190 | 522 / 540 |
  | styleA_blur (120 frames) | 27.9 → 32.0 | 0 → 582 of 1084 |

  - The styleA_blur misses come from effects on groups with animated children: `win` (moving clouds), `post` (rotating atom) and `plant` (swaying leaves). Without those effects and `tsh`, it runs at 53.7 fps.
  - styleA and styleB do not use this path; their 10–15 % run-to-run differences are noise.
- `cargo fmt --check`, `cargo clippy --workspace --all-targets -D warnings` and `cargo test --workspace --release` all pass.

## Fix: blurred 3D layers off the z=0 plane (2026-12-15) — status: DONE on macOS
Report: `video-generator/docs/fluxframe-blur-3d.md`.
- **Cause:** `layer_bounds()` and `motion_bounds()` used Skia `Matrix::min_scale()` for the antialiasing outset. It returns −1 for perspective matrices, so every 3D layer with z ≠ 0 got `None`. Effect layers were then canvas-sized (unbounded `save_layer`), and the raster cache was skipped (hit 0 / miss 0).
- **Fix:** new `aa_outset()` in `crates/renderer/src/lib.rs`. Affine matrices still use `min_scale`. Projective ones use the smallest singular value of the map's Jacobian at the corners of the local bounds. Content at or behind the viewer still falls back to unbounded layers, as before.
- **Test:** `three_d.rs::blurred_layers_off_the_z0_plane_use_tight_layers_and_the_cache`. Four blurred ellipses at z=200 must give an offscreen peak smaller than one canvas, cache hits/misses of (12, 4), and frames identical to uncached ones. Without the fix the peak is 921 600 B (3× the canvas).
- **Measured** (`render --workers 2`, 1080x1920, 60 frames, release, this Mac; files in `video-generator/produksi/demo-gaya-aset/bench_blur/`). These are single runs, not benchmarks:

  | File | render fps before → after | cache after |
  |---|---|---|
  | b_3d_z200_8elips (still camera) | 1.3 → 269.7 | 464 hit / 16 miss |
  | d_3d_z200_rectbesar | 9.4 → 194.2 | 58 / 2 |
  | 3_3d_kamera_diam | — → 121.9 | 522 / 18 |
  | 4_3d_kamera_gerak (moving camera) | 1.1 → 25.7 | 0 / 540 |
  | 2_2d_parent_gerak (2D reference) | 20.9 → 23.4 | 0 / 540 |

- **Output:** frame 45 before vs after: PSNR inf (d), 82 dB (b), 59 dB (4). The comparison goes through H.264, and the frames look identical side by side.
- `cargo fmt --check`, `cargo clippy --workspace --all-targets -D warnings` and `cargo test --workspace --release` all pass.
- **Not done:** the report's option 2 (rendering the plane and its effects in local space so a moving camera still hits the cache). With a moving camera, 3D now runs at the same speed as the 2D moving-parent case.

## 3D.2 — Solid meshes and lights (owner approval 2026-12-14) — status: DONE on macOS (Linux goldens: CI pending)
ADR 0023.
- **Implemented:**
  - `mesh` layers: box, sphere, cylinder, plane, and `extrude` of path data or text. Triangulation uses lyon_tessellation; it is the new dependency.
  - `material`: color, roughness, emissive, faceColors.
  - Root `lights`: ambient, directional with shadow maps, point.
  - CPU rasterizer with a depth buffer and 2×2 supersampling, plus Lambert and Blinn-Phong lighting.
  - Meshes are sorted together with 3D planes.
- **Tests:**
  - `three_d.rs` has 7 new tests:
    - the sphere silhouette area is within 3 % of the analytic projection;
    - the nearer mesh wins whatever the list order;
    - a box face lit head-on equals its color (±2), and ambient-only matches the linear-light formula;
    - a box casts a shadow on a floor plane, and the far floor is unchanged;
    - effects, motion blur and the cache give identical frames;
    - extruded text renders, and an evenodd ring keeps its hole;
    - meshes behind the camera are skipped.
  - `solid.rs` unit tests: signed volume of box, sphere and cylinder is exact or within 1 %, including an extruded ring with a hole; curve flattening stays within 0.05 px of a circle.
- **Fixtures:** valid/three-d-solids (+3 macOS goldens, checked visually), invalid/mesh-* (6) and light-* (2), semantic/ (7). The total is now 286.
- **Speed:** a 1920×1080 test scene (5 meshes, shadows, point light, moving camera) rendered 120 frames in 8.06 s end to end (14.9 fps) on this Mac. This is one measurement, not a benchmark.
- **Change to 3D.1:** the uniform `scale` now also scales depth (z) in 3D transforms, so a scaled `preserve3d` group of planes keeps its proportions. Existing goldens are unchanged.
- **Sample film:** `examples/cinematic_3d.py` generates `examples/cinematic_3d.json` and a synthesized score. Rendering it gives `out/cinematic-3d.mp4`: 14 s, 1920×1080, 30 fps.
  - It shows 3D.1 cards and text, an extruded title, pillars, orbiting spheres, three lights with shadows, and an orbit/crane/push-in camera.
  - Render time: 420 frames in 41.05 s (10.2 fps end to end).
  - Audio: loudness −16.0 LUFS integrated by ebur128, true peak −2.1 dBFS.
  - Making it led to one fix: `plane` meshes no longer cast shadows.
- **Known limits:** interpenetrating solids are not resolved across meshes (each mesh has its own depth buffer); no textures, bevels, glTF, or lit 3D.1 planes.

## 3D.1 — 3D layers and camera (owner approval 2026-12-14: 3D before the studio) — status: DONE on macOS (Linux goldens: CI pending)
ADR 0022; contract amended in MOTION_GRAPHICS.md.
- **Implemented:**
  - `threeD` layers (`z`, `rotationX`, `rotationY`, `rotation`, `scale`, `anchor`) and the root `camera` (`x/y/z`, `targetX/Y/Z`, `fov`, `roll`, all animatable).
  - `preserve3d` groups, `backfaceVisible`.
  - Plane-side painter ordering, a near-plane clip, and motion blur that follows the camera.
- **Tests:** `crates/renderer/tests/three_d.rs` (7) and `three.rs` unit tests (5):
  - a 3D layer with no z or rotations is pixel-identical to its 2D version;
  - doubling the distance halves the size (±1 px); the camera dolly doubles it;
  - back faces hide; `preserve3d` faces are sorted (front face wins, a 180° turn swaps them);
  - a floor reaching behind the camera is clipped, not dropped;
  - 2D layers keep their place between 3D layers;
  - cache on/off are identical under camera animation with blur and motion blur;
  - camera motion alone is motion-blurred. Mutation-checked: hashing without the projected matrix fails this test.
- **Fixtures:** valid/three-d (+3 macOS goldens, checked visually); invalid/camera-* (3), layer-track-fov, three-d-not-boolean, preserve3d-on-rect; semantic/ (8). The total is now 270.
- **SDK:** `threeD`, `z`, `rotationX`, `backfaceVisible`, `preserve3d`, `Camera`, `cameraTrack()`; the SDK test passes in Rust.
- **Known limits:** crossing planes are not split; no lighting, shadows or depth of field; no solids (3D.2).

## Production follow-ups (owner request 2026-12-14: "kerjakan 1") — status: DONE on macOS (Linux: CI pending)
ADR 0021.
- **Alpha video:** `render --codec h264|prores4444|vp9`, or by output extension (.mp4/.mov/.webm). Transparent backgrounds render to ProRes 4444 (`yuva444p10le` in MOV, PCM 24-bit audio) or VP9 (`yuva420p` in WebM, Opus audio). H.264 still rejects them (exit 2). A mismatched `--codec`/extension is exit 2. ffprobe verification checks codec, alpha (pix_fmt or `alpha_mode`), frame count, duration, tags and the audio codec.
  - Evidence: CLI test `alpha_video_codecs_keep_transparency`. A half-opaque red rect decodes with alpha 128 ± 6 and the background with alpha < 4, for both codecs. An opaque scene in WebM has no alpha plane.
  - Manual check on the `transparent` fixture: alpha PSNR against the PNG frame is 56.7 dB (MOV) and 55.8 dB (WebM).
- **Loudness:** root `"loudness": {"target", "truePeak"}`. It is a two-pass loudnorm analysis followed by one linear master gain (no compressor).
  - Evidence: CLI test `loudness_normalizes_the_mix`. A quiet tone at −29 LUFS reached −20 LUFS (±0.5). With a −9 dBTP ceiling, the true peak measured ≤ −8.95 on PCM, and the warning was printed. `loudness` without audio is exit 2.
  - AAC overshot the ceiling by 0.87 dB on a gated sine; this is documented, not hidden.
  - Fixtures: invalid/loudness-* (4) and semantic/loudness-without-audio. The total is now 255.
- **Preview** reloads when any asset file of the composition changes (CLI test `preview_reloads_when_an_asset_changes`).
- **rotationY fix (owner feedback):** a `top-left` door narrowed only at the bottom, because the projection was centered on the anchor. The viewer now looks at the layer's vertical center (test `rotation_y_converges_both_edges_for_a_top_left_hinge`). The `rotation-y` macOS goldens were updated after a visual check (door now converges at both edges; the center-anchored card is unchanged). The Linux goldens for `rotation-y` need new CI candidates.
- **Bug found by the tests and fixed before commit:** the encoder rejected a negative master gain (attenuating a loud mix).
- **Commands:** `cargo test -p fluxframe-encoder --lib` (14 pass); `cargo test -p fluxframe-cli --test cli` (24 pass); SDK 10/10.

## P2 — motion features (owner approved 2026-12-14: "oke kerjakan p2"; GPU/M5 excluded)
Sub-gates: P2.1 color/gradient animation · P2.2 trim paths · P2.3 motion blur · P2.4 video layers · P2.5 path following + seeded particles.
**All five sub-gates PASSED (2026-12-14).** Merged to main. Remaining owner decision: license.

### Group C — production needs (owner approval 2026-12-14) — status: DONE (macOS verified; Linux CI run 49269359383: only the 27 new goldens were missing)
ADR 0020.
- **Transparent background:** `"background": "transparent"` gives RGBA PNG via `frame`, and `render` rejects it (exit 2).
  - Tests: `render::transparent_background_keeps_unpremultiplied_alpha`, CLI `transparent_background_frame_is_rgba_and_render_is_rejected`.
  - Fixture `transparent`.
- **rotationY + perspective:** a perspective projection matrix about the anchor, and a behind-viewer guard.
  - Tests: `render::rotation_y_projects_with_perspective` checks edge x-positions and heights against the formula within 1 px. `render::rotation_y_cache_matches_uncached` uses θ and θ−180° with equal bounds; a mutation check confirmed that removing the `rotation_y` hash fails it.
  - Fixture `rotation-y`: card flip with a mirrored back, and a door.
- **Pattern fill:** svg or image tile, `patternX` / `patternY` tracks.
  - Test `render::pattern_offset_is_periodic_and_cached_correctly`; a mutation check confirmed that removing the offset hash fails it.
  - Fixture `pattern`.
- **Symbols / `use`:** compiled to groups with prefixed ids, shifted times, overrides (including nested `a/b` keys), cycle detection and a layer-limit guard.
  - Tests: `crates/core/tests/symbols.rs` (3).
  - Fixture `symbols`, plus 4 invalid and 6 semantic fixtures.
- **Color emoji:** COLR/sbix/CBDT/SVG glyphs drawn by Skia's glyph renderer.
  - Test with the system emoji font (Apple Color Emoji, using raised test limits): color only right of the text, and the 0.5-opacity layer sums to 0.50 ± 0.05.
  - CI Linux installs `fonts-noto-color-emoji`.
  - Reviewed frame: 🏡 in full color, aligned to the baseline.
- **Preview:** `fluxframe preview`.
  - CLI test `preview_serves_frames_and_reloads_on_change` covers the page, info, PNG frames, 404s, the foreign-Host 403, reload on edit, and a broken JSON edit that keeps the last frame.
  - Page script checked with `node --check`.
- **SDK:** `useSymbol`, `symbols`, `UseLayer`, pattern `Fill`, `rotationY` / `perspective`, and the `patternX` / `patternY` / `rotationY` properties. Test "symbols, patterns, rotationY and transparent background validate in Rust".
- **Not done:**
  - alpha video codecs;
  - system font fallback (by design);
  - inline-layer pattern tiles (assets instead);
  - preview reload on asset-only edits;
  - loudnorm (group A, optional).
- **Linux goldens:** the 27 candidates for the new fixtures (dash, mirror, path-arcs, radial-ellipse, rich-text, transparent, rotation-y, pattern, symbols) from CI run 49269359383 were reviewed against macos-aarch64. mirror is byte-identical. The others differ only by anti-aliasing: PSNR 56–75 dB, and transparent is 45 dB because the differences fall on its semi-transparent circle edge. Side-by-side diffs of transparent, pattern and rich-text are visually identical. The 99 existing Linux goldens re-rendered byte-identical.

### Group B — text engine (owner approval 2026-12-14) — status: DONE
ADR 0019.
- Rich text `runs` (per-run color, opacity, family, size, italic, letterSpacing), one paragraph. `runs[i].color` / `runs[i].opacity` tracks.
- `letterSpacing` and `fontStyle: "italic"` (registered italic face, else a −0.25 synthetic skew per glyph).
- `SkiaCpuRenderer::text_metrics` + `fluxframe measure` (`--layer`, ad-hoc, `--batch` JSONL), from the drawn shaping.
- Evidence:
  - `typography::text_metrics_match_rendered_pixels`: ink box vs lit pixels within ±1 px for plain, spaced, italic and mixed-size runs. Cluster advances sum to the line width.
  - `typography::run_colors_and_opacity_animate`.
  - `cache::cache_tracks_text_run_tracks`. A mutation check confirmed that removing either run-hash line fails the test.
  - CLI `measure_reports_layer_adhoc_and_batch_metrics`.
  - SDK test "rich text runs validate in Rust".
  - New valid fixture `rich-text` with a reviewed golden (macOS). 9 invalid and 3 semantic fixtures added.
- Deviation: whitespace at a soft wrap has no glyph and is not reported as a cluster.

### Group A — production needs (owner approval 2026-12-14) — status: DONE
Source: the owner's production feature list (HaelTech Short, kept in a separate private project). ADR 0018.
- Negative scale (mirror about the anchor). Eased overshoot stays clamped unless negatives are authored, so the `scale-axes-clamp` golden is unchanged.
- All SVG path commands: S/T reflection; arcs to ≤ 90° cubics (midpoints within 0.03% of the radius); compact flags; degenerate arcs. SVG assets, clips, masks and motion paths gain arcs too.
- `stroke.dash` + animatable `dashOffset`, composed after trim. Periodicity test passes. Cache mutation check: with offset hashing removed the cache test fails; restored, it passes.
- Radial gradient `radius: [rx, ry]`.
- Audio: 64 tracks; sample-exact `fadeIn`/`fadeOut`. The fade-out ends at the played clip end: e2e envelope 0.5 s ramp, plateau, ramp to the source end. Fades longer than the clip → exit 3.
- `max_nodes` 10,000 (1080p60 2 s rig scene, 1k layers: 1.00 s w1 / 0.74 s w4; 10k layers: 1.70 s w1 / 1.14 s w4; 49 MB RSS for validate).
- Missing-glyph errors name the text layer id.
- `fluxframe sheet` contact sheets (10 cells of the 16 s P2 showcase in 1.6 s).
- Fixtures: +`mirror`, `path-arcs`, `dash`, `radial-ellipse` goldens. The old "arc unsupported" fixtures were replaced by bad-flag / unknown-command cases.
- Not done: audio loudness normalization (−14 LUFS). Listed as an alternative in the request; it needs a two-pass design.

### `blurQuality` fast option (owner approval 2026-12-14) — status: DONE
- Root `"blurQuality": "exact" | "fast"`; fast = blur at 1/k for sigma ≥ 10 (k = 2 below 24, else 4); shadows keep a sharp layer (ADR 0017).
- First thresholds (4/16) measured 38–39 dB on a worst-case disc and were rejected; the final ones give ≥ 46 dB, max delta ≤ 6.
- Timing exact → fast (2 interleaved trials): bench E 6.91/7.10 → 4.93/5.18 s; product-ad 2.58/2.65 → 1.42/1.49 s; brand film no measurable gain (the machine was thermal-throttling).
- Video PSNR fast vs exact: E 55.1, product-ad 49.9, brand film 47.5 dB (worst frame 44.8, indistinguishable side by side).
- The earlier HyperFrames GPU result on E (6.92 s) is from a different session; no new matched comparison was run, so no claim.

### Linux goldens — status: DONE
- CI (run 49251738323, ubuntu-24.04, x86_64) rendered 99 golden candidates and uploaded them as an artifact.
- Reviewed against macos-aarch64: 21 byte-identical; 78 differ only by anti-aliasing (PSNR 50.5–88.5 dB; lowest: typography). The worst frames were compared side by side and are visually identical. Committed as `golden/linux-x86_64`.
- From now on CI re-renders Linux goldens on every run (also after a failure) and uploads them as `golden-candidates-ubuntu-24.04` if they differ from the committed set. New fixtures get Linux goldens by reviewing that artifact.

### P2.5 — Path following + seeded particles — status: PASSED (2026-12-14)
- `motionPath {d, progress, autoOrient}` + `motionProgress` track on any layer (core polyline, 32 pieces per curve); `particles` layer with a closed-form, counter-hashed (SplitMix64) particle model (ADR 0016).
- Fixtures: `motion-path` and `particles` (with motion blur) goldens, checked visually: arrow follows and orients along the arc; dot at progress 0.5 at the apex; group + child offsets; fountain with gravity; spinning square burst fading out. Also 8 invalid and 4 semantic fixtures; 199 total, parity passes.
- Tests: path geometry (lengths, jumps, angles, closed square, quarter circle < 0.1% length error, degenerate); particle generator pinned + uniformity; candidate window = full scan; closed-form fade and order independence; SDK builders validated by the Rust CLI.
- Timing (1080p60 3 s, 2 trials): 1k particles w1 1.17–1.22 s / w4 1.11–1.18 s; 10k particles w1 1.95–2.00 s / w4 1.74–1.80 s.
- Evidence: fmt, clippy `-D warnings` clean; `cargo test` 133 passed / 0 failed; SDK typecheck + 7/7; `scripts/acceptance.sh` PASSED; existing goldens byte-identical.
- Limits: no collisions/attractors/trails/sprites; the generator and slot formula are a versioned contract.

### P2.4 — Video layers — status: PASSED (2026-12-14)
- `video` asset + layer (`sourceStart`, `loop`, `fit`); core `VideoSource` trait and pure `VideoInfo::frame_index`; FFmpeg probe (`-count_frames`, demuxer allowlist mov/matroska/avi, `file:` only) and forward-only RGBA decoder in the encoder crate; one shared decoder per asset with a frame ring; CLI `validate`/`frame` gained `--ffprobe-path`/`--ffmpeg-path` (ADR 0015).
- Fixtures: `video-layer` (AVI written by `generate.py`; plain, late start, loop wrap, hold; 3 goldens checked against the expected source indices), 4 invalid, 2 semantic; the old `unknown-asset-type` fixture used `"video"` as its unknown example and now uses `"model3d"`. 185 fixtures, parity passes.
- Tests: frame-index unit test; decoder test (forward, repeat, restart, clamp → same bytes for the same index); shared-ring test (out-of-order, jump, restart, clamp vs a direct decoder); CLI H.264 mapping + w1/w3 byte-identical + broken asset exit 3.
- Bug found by the tests: after a buffer swap the decoder read into an empty buffer (`read_exact` of 0 bytes); fixed by resizing per frame and covered by the decoder test.
- Timing (M2, 5 s 1080p30 H.264 full-frame + rect, 3 interleaved trials): no video w1 1.28–1.31 s / w4 1.20 s; per-worker decoders w1 2.39–2.44 s / w4 2.58–2.61 s; shared decoders w1 2.43–2.46 s / w4 1.94 s, w1 and w4 byte-identical.
- Evidence: fmt, clippy `-D warnings` clean; `cargo test` 127 passed / 0 failed; SDK typecheck + 6/6; `scripts/acceptance.sh` PASSED; existing goldens byte-identical.
- Limits: YUV→RGB conversion is FFmpeg's (golden uses RGB AVI); VFR treated as CFR; video audio ignored; probe decodes the file once.

### P2.3 — Motion blur — status: PASSED (2026-12-14)
- Per-layer `motionBlur {samples 2..32, shutter 0..1 frames}`; centered slot sampling, F16 accumulation with Plus at 1/N; same-signature shortcut; nested blur ignored (ADR 0014).
- Fixtures: 1 valid (`motion-blur`: moving rect, 720°/s star with 16 samples, static ellipse, blurred group with nested blurred child; 3 goldens), 4 invalid; 178 total, parity passes.
- Tests (`crates/renderer/tests/motion_blur.rs`):
  - a static layer with blur is byte-identical to no blur;
  - a moving square keeps its ink (< 1% difference);
  - the streak is 76–81 px for 60 px of exposure travel (31/32 slot span plus the 20 px square), centered within 1 px on the sharp position;
  - shutter 0 equals no blur;
  - frames are identical in forward and reverse render order.

  Cache test: a blurred child stops moving at frame 6. Mutation check: with hashing only at `t`, the test fails; restored, it passes.
- Timing (M2, w1, end-to-end incl. encode, 20 moving rounded rects 1080p60 3 s, 3 interleaved trials): none 1.14/1.14/1.20 s, 8 samples 1.38/1.38/1.49 s, 16 samples + shutter 1 1.68/1.67/1.74 s. The very first run (cold) was 3.49 s and is excluded as warm-up.
- Evidence: fmt and clippy `-D warnings` clean; `cargo test` 121 passed / 0 failed; SDK typecheck + 6/6; `scripts/acceptance.sh` PASSED; existing goldens byte-identical.

### P2.2 — Stroke trim — status: PASSED (2026-12-14)
- `stroke.trimStart` / `trimEnd` / `trimOffset`, static or animated; Skia `trim_path_effect` (Normal, Inverted for wrap); explicit clockwise contours for rect/rrect/ellipse (ADR 0013).
- Fixtures: 1 valid (`trim-paths`: draw-on wave, wrapping spinner, static half rect, wrapped rounded rect, two-contour path; 3 goldens checked visually against expected segments), 3 invalid, 2 semantic; 173 total, parity passes.
- Tests: `Trim::segment` unit test (clamp, wrap both directions, empty, `from < 1`); cache test gains trimOffset/trimEnd cases inside an effect subtree; mutation check (trim hashing disabled → cache test fails; restored → passes). SDK: `Property` and `Stroke` types + test.
- Evidence: fmt and clippy `-D warnings` clean; `cargo test` 118 passed / 0 failed; SDK 6/6 + typecheck; `scripts/acceptance.sh` PASSED; existing goldens byte-identical.
- Limit: trim measures path length with Skia's contour measure; no compatibility with other tools is claimed.

### P2.1 — Color and gradient animation — status: PASSED (2026-12-14)
- Properties `color`, `strokeColor`, `stops[i].color` with `#RRGGBB[AA]` keyframes; unpremultiplied sRGB channel interpolation, clamped (ADR 0012).
- Core: `ColorTrack`/`ColorProp`; `compile_tracks` type-checks values per property and enforces applicability (solid fill or text, stroke present, stop index in range, not in clusters).
- Renderer samples paints at `t`; the raster-cache signature hashes animated sampled colors.
- Schema: keyframe `value` is `number | string`, constrained per property. Fixtures: 1 valid (`color-animation`, 3 goldens), 5 invalid, 4 semantic; 167 fixtures in total, parity test passes.
- SDK: `colorTrack()` + `bad_color`.
- Evidence (this machine): `cargo fmt`, `cargo clippy --workspace --all-targets -D warnings` clean; `cargo test` 117 passed / 0 failed; SDK `npm test` 5/5 and `tsc --noEmit` OK; `scripts/acceptance.sh` PASSED. All existing goldens byte-identical. Cache test extended with fill, stroke and stop color cases inside an effect subtree; with color hashing disabled it fails (mutation check), restored it passes.
- Deviation/limit: interpolation is not perceptual (no OKLab); documented in ADR 0012.

## Competitor benchmark (matched, owner request 2026-12-14) — `benchmarks/results/competitors-20261214-124711`

Setup: Apple M2 (4P+4E, 16 GB), macOS 27.2.1, **on battery 73% → 64%, low power mode off**, FFmpeg 9.0.2, Node 24.18.1. Remotion 4.0.549, HyperFrames 0.10.43, FluxFrame (this build). Scenes are generated from the same JSON (`benchmarks/competitors/README.md`). Encoding is matched: x264 `faster`, CRF 20, yuv420p, BT.709, 1080x1920 @ 60 fps. 1 warm-up + 3 trials, tools interleaved per trial. Wall time and peak RSS are taken over the whole process tree. All outputs were checked: exact frame count, duration and dimensions for every tool and trial.

| Fixture | FluxFrame w1 | FluxFrame w4 | Remotion (default) | HyperFrames (default, Chrome GPU) | HyperFrames (CPU) | Peak RSS MiB FF w4 / Remotion / HF |
|---|---|---|---|---|---|---|
| A rect 5 s | 1.53 | 1.40 | 6.03 | 5.52 | 4.95 | 653 / 2184 / 2187 |
| B photo+text 5 s | 2.15 | 1.77 | 6.44 | 6.05 | 6.05 | 685 / 2322 / 2882 |
| C 50 shapes 5 s | 2.18 | 1.95 | 6.95 | 6.38 | 6.97 | 730 / 2329 / 2886 |
| D text+stagger 5 s | 1.67 | 1.53 | 6.27 | 5.75 | 8.07 | 669 / 2290 / 2709 |
| E masks/blur/blend 5 s | 23.65 | 8.22 | 11.92 | **6.92** | 12.60 | 874 / 3027 / 2676 |
| A rect 30 s | 10.90 | 10.58 | 32.95 | 25.81 | 25.80 | 657 / 2193 / 2204 |
| B photo+text 30 s | 15.77 | 12.89 | 37.13 | 28.51 | 32.13 | 691 / 2334 / 2481 |

Median wall seconds; ranges, cold-start (warm-up) times and PSNR are in `summary.md` of the run.

### Findings
- **A–D (2D, text, images, many shapes):** FluxFrame is 1.8–3.9× faster than the fastest competitor configuration (w4: 2.2–3.95×; w1: 1.8–3.6×). The BENCHMARKS secondary target (≥ 2× on at least two core 2D fixtures) is met on this machine for A, B (5 s), C and D. Only for these fixtures, settings and this machine; not a general claim.
- **E (blur, masks, blend):** HyperFrames with Chrome's GPU compositing is **faster** than FluxFrame CPU (6.92 s vs 8.22 s w4; 23.65 s w1). Against CPU-only Chrome (`--no-browser-gpu`, 12.60 s), FluxFrame w4 is 1.53× faster and w1 is 0.53× (slower). Large-sigma blur on CPU remains FluxFrame's weak point. This is evidence for the GPU question (M5), but not a decision.
- **30 s 1080x1920 @ 60 fps:** FluxFrame 10.6–15.8 s end-to-end (A/B). The aspirational target (≤ 15 s for 30 s 1080p60) is met for A and for B with w4 (12.89 s), and missed for B with w1 (15.77 s). Measured in portrait (same pixel count as 1080p); the landscape 30 s variant was not run.
- **Memory:** FluxFrame peaks at 575–874 MiB for the whole tree, most of it FFmpeg/x264. Remotion uses 2.2–3.0 GiB and HyperFrames 1.8–3.7 GiB (Chrome plus helpers).
- **Cold start:** warm-up runs are within noise of the measured runs for FluxFrame and Remotion. HyperFrames' first run is slower on some scenes (E: 10.46 s vs 6.92 s).
- **Visual similarity** (PSNR of decoded frames vs FluxFrame's pre-encode frames): A/C/E competitors are within 0.5–3 dB of FluxFrame's own encode loss. B: Remotion 3 dB and HyperFrames 1.5 dB lower (image resampling and JPEG intermediates). D: about 21 dB once text is visible. Text bounding boxes agree within 1 px; the difference is glyph rasterization (Skia vs Chrome) along the edges of large, high-contrast text. It is a rendering difference, not a layout error, and it cannot be called "better" or "worse" from this metric.
- **Output size:** HyperFrames files are about 2× larger at the same CRF (`-bf 0` plus its AQ settings); Remotion and FluxFrame are similar.

### Fixture G — batch of 20 variants (`benchmarks/results/batch-g-20261214-132034`)
Template = fixture B (photo, logo, animated title and subtitle), 1080x1920 @ 30 fps, 5 s. Each variant changes title, subtitle, title color and background (3000 frames in total). Each tool used its own batch mechanism:
- FluxFrame: one CLI process per variant (`benchmarks/fluxframe_batch.sh`).
- HyperFrames: `render --batch rows.json --strict-variables` (declared composition variables, default concurrency 1).
- Remotion: bundle once, then `renderMedia()` per row with `inputProps` (`benchmarks/competitors/remotion/render-batch.mjs`).

Encoder matched as above. Variant v02 was visually identical in all three tools. Wall time and peak RSS cover the whole process tree; 1 warm-up + 3 trials, interleaved. Every trial of every configuration produced 20/20 valid outputs (1080x1920, 150 frames).

| Configuration | Total wall s | Per video s | First run (warm-up) s | Peak tree RSS MiB | Output MB |
|---|---|---|---|---|---|
| FluxFrame sequential, workers 1 | 33.05 (32.52–36.31) | 1.65 | 23.88 | 582 | 21.1 |
| FluxFrame sequential, workers 4 | 27.73 (27.57–28.87) | 1.39 | 19.41 | 770 | 21.1 |
| FluxFrame 4 processes × workers 1 | **25.78** (25.38–25.93) | 1.29 | 17.01 | 2303 | 21.1 |
| Remotion (bundle once + renderMedia) | 80.09 (78.69–80.21) | 4.00 | 59.76 | 2301 | 18.7 |
| HyperFrames `--batch` | 83.33 (81.41–84.95) | 4.17 | 84.49 | 3010 | 43.3 |

- FluxFrame finishes the batch 2.4× (sequential w1) to 3.1× (4 processes) faster than the fastest competitor (Remotion). Sequential FluxFrame uses about a quarter of the memory; 4 concurrent FluxFrame processes use about as much as Remotion (4 FFmpeg/x264 instances dominate).
- **Throttling (likely):** for every tool the warm-up run was faster than the measured trials (FluxFrame 23.9 vs 33.1 s; Remotion 59.8 vs 80.1 s). The machine is a fanless MacBook Air M2 (Mac14,2) on battery (60% → 53%), so sustained load most likely throttled it. `pmset -g therm` recorded no warning, so this is not confirmed. Because the tools were interleaved, the comparison is fair, but absolute times depend on the thermal state. Single-video results above were also taken after warm-up.
- HyperFrames' batch output is about 2× larger (same encoder settings as noted above).

### CPU blur investigation (fixture E; owner request 2026-12-14)
Goal: make E faster on CPU **without changing pixels**.
- **Profile** (`sample`, serial, 8 s): Skia raster blur (`ThreeBoxApproxPass` + `GaussianPass`) ≈ 66% of main-thread samples, and bilinear resampling (`bilerp_clamp_8888`, `matrix_2x3`) ≈ 11%. Raster cache: 0 hits / 1200 (the inner blur sigma animates every frame).
- **Ablation** (draw time, serial, 300 frames; baseline 23.0 s): without the card shadow 9.3 s; without the inner blur 12.1 s; without rotation 17.8 s; without the mask 22.6 s. The shadow (sigma 16 over the already-blurred card) is the largest cost, then the inner blur. Rotation costs resampling, because Skia evaluates filters in the layer's local (unrotated) space and maps the result to the device. That is required by the semantics: a shadow rotates with its layer, as in CSS.
- **Pixel-identical options:** none found with a meaningful gain. The cost is Skia's own full-resolution blur, at the resolution the semantics require. Caching does not apply to animated sigma. Splitting work within a frame does not reduce CPU time (`--workers` already uses all cores: E w4 8.22 s vs w1 23.65 s).
- **Measured alternative (not adopted):** a downsampled blur (shrink by k, blur with sigma/k, enlarge; GPU renderers do something similar for large sigma). Tested as a temporary patch, then removed; goldens pass again pixel-exactly.

| Scene (serial draw s) | Exact | k = 2 | k = 4 | Middle frame vs exact (k = 2 / k = 4) |
|---|---|---|---|---|
| E masks/blur/blend | 22.66 | 13.93 (1.6×) | 10.80 (2.1×) | PSNR 51.0 / 52.6 dB, max delta 13 / 15, 10–12% of pixels differ |
| showcase product-ad | 7.28 | 3.70 (2.0×) | 2.44 (3.0×) | PSNR 61.1 / 60.1 dB, max delta 3 |
| showcase brand-reveal | 3.77 | 1.87 (2.0×) | 1.29 (2.9×) | PSNR 60.3 / 61.7 dB, max delta 3 |

  Differences sit only along soft blur edges and are not visible side by side at 100% (reviewed). Adopting this would break the exact-pixel contract, so goldens would need a documented tolerance or an explicit `blurQuality` option. That is a **product decision for the owner**, not taken here.
- **Conclusion for M5 (GPU):** on CPU, exact blur stays roughly at the current cost. An approximate CPU blur gets 1.6–3× on blur-heavy scenes. Chrome's GPU path (HyperFrames default) was 6.92 s on E vs FluxFrame w4 8.22 s. Even an approximate CPU blur would likely only bring E into the same range; that was not measured end to end, so no claim.

### Default `--workers` changed to min(4, CPU threads) (owner request 2026-12-14)
The 10 s comparison sample (`examples/compare-10s.json`, single runs) took 14.7 s with the old default `--workers 1`, against Remotion 9.6 s and HyperFrames 8.2 s. With `--workers 4` it took 4.6 s. In the M3 matrix, w4 was never slower than w1 (0.99× on C, up to 2.9× on E), and the MP4 was byte-identical. w8 was slower on light scenes, so the default is capped at 4 (and at the CPU thread count). Cost: about +80 MiB peak RSS on light scenes. `--workers 1` remains the serial reference path.

### First CI run and fixes (2026-12-14)
Repository: private GitHub repo, initial commit `585b159`. The first CI run (never run before) failed on both jobs:
- **macos-15:** text goldens differed from this Mac (macOS 27): 38–128 px per frame, max delta 12. Non-text goldens matched exactly. Cause: CoreText rasterized the glyphs. Fix (owner decision): glyphs are drawn as Skia paths (ADR 0011); 14 text goldens regenerated after visual review. Local results: 115 tests pass, acceptance passes.
- **ubuntu-24.04:** `audio_*` tests got 144384 instead of 144000 samples with FFmpeg 6.1.1. Fix (owner decision): CI uses pinned static FFmpeg 9.1 (checksum-verified); a probe job with FFmpeg 8.1.4 failed the same way (144384 samples), so the minimum is 9 and the probe was removed; the CLI warns for FFmpeg < 9 when rendering audio (verified with a fake `ffmpeg -version` of 6.1.1).
- Actions bumped to checkout@v7 / setup-node@v7 (the v4 releases ran on deprecated Node 20).
- Second CI run (49235161761): ubuntu-24.04 + FFmpeg 9.1 and macos-15 both pass the full acceptance suite. On macos-15 the text goldens from macOS 27 now match pixel-exactly.

### Not run / limitations
- Single machine, on battery, fanless. No Linux, no landscape variants, no fixture F (P2), no audio fixture (D in the PRD's numbering).
- Remotion was run only in its default GL configuration (Chrome chooses the backend; GPU use not verified) and default concurrency (4). Remotion with `--gl=swangle` (CPU) and other concurrency values were not run.
- Pipelines differ beyond the encoder settings (JPEG intermediates in the browser tools, B-frames), as disclosed in `benchmarks/competitors/README.md`.

## M4 — MVP (audio, TypeScript SDK, docs, CI, acceptance) — status: PASSED on macOS ARM64 (2026-12-14, running under the M2B.3–M4 approval). Linux not verified.

### Completed
- **Audio (P1):** `audio` assets and a top-level `audio` track list (`start`, `trimStart`, `duration`, `gainDb`, ≤ 16 tracks). FFmpeg mixes them: resample to 48 kHz stereo, trims and delays in whole samples, sum without normalization over a silent bed of exactly `round(frames·48000/fps)` samples, AAC-LC 192 kb/s. No `-shortest`. Inputs use a forced allowlisted demuxer, `file:` URLs and `-protocol_whitelist file`, and paths never enter the filter graph. ffprobe checks each asset at setup (exit 3 when it is unreadable or the trim is past its end) and checks the output afterwards (AAC, 48 kHz, 2 channels, duration within one frame). `--stats-json` gains `audio{…}`. ADR 0010.
- **TypeScript SDK** `packages/sdk` (private): typed builders plus helpers ported from `fluxframe_core::helpers`; erasable TS that Node ≥ 22.18 runs directly. Local dev dependencies only: typescript 5.9.3, @types/node 24.19.5, installed with `--ignore-scripts`. TypeScript 7.0.2 exists, but 5.9.3 was chosen deliberately (ADR 0010).
- **Schema/fixtures:** audio in `composition.v1.schema.json`; fixtures 157 (26 valid, 84 invalid, 47 semantic), including a deterministic generated `tone.wav`. Goldens: 78 (3 new for `audio-tracks`, reviewed).
- **Examples/docs:** `examples/audio_demo.{py,json}` (synthesized 120 BPM kick plus a pad, with a ring that pulses on each beat). USAGE gains §Rendering performance, §Audio and §SDK. Also SETUP, schema README rules, the SDK README, and ADR 0009/0010. The 20 `docs/showcase` PNGs were regenerated with the current renderer.
- **Acceptance/CI:** `scripts/acceptance.sh` runs generators (must reproduce the checked-in files byte for byte, via tree hash), fmt, clippy `-D warnings`, all Rust tests, the release build, SDK typecheck and tests, end-to-end renders of every example (workers 4) plus the audio demo, and checks that workers 1 and 4 give a byte-identical MP4. `.github/workflows/ci.yml` (ubuntu-24.04 + macos-15) is written but **has not run** (there is no remote; nothing was pushed). The golden test now skips loudly on platforms without a golden set (`FLUXFRAME_REQUIRE_GOLDEN=1` makes that fail).

### Gate evidence (2026-12-14, macOS 27.2.1, Apple M2, Rust 1.100.1, FFmpeg 9.0.2, Node 24.18.1)
| Check | Result |
|---|---|
| `sh scripts/acceptance.sh` | **ACCEPTANCE PASSED** (exit 0, log reviewed) |
| `cargo test --workspace` | 115 passed, 0 failed (core 39 + parity 2, encoder 6, renderer lib 8 + render 14 + vector 7 + compositing 10 + typography 4 + cache 4 + parallel 5 + golden 2, CLI 14) |
| SDK | `tsc --noEmit` strict OK; `node --test` 4/4: all 22 helper contract cases bit-exact (`Object.is`), the canonical `helpers-yoyo-stagger.json` is reproduced, local checks work, and SDK output passes `fluxframe validate` |
| Audio alignment | 44.1 kHz source with a burst at 0.5 s, start 1.0, trimStart 0.25: onset at sample 60002 (expected 60000) and offset at 64798 (expected 64800), from a manual decode at 60 fps. The test asserts both within 1/8 frame at 30 and 60 fps. Decoded length exactly 144000 samples |
| Audio length/mix | a 10 s source in a 2 s video is cut to 96000 samples, and the video stays at 60 frames; `duration` 0.5 limits correctly; −6.02 dB gives ratio 0.500 ±0.01; gaps and tail padding are silent (< 1e-3 RMS) |
| Audio demo | 8 kicks decoded at 0.0005, 0.5005, …, 3.5006 s (beats every 0.5 s); the ring peaks at frames 0/15/30… (reviewed visually) |
| Audio errors | non-audio file → exit 3 naming `$.assets.<id>`; trim past the end → exit 3 naming `$.audio[0].trimStart`; start ≥ duration → exit 2; no partial files |
| Mutation checks | trim ignored → onset 72002 (fails); gain ignored → ratio 0.9996 (fails); SDK reversed-easing change → 2/4 SDK tests fail. `delay + i*each` → `i*each + delay` is an equivalent mutant (IEEE addition commutes) |
| Schema parity / goldens | 157/157; 78/78 pixel-exact |

### Not run / deviations
- **Linux:** no Linux machine or runner was available, so build, tests and goldens on Linux are **not verified**. CI has not run (no remote repository; pushing needs approval).
- Competitor benchmarks (Remotion, HyperFrames, …) were **not run**, so no comparative claim is made (BENCHMARKS.md).
- Audio limits (documented): no fades, animated gain, looping or limiter; overlapping loud tracks can clip.

## M3 — Performance — status: PASSED (2026-12-14, running under the M2B.3–M4 approval)

### Completed
- Profiling (macOS `sample`): in effect-heavy scenes Skia's blur (`ThreeBoxApproxPass::blurSegment`) took about 88% of main-thread samples.
- **Bounded layers:** every isolation/effect/mask layer gets conservative content bounds (ADR 0009 §1).
- **Bounded parallel workers:** `--workers N` (1–64) with per-thread renderers, an in-flight window of 2×N capped at 512 MiB, ordered writes, cancellation and error propagation (§2).
- **Static raster cache** for unchanged effect subtrees (128 MiB per worker, exact signature; §3).
- Memory and timing metrics in `--stats-json`.
- Benchmark fixtures C (50 animated vector shapes), D (shaped text plus cluster stagger) and E (nested groups, masks, blur, blend) added to `benchmarks/make_fixtures.py`. F (incremental render) is P2, so N/A.
- `run_m1.sh` takes `WORKERS`, records the MP4 sha256 of each trial and fails loudly. `benchmarks/compare_workers.py` compares runs.

### Gate evidence
| Check | Result |
|---|---|
| Workers 1 vs N | `parallel` tests: workers 1/3/8 give identical pixels and frame order on all valid fixtures. CLI: identical MP4 bytes. Benchmark: every trial's MP4 sha256 is identical across workers 1/2/4/8 for all 10 scenes |
| Bounded memory | in-flight window respected under a slow sink (test). The frame-buffer bound is reported. Peak RSS is flat across workers and durations (below) |
| Cache equivalence | cache on and off identical on all valid fixtures in sequential and mixed order. Byte cap respected. Every signature input is covered by a mutation-checked test (ADR 0009) |
| Bounded-layer safety | `bounded_layers_never_cut_content` (miter spike, square cap, rotation). It fails if the stroke padding is removed |
| Pixel change from bounds | measured and accepted with review: 4 goldens changed (≤ 49 px, max delta 6); showcase frames ≤ 453 px per frame, almost all delta 1 (ADR 0009) |

### Measured — `benchmarks/results/m3-w{1,2,4,8}-20261214-12*`
Release build, one binary for all four runs, preset fast, CRF 20, 1 warm-up + 3 trials, median (min–max) wall seconds. **On battery (78% → 75%), low power mode off**, same machine as the M1/M2B.5 baselines. Peak RSS is the larger of fluxframe and its FFmpeg child (`/usr/bin/time -l`, not summed); FFmpeg/x264 at 1080x1920 accounts for most of the ~600 MiB.

| Scene (1080x1920 unless noted) | Before M3 (serial) | w1 | w2 | w4 | w8 | Best speedup vs w1 | RSS MiB w1 → w8 |
|---|---|---|---|---|---|---|---|
| A rect 60fps 5s | 1.69 (m1) | 1.60 (1.59–1.60) | 1.50 | 1.54 | 1.98 | 1.06× (w2) | 647 → 687 |
| B photo+text 60fps 5s | 2.21 (m1) | 2.17 (2.16–2.17) | 1.81 | 1.86 | 2.38 | 1.20× (w2) | 610 → 693 |
| C 50 vector shapes | – | 2.27 (2.25–2.28) | 2.18 | 2.31 | 2.90 | 1.04× (w2) | 638 → 697 |
| D shaped text | – | 1.57 (1.56–1.57) | 1.43 | 1.54 | 1.85 | 1.10× (w2) | 637 → 699 |
| E masks/blur/blend | – | 23.48 (23.47–23.50) | 12.00 | 8.15 | 7.73 | 3.04× (w8) | 610 → 613 |
| showcase brand-reveal (1920x1080) | 12.63 | 4.42 (4.42–4.43) | 2.31 | 1.91 | 1.95 | 2.32× (w4) | 605 → 680 |
| showcase kinetic-typography | 1.60 | 1.63 (1.62–1.63) | 1.11 | 1.13 | 1.18 | 1.46× (w2) | 635 → 700 |
| showcase animated-chart | 2.92 | 0.81 (0.80–0.81) | 0.68 | 0.80 | 0.86 | 1.20× (w2) | 619 → 698 |
| showcase product-ad | 27.20 | 7.87 (7.85–7.87) | 4.14 | 3.18 | 2.90 | 2.71× (w8) | 601 → 602 |
| showcase ui-card-transition | 24.34 | 2.40 (2.39–2.40) | 1.47 | 1.44 | 1.47 | 1.66× (w4) | 620 → 824 |

Full per-stage tables: `summary.md` in each run directory. Partial earlier runs (interrupted by a rebuild) are in `benchmarks/results/_superseded/` and are not used.

### Findings
- Serial wins come from bounded layers plus the cache: product ad 27.20 → 7.87 s, UI 24.34 → 2.40 s, brand 12.63 → 4.42 s, chart 2.92 → 0.81 s. Pixels are not identical to M2B.5 output (see the bounded-layer tolerance above).
- Workers help only when draw dominates: effect-heavy scenes get 1.7–3.0×. Light scenes (A–D, chart) are bound by x264 encoding, so w2 gains 4–20% and **w8 is slower than w1 (0.78–0.94×)**, because render threads compete with x264's threads on 8 cores (4P+4E).
- **Decision (superseded 2026-12-14, see below):** the default stays `--workers 1` (the reference path and best for light scenes). USAGE tells users to measure. Recommended starting point: `--workers 4` for blur/shadow-heavy scenes, `--workers 2` otherwise. An automatic choice is deferred, because there is no reliable signal before rendering.
- Brand reveal gets 0 cache hits (the glow opacity animates every frame, and opacity is part of the cache key by design).
- No competitor comparison was run, so no superiority claim is made.

## M2B.5 — Showcase — status: PASSED (2026-12-14, running under the M2B.3–M4 approval)

### Completed
- Five original scenes, each 4 s at 30 fps: brand reveal, kinetic typography, animated chart, product ad (1080x1920), UI card transition. Sources: `examples/showcase-*.json`, generated by `examples/showcase.py` (canonical JSON; the generator drops a static value when a track animates it and makes nested ids unique).
- Samples: 20 PNGs in `docs/showcase/` (4 per scene, chosen to show mid-transition states). MP4s rendered to `out/showcase/` (not checked in; reproduce with `fluxframe render`).
- docs/SHOWCASE.md lists the exact features each scene uses and the unsupported items.
- `benchmarks/run_m1.sh` takes `RUN_PREFIX` (default `m1`, behavior unchanged otherwise).

### Gate evidence (2026-12-14)
| Check | Result |
|---|---|
| validate | 5/5 valid |
| MP4 | 5/5: h264, yuv420p, bt709, exactly 120 frames, 4.000000 s (ffprobe inside the CLI and again with `-count_frames`) |
| PNG samples | 20 frames reviewed visually; fixed during review: the light sweep was outside its clip band (invisible), then hard clip edges were visible → replaced with a soft additive blurred streak |
| Decoded vs pre-encode | PSNR (RGB, one sampled frame per scene): brand 43.8 dB, kinetic 43.4, chart 42.7, UI 50.7, product ad 32.6. The fractal photo loses chroma detail in yuv420p at CRF 20 |

### Measured baseline — `benchmarks/results/m2b5-showcase-20261214-114702`
Serial CPU, workers=1, preset fast, CRF 20, release. **On battery (83%), low power mode off.** 1 warm-up + 3 trials, median (min–max). No competitor run, so there is no comparison.

| Scene | Wall s | End-to-end fps | Draw s | Readback s | Pipe write s | Peak RSS MiB | Output MB |
|---|---|---|---|---|---|---|---|
| brand-reveal | 12.63 (12.60–12.66) | 9.5 | 12.04 | 0.17 | 0.24 | 605 | 0.49 |
| kinetic-typography | 1.60 (1.59–1.61) | 75.1 | 0.95 | 0.18 | 0.29 | 635 | 0.25 |
| animated-chart | 2.92 (2.92–2.92) | 41.1 | 2.37 | 0.18 | 0.25 | 626 | 0.11 |
| product-ad | 27.20 (27.18–27.37) | 4.4 | 26.63 | 0.17 | 0.22 | 601 | 1.15 |
| ui-card-transition | 24.34 (24.30–24.35) | 4.9 | 23.80 | 0.18 | 0.24 | 623 | 0.21 |

### Findings
- Draw time dominates every effect-heavy scene (≥ 95% of wall time). Large-sigma CPU blurs (sigma 70–90 on big shapes, and a full-frame background blur) cost ~100–220 ms per frame. This is the main M3 target. Text, gradients, clips and shadows at small sigma are cheap (kinetic 8 ms/frame).

## M2B.4 — Typography — status: PASSED (2026-12-14, running under the M2B.3–M4 approval)

### Completed
- Text is shaped with Skia paragraph (`textlayout` feature of skia-safe 0.159; HarfBuzz + embedded ICU data; no new crates, Cargo.lock still 142 packages). Font collection = only the registered fonts, system fallback disabled.
- New text fields: `fallbackFamilies` (ordered, ≤ 8), `maxWidth`, `lineHeight` (px, forced strut), `align` left/center/right, `direction` auto/ltr/rtl, `\n` line breaks, `clusterAnimation` {stagger, tracks x/y/scale/rotation/opacity}.
- Missing-glyph policy: reject at setup (exit 2), naming the code points and the families tried. `validate` reports it too.
- Glyph runs are cached at setup and drawn per frame with `draw_glyphs_at`; clusters = graphemes/ligatures in visual order.
- Layer track validation is factored into `compile_tracks`, which cluster templates reuse.
- Fonts: Noto Sans, Noto Sans Arabic and Noto Sans Hebrew (OFL 1.1) with source URL and SHA-256 in `fixtures/valid/assets/README.md`.
- Schema, fixtures 145 (25 valid, 78 invalid, 42 semantic). Docs: ADR 0008, USAGE §Typography, schema README.

### Gate evidence (2026-12-14)
| Check | Result |
|---|---|
| fmt / clippy -D warnings | OK |
| `cargo test --workspace` | 97 passed, 0 failed (core 38 + parity 2, encoder 4, renderer lib 8 + render 14 + vector 7 + compositing 9 + typography 4 + golden 2, CLI 9) |
| Latin ligatures | "office" shapes to fewer than 6 glyphs/clusters in Noto Sans; golden `typography-ligatures-marks` |
| Combining marks | e+U+0301 composes to one glyph; q+U+0301 keeps 2 glyphs in 1 cluster; ậ (a+U+0323+U+0302) stacks correctly (visual review) |
| RTL | Arabic "سلام" is 4 joined clusters in visual order; in an RTL paragraph trailing digits are visually leftmost and stay LTR; golden `typography-rtl` (Arabic right-aligned, Hebrew + digits via fallback, mixed "Hi שלום!") |
| Missing glyph | renderer error names U+05E9 and the path; works once the covering family is listed; CLI `validate`/`render` exit 2 for U+05D0 in Inter |
| Multiline/box | 3 lines × `lineHeight` 30 = height 90 exactly; left < center < right within `maxWidth`; overlong word breaks between graphemes and stays inside the box |
| Cluster animation | identity template is pixel-identical to plain text; stagger reveals clusters left to right (t=0.3 shows about half of 6 clusters; fully revealed equals plain text) |
| Random access | all 25 valid fixtures (including cluster animation) render identically in reverse/permuted order |
| Mutation checks | dropping the visual-order sort fails `rtl_arabic_joins_and_orders_visually`; disabling the missing-glyph check fails 2 tests |
| Golden | 75/75 pixel-exact; 12 new typography goldens reviewed visually; `text` goldens regenerated (see findings) |
| Schema parity | 145/145 |
| Bench spot check (battery) | A 60fps-5s 1.58/1.61/1.58 s; B 30fps-5s 1.24/1.24/1.24 s (baseline 1.59 / 1.22). Unchanged within noise; no claim |

### Findings / deviations
- The `text` fixture goldens changed (up to 1799 pixels, max delta 183) because HarfBuzz applies kerning that M1's `draw_str` did not. Reviewed old vs new side by side: same glyphs, sub-pixel shifts only. Regenerated.
- Grouping glyphs by HarfBuzz cluster alone split q+U+0301 into separate clusters. The renderer now groups by grapheme start (Skia `get_glyph_info_at_utf16_offset`), so a mark never animates apart from its base.
- Noto Sans Hebrew has no ASCII digits. The fixture uses `fallbackFamilies: ["Noto Sans"]`; without it the renderer rejects the digits (the policy working as intended).
- RTL cluster order is visual (left to right), documented in USAGE and ADR 0008.
- Not supported (documented): rich text, justify, vertical text, text on path, tabs, font features/variations, hyphenation; color emoji untested. `direction: auto` uses only the first strong character.

## M2B.3 — Compositing — status: PASSED (owner approved running M2B.3–M4 without per-gate stops, 2026-12-14)

### Completed
- `blendMode` (normal/multiply/screen/add=Skia Plus) and ordered `effects` (blur, drop shadow; `effects[i].sigma` animatable) on every layer; group `clipPath` and alpha `mask` (static local paths, mask opacity).
- Normative order clip → effects → mask → opacity → blend (ADR 0007). Isolation only when needed; leaf opacity still folds into the paints.
- Offscreen budget `Limits::max_offscreen_bytes` (256 MiB/frame), charged before each layer allocation (filter layers 3×); `RenderError::OffscreenBudget` (exit 4); `--stats-json` reports `offscreen_peak_bytes`.
- Schema (effects, blendMode, clipPath, mask, `effects[i].sigma` pattern), fixtures 127 (21 valid, 68 invalid, 38 semantic). Docs: ADR 0007, USAGE, schema README.

### Gate evidence (2026-12-14)
| Check | Result |
|---|---|
| fmt / clippy -D warnings | OK |
| `cargo test --workspace` | 84 passed, 0 failed (core 37 + parity 2, encoder 4, renderer 14 + vector 7 + compositing 9 + golden 2, CLI 9) |
| Overlapping translucent shapes | each blend mode matches its closed-form formula at opacity 1 and 0.5 (±1.5/255); group blend is applied to the isolated child result (overlap pixel = multiply(normal(b over a), bg)) |
| Documented order | clip before effects (blur crosses the clip edge), mask after effects (zero pixels outside the mask, blur halo inside), mask opacity × group opacity = 0.25, opacity applied to content+shadow as one layer, list order of effects matters |
| Mutation checks | `add`→Screen fails `blend_modes_match_formulas`; moving the mask before effects fails `mask_is_applied_after_effects` |
| Offscreen budget | 2 nested layers fit exactly, the 3rd is rejected before allocation (needed 3×, budget 2×); siblings do not accumulate; blur padding and the 3× filter charge are exact in the test |
| Memory measurement | heavy 1080x1920 scene: estimated peak 136.6 MiB; peak RSS 798 MiB vs 632–647 MiB for bench A (Δ≈150–165 MiB, same order; includes allocator and FFmpeg variance). Skia resource cache measured at 0 bytes. |
| Golden | 63/63 pixel-exact (the 51 previous unchanged after refactoring group opacity onto the new layer path); the 12 new goldens were reviewed visually |
| Schema parity | 127/127 |

### Findings / deviations
- The first budget estimate counted only layers (58.6 MiB) while RSS grew by about 150 MiB. Filter evaluation needs extra surfaces, so filter layers are now charged 3×. The estimate remains an accounting bound, not an allocator measurement.
- CPU blur at large sigma is slow (heavy scene 2.8 fps). Recorded for M3.
- Bench A: 1.56–1.59 s wall (unchanged).

## M2B.2 — Animation — status: PASSED, then approved together with M2B.3–M4 (2026-12-14)

### Completed
- Easings `cubicBezier` (64-step fixed bisection) and `spring` (analytic under/critical/overdamped, absolute segment time, end-normalized, rejects end response < 1e-6), as objects next to the existing names. Custom serde visitor for string|object.
- Clamp policy at sampling: opacity [0,1]; scale/scaleX/scaleY ≥ 0; cornerRadius and strokeWidth ≥ 0; x/y/rotation unclamped.
- New properties `scaleX`/`scaleY` (static and animatable, multiplied with `scale`).
- Timing-helper contract: `fluxframe_core::helpers` (at, reverse, sequence, repeat/yoyo, stagger, parallel; typed errors with stable codes; bounded expansion) plus 22 hand-written cases in `fixtures/helpers/cases.json`. Spring reversal is rejected (`spring_not_reversible`).
- Nested groups: already delivered in M2. No changes; covered by the existing random-access and golden tests.
- Schema: easing `oneOf` (name | cubicBezier | spring), scaleX/scaleY. Fixtures: 106 (17 valid, 56 invalid, 33 semantic). Docs: ADR 0006, docs/timing-helpers.md, USAGE, schema README.
- No new dependencies (Cargo.lock still 142 packages).

### Gate evidence (2026-12-14)
| Check | Result |
|---|---|
| `cargo fmt --all --check` | OK |
| `cargo clippy --workspace --all-targets -- -D warnings` | OK |
| `cargo test --workspace` | 75 passed, 0 failed (core 37 + schema parity 2, encoder 4, renderer 14 + vector 7 + golden 2, CLI 9) |
| Endpoint tests | every easing returns exactly 0 at u ≤ 0 and exactly 1 at u ≥ 1 (named, Bézier, spring); CSS `ease` at x=0.5 = 0.802403387 (±1e-9); linear control points reproduce identity (±1e-12) |
| Spring damping cases | underdamped overshoots, and its first peak equals the analytic `1 + e^{-ζπ/√(1-ζ²)}` (normalized, ±1e-12); critical equals `1 - e^{-ω₀t}(1+ω₀t)` (±1e-15); critical and overdamped are monotonic in [0,1]; near-critical is continuous (±1e-6); strongly overdamped over 300 s is finite; absolute time, not stretched |
| Reversal | reversed easings equal `1 - f(1-u)` (±1e-9) for all named and two Bézier easings; reversed track samples mirror the original (±1e-9) |
| Helper contract | 22/22 cases bit-exact. Mutation check: 3 altered expectations → 3 failures. `valid/helpers-yoyo-stagger.json` is proven identical to `stagger(repeat(yoyo))` output. |
| Schema parity | 106/106. Mutation check: 2 flipped expectations → 2 failures. |
| Random-order sampling | `every_valid_fixture_supports_random_access` (reverse and permuted order = sequential pixels) passes for all 17 valid fixtures, including easing-curves, scale-axes-clamp and helpers-yoyo-stagger |
| Invalid/duplicate tracks | existing duplicate-tracks, keyframes-not-increasing and static-and-track fixtures still rejected; new: bezier x out of range, spring mass 0, unknown easing type, missing control point, extra spring field, negative scaleX, scaleY value out of range, spring segment too short, static scaleX + track |
| Golden | 51/51 pixel-exact (the 42 previous goldens unchanged, plus 9 new). The new goldens were reviewed visually, and the frame-15 positions match a manual closed-form calculation (spring under/critical/over ≈ 0.78/0.96/0.76, easeInOutCubic x=104 px); scaleY bezier overshoot below 0 is clamped, so the layer is invisible at frame 29 |

### Performance spot check (not a full benchmark)
Bench A, 3 runs on battery: 1.96 / 1.57 / 1.57 s wall (the first run was probably cold). Within the earlier range. No conclusion is drawn.

### Not run / deviations
- No SDK yet (M4): the helpers exist as the Rust reference plus the contract file only.
- Spring initial velocity is not supported (MVP: v₀ = 0). Color, path and gradient interpolation remain later features.
- Goldens exist for macos-aarch64 only (as before).

## M2B.1 — Vector — status: PASSED, approved by owner 2026-12-14 (M2B.2 started)

### Completed
- New layers: `ellipse`, `path` (SVG path data M/L/H/V/C/Q/Z, absolute/relative, `fillRule` nonzero/evenodd), `svg` (restricted static SVG asset with fit contain/cover/stretch, clipped to the box). `rect` gains `cornerRadius` (animatable, clamped).
- Paint: `color` (solid shorthand) or `fill` (solid/linear/radial, 2–64 stops, unpremultiplied sRGB, clamp). `stroke` (color, width, cap, join, miterLimit). Animatable `strokeWidth`. Fill+stroke with opacity < 1 is composited as one isolated layer.
- Restricted SVG parser in `fluxframe-core` (`svg.rs`, roxmltree, DTD disabled, strict allowlist, limits 4 MiB / 10k elements / depth 32 / 10k commands). Invalid SVG → asset error (exit 3) at `$.assets.<id>.src` with line and column. Shared path-data parser (`path_data.rs`).
- Renderer: `vector.rs` (Skia `PathBuilder`, `draw_rect`/`draw_rrect`/`draw_oval` for primitives, non-deprecated `gradient::shaders` API with explicit `Interpolation`). SVG documents are converted to Skia paths once at setup. Path bounds are computed once (used for the `center` anchor).
- Schema and fixtures: schema extended (`ellipse`, `path`, `svg`, `fill`, `stroke`, `shape` rules, svg asset). Fixtures: 94 (14 valid, 49 invalid, 31 semantic, including 8 invalid SVG files). The `unknown-layer-type` fixture now uses `star`, because `ellipse` became valid.
- `validate` reports the SVG asset count. Docs: ADR 0005, docs/USAGE.md, packages/schema/README.md.
- New runtime dependency: `roxmltree` 0.21.3 (MIT OR Apache-2.0; its only dependency, memchr, was already present). Cargo.lock 141 → 142 packages.

### Gate evidence (2026-12-14)
| Check | Result |
|---|---|
| `cargo fmt --all --check` | OK |
| `cargo clippy --workspace --all-targets -- -D warnings` | OK |
| `cargo test --workspace` | 68 passed, 0 failed (core 30 + schema parity 2, encoder 4, renderer 14 + vector 7 + golden 2, CLI 9) |
| Schema parity | all 94 fixtures match the manifest (schema and Rust kind and path). Mutation check: 2 flipped expectations on new fixtures (`svg-script` kind, `vector-gradients` schema) → exactly 2 failures. |
| Golden | 42/42 pixel-exact: the 27 M2 goldens are unchanged, plus 15 new ones (vector-shapes, vector-fill-rules, vector-gradients, vector-transforms, svg-asset × first/middle/last). The new goldens were reviewed visually before acceptance. Fill rules: evenodd holes, and the reversed relative subpath leaves a hole under nonzero. Gradients: black→white, hard stop, alpha ramp, radial clamp. Transforms: rotation about the bounds center, cornerRadius 0→30, strokeWidth 0→8 with no stroke at frame 0. SVG: contain, cover with clip, stretch, rotated with opacity. |
| Invalid SVG fixtures | script, no viewBox, malformed XML, external `<image>`, `style`, arc, `defs`/gradient, DTD/entity: all exit 3 with path `$.assets.v.src` |
| Vector pixel tests (`crates/renderer/tests/vector.rs`) | ellipse/corner clamp, nonzero vs evenodd, linear midpoint 126–130 (unpremul sRGB) and monotonic, hard stop, radial clamp, centered stroke, width 0 = no hairline, strokeWidth animation, isolated fill+stroke opacity, path center anchor, SVG contain/cover |
| Random access | `every_valid_fixture_supports_random_access` covers the 5 new fixtures |
| End-to-end | `fluxframe render packages/schema/fixtures/valid/vector-transforms.json` → 30 frames H.264 160x120, verified by the encoder's ffprobe check, exit 0 |

### Performance spot check (not a full benchmark)
Bench A 1080x1920 60fps 5s, release build, 3 runs on battery: wall 1.76 / 1.65 / 1.63 s (M2: 1.69 s median). Rect drawing is unchanged (`draw_rect`). No conclusion is drawn about vector cost. The M1/M2 benchmark fixtures contain no vector layers.

### Not run / deviations
- Goldens exist only for macos-aarch64 (as in M2). Gradient and anti-aliasing output may differ on Linux, and that tolerance policy is still open (M4).
- Not covered: dashes, gradient strokes, bounds-relative gradient units, SVG gradients, `use`, CSS, text, arcs (A) and smooth curves (S/T). All are rejected explicitly, not ignored.
- SVG and shape isolation layers are device-sized and unbudgeted (same as group opacity; bounding is M2B.3).
- No vector benchmark yet. BENCHMARKS.md matched comparisons for vector scenes are not run.

### Next (M2B.2 Animation, needs approval)
Per MOTION_GRAPHICS.md: cubic Bézier easing, analytic spring, nested groups and the timing-helpers contract. Gate: endpoint tests, spring damping cases, random-order frame sampling equal to sequential pixels, invalid/duplicate tracks rejected.

## M2 — schema/timeline — status: PASSED, approved by owner 2026-12-14 (M2B.1 started)

### Completed
- `group` layers (children, inherited transform, visibility intersected with ancestors, isolated group opacity via `saveLayerAlphaf`) and `rotation` (static/animated, clockwise degrees) on all layers. Limits: depth ≤ 32, ≤ 1000 nodes in total, ≤ 100k keyframes in total, counted across nesting.
- Integral floats accepted for integer fields (`1.0` = `1`), matching JSON Schema semantics.
- JSON Schema draft 2020-12: `packages/schema/composition.v1.schema.json`. Schema-only gaps are documented in `packages/schema/README.md`.
- Fixture suite (57 fixtures; generated by `packages/schema/fixtures/generate.py`, manifest with expectations): 9 valid, 35 invalid (both reject, expected Rust kind and JSON path), 13 semantic (schema accepts, Rust rejects).
- Golden snapshots: 27 PNGs (9 valid fixtures × first/middle/last frame) in `packages/schema/fixtures/golden/macos-aarch64/`, compared pixel-exactly.
- `validate` now reports the total node count. ADR 0004, `packages/schema/README.md`, updated docs/USAGE.md.
- Dev-dependency `jsonschema` 0.66 (MIT, default features off). Cargo.lock: 141 packages (98 before; the increase is the dev-dependency tree only). Runtime dependencies of `fluxframe` are unchanged.

### Gate evidence (2026-12-14)
| Check | Result |
|---|---|
| `cargo fmt --all --check` | OK |
| `cargo clippy --workspace --all-targets -- -D warnings` | OK |
| `cargo test --workspace` | 54 passed, 0 failed (core 23 + schema parity 2, encoder 4, renderer 14 + golden 2, CLI 9) |
| Schema parity | all 57 fixtures match the manifest for both the schema and Rust. Mutation check: flipping 2 expectations produced exactly 2 reported failures. |
| Golden | 27/27 frames pixel-exact. The initial goldens were reviewed visually against the composition semantics before acceptance (easing positions at t=0.5, `[start,end)` one-frame visibility, group pivot rotation, isolated group opacity versus a per-child reference). |
| Random access | every valid fixture renders identically in reverse and permuted order versus sequential |
| Group pixel tests | isolated opacity (overlap == non-overlap), transform composition, clockwise rotation about the anchor and about the group origin |

### Performance spot check (not a full benchmark) — `benchmarks/results/m1-20261214-095046`
Same script, machine and conditions as the M1 baseline (on battery). Medians of 3 trials:
| Fixture | M1 wall s | M2 wall s | M1 draw s | M2 draw s |
|---|---|---|---|---|
| A 1080x1920 60fps 5s | 1.59 | 1.69 | 0.16 | 0.15 |
| B 1080x1920 60fps 5s | 2.14 | 2.21 | 0.86 | 0.89 |
Draw time is essentially unchanged. The wall-time difference comes mostly from pipe-write time, i.e. FFmpeg backpressure. Session-to-session variance has not been measured, so no conclusion is drawn.

### Not run / deviations
- Goldens exist only for macos-aarch64. Linux will report "missing golden" until goldens are generated and reviewed there (M4). The cross-platform tolerance policy is still open.
- Group offscreen layers are device-sized and unbudgeted (bounding is M2B.3).
- Groups have no `anchor` (no intrinsic bounds). This is a deliberate choice, documented in ADR 0004.
- Benchmarks still run on battery. The run directory keeps the `m1-` prefix because it is the same serial script.

### Next (M2B.1 Vector, needs approval)
Ellipse, rounded rect (`cornerRadius`), restricted SVG path data (M/L/H/V/C/Q/Z, nonzero/evenodd), explicit strokes (width/cap/join/miter), linear/radial gradient fills (`fill` exclusive with `color`), restricted static SVG asset. Gate: golden frames for fill rules, transforms and gradients, plus invalid-SVG fixtures.

## M1 — serial POC — status: PASSED, approved by owner 2026-12-14

### Completed
- Workspace crates: `fluxframe-core` (schema v1 P0 subset, validation with JSON paths, timeline, safe asset paths; no Skia/FFmpeg), `fluxframe-renderer` (Skia CPU raster), `fluxframe-encoder` (FFmpeg stdin pipe, ffprobe validation), `fluxframe-cli` (binary `fluxframe`). Cargo.lock: 98 packages. New deps: serde, serde_json, serde_path_to_error, clap, ctrlc (all MIT/Apache-2.0).
- Nodes: rect, image (PNG/JPEG; contain/cover/stretch), single-line text (registered font, no fallback, missing glyph rejected). Animatable x/y/scale/opacity with 4 easings; visibility `[start,end)`; anchors top-left/center.
- CLI `validate`, `frame`, `render` with `--workers 1` only, `--preset`, `--crf`, `--stats-json`, `--force`, `--ffmpeg-path`, `--ffprobe-path`; exit codes 0/1/2/3/4/5/130; atomic publish; SIGINT cleanup.
- Assets: Inter Regular/Bold v4.1 (OFL) bundled; test images generated locally with FFmpeg (examples/assets/README.md).
- Docs: ADR 0002 (composition semantics), ADR 0003 (encoding/outputs), docs/USAGE.md, updated docs/SETUP.md. Benchmarks: benchmarks/make_fixtures.py, run_m1.sh, summarize.py.

### Commands and results (2026-12-14, macOS 27.2.1, Apple M2)
| Command | Result |
|---|---|
| `cargo fmt --all --check` | OK |
| `cargo clippy --workspace --all-targets -- -D warnings` | OK |
| `cargo test --workspace` | 43 passed, 0 failed (core 19, encoder 4, renderer 11, CLI integration 9) |
| `fluxframe render examples/m1_integration.json -o out/m1.mp4` | exit 0; ffprobe: h264, 320x240, yuv420p, 60 packets, duration 2.000000, bt709/bt709/bt709/tv |
| PNG frames 0/30/59 and 1080x1920 frame 299 | inspected visually; match the composition timing |

Gate tests (PRD §9) in `crates/cli/tests/cli.rs`: 2 s 320x240 30 fps fixture → 60 frames H.264 at the correct size, duration within one frame. Each of these exits nonzero and leaves no file or partial behind: invalid JSON (2), missing image (3), path traversal (3), odd dimensions (2), unsupported workers (2), missing FFmpeg (5), fake FFmpeg that exits 1 (5, stderr surfaced), existing output without `--force` (1, file untouched), SIGINT during a long render (130). Decoded MP4 color within ±3 of the rendered sRGB color. `frame` PNG is byte-identical across runs.
Renderer tests: exact pixels and edges, anchor/scale, alpha compositing, animation/visibility boundaries, image fit modes (PNG and JPEG), text bounds, missing glyph rejection, asset decode/budget errors, random-order rendering of 60 frames equal to sequential, lossless PNG round trip.

### Issues found and fixed during M1
- FFmpeg 9.0.2 dropped `color_primaries`/`color_transfer` (reported `unknown`) despite the output flags → added `setparams` to the filter graph. ffprobe verification now requires the BT.709 tags.
- A missing image produced exit 2 instead of 3 (a follow-on "unknown asset" error was counted as invalid input) → unresolved declared assets no longer produce a second issue. Covered by tests.

### Raw baseline benchmark — `benchmarks/results/m1-20261214-091325`
Serial CPU, workers=1, x264 preset fast, CRF 20, release build. **Conditions: on battery power (96%, discharging), low power mode off, no thermal warnings recorded.** Raw per-trial stats JSON, `/usr/bin/time -l` logs and env.txt are in the run directory. No competitor was run, so there is **no comparison and no performance claim**. Fixtures C–G are not implemented yet.

Median (min–max) of 3 measured trials after 1 warm-up. Times in seconds unless noted.
Peak RSS is from `/usr/bin/time -l` (max of fluxframe and its waited-for FFmpeg child, not summed).

| Fixture | Frames | Wall s | End-to-end fps | Draw s | Readback s | Pipe write s | Encoder finish s | Render-only fps | CPU s (user+sys) | Peak RSS MiB | Output MB | Warm-up wall s |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| bench-a-1080x1920-30fps-5s | 150 | 0.86 (0.85–0.87) | 174.7 (173.1–176.7) | 0.07 (0.05–0.07) | 0.25 (0.24–0.25) | 0.41 (0.40–0.42) | 0.09 (0.09–0.10) | 470 (461–510) | 4.1 (4.1–4.1) | 612 (612–626) | 0.06 | 0.85 |
| bench-a-1080x1920-60fps-30s | 1800 | 8.51 (8.50–8.53) | 211.5 (210.9–211.8) | 0.78 (0.72–0.83) | 2.94 (2.93–2.97) | 4.68 (4.64–4.73) | 0.07 (0.07–0.07) | 481 (479–492) | 42.1 (41.7–42.4) | 726 (726–726) | 0.28 | 8.49 |
| bench-a-1080x1920-60fps-5s | 300 | 1.59 (1.57–1.59) | 188.7 (188.2–190.7) | 0.16 (0.11–0.16) | 0.50 (0.49–0.51) | 0.80 (0.79–0.84) | 0.09 (0.09–0.09) | 456 (447–501) | 7.8 (7.8–8.0) | 649 (647–663) | 0.08 | 1.60 |
| bench-a-1920x1080-60fps-5s | 300 | 1.58 (1.57–1.62) | 189.9 (185.4–191.0) | 0.12 (0.12–0.15) | 0.50 (0.49–0.50) | 0.83 (0.81–0.85) | 0.09 (0.09–0.09) | 481 (469–489) | 8.0 (7.8–8.1) | 633 (625–663) | 0.08 | 1.58 |
| bench-b-1080x1920-30fps-5s | 150 | 1.22 (1.22–1.22) | 122.8 (122.5–123.2) | 0.44 (0.43–0.45) | 0.23 (0.23–0.23) | 0.40 (0.39–0.40) | 0.10 (0.10–0.10) | 223 (220–226) | 5.8 (5.8–5.9) | 625 (623–630) | 1.21 | 1.22 |
| bench-b-1080x1920-60fps-30s | 1800 | 11.81 (11.79–11.90) | 152.4 (151.2–152.7) | 5.16 (5.15–5.23) | 2.82 (2.81–2.85) | 3.69 (3.69–3.69) | 0.08 (0.07–0.08) | 225 (223–226) | 47.6 (47.5–47.9) | 613 (611–615) | 4.40 | 11.76 |
| bench-b-1080x1920-60fps-5s | 300 | 2.14 (2.14–2.15) | 140.4 (139.8–140.5) | 0.86 (0.86–0.87) | 0.47 (0.46–0.47) | 0.68 (0.68–0.69) | 0.08 (0.08–0.08) | 226 (225–228) | 9.7 (9.7–9.7) | 617 (610–618) | 1.50 | 2.15 |
| bench-b-1920x1080-60fps-5s | 300 | 2.15 (2.13–2.16) | 139.8 (139.0–140.6) | 0.87 (0.86–0.87) | 0.47 (0.46–0.47) | 0.68 (0.68–0.68) | 0.08 (0.08–0.09) | 225 (224–227) | 9.6 (9.6–9.7) | 609 (609–611) | 1.50 | 2.14 |

All outputs validated by ffprobe inside the CLI (H.264, dimensions, exact frame count, duration within one frame, BT.709 tags).

Observations (baseline only, not optimized):
- Wall time ≈ draw + readback + pipe write. This is a serial loop: x264 encodes concurrently inside FFmpeg, and the pipe write time is backpressure from the encoder.
- Fixture A: readback (about 0.5 s per 300 frames at 1080x1920) costs more than drawing. Fixture B: drawing the image and text dominates (render-only about 225 fps).
- Peak RSS of about 610–730 MiB is the max of fluxframe and FFmpeg/x264 individually. The split between them was not measured.
- 30 s 1080x1920@60: 8.5 s (A) and 11.8 s (B) on these simple fixtures. This is not evidence for the PRD stretch target on realistic scenes.

### Not run / deviations
- Linux not verified. Benchmarks were not run on AC power, and the "cold start" column is the first (warm-up) run, not a true cold cache.
- `tracing` deferred (ADR 0003). JSON Schema file and schema parity are M2 scope.
- Text has no shaping, kerning or ligatures (P0). Rotation is not supported. Fixtures live in `examples/` because assets must resolve inside the composition directory.
- No git repository and no license (both still pending the owner's decision).

### Next (M2, needs approval)
Versioned JSON Schema in `packages/schema` with Rust/Schema parity fixtures, groups (transform/opacity inheritance with isolated group opacity), golden PNG snapshot suite (first/middle/last frame), broader keyframe validation fixtures.

## M0 — setup & Skia CPU proof of concept — status: PASSED, approved by owner 2026-12-14

### Environment (inspected 2026-12-14)
| Item | Result |
|---|---|
| Machine | Apple M2, 16 GiB RAM, arm64 |
| OS | macOS 27.2.1 (build 26B131), Darwin 27.2.0 |
| Rust | rustc 1.100.1, cargo 1.100.1 (Homebrew; no rustup) |
| C toolchain | Apple clang 21.0.0, CLT at /Library/Developer/CommandLineTools |
| FFmpeg / ffprobe | 9.0.2 (/opt/homebrew/bin), encoders: libx264, libx264rgb, h264_videotoolbox |
| ninja | not installed (not needed: prebuilt Skia) |
| Disk | 18 GiB free (92% used) — monitor; `target/` grows with Skia |
| Repository | not a git repository; only PRD.md, MOTION_GRAPHICS.md and BENCHMARKS.md existed. Nothing overwritten. |

### Completed
- Cargo workspace (`Cargo.toml`, `Cargo.lock` with 74 packages), crates `fluxframe-core` (Skia-free) and `fluxframe-renderer` (skia-safe =0.159.0).
- `fluxframe_core::{FrameSize, Rgba8}` with PRD dimension limits.
- `fluxframe_renderer::render_rect_scene` → `RgbaFrame` (RGBA8888, unpremultiplied, sRGB, stride width*4) and `RgbaFrame::encode_png`.
- Example `m0_rect_png`: 320x240, background #101010, rect #7C3AED at (80,60,160,120); refuses to overwrite.
- ADR 0001, docs/SETUP.md.

### Commands and results (2026-12-14)
| Command | Result |
|---|---|
| `cargo build --workspace --all-targets` | OK, 11.45 s cold (incl. prebuilt Skia download `3efd44b091e3bab76a56-aarch64-apple-darwin-jpegd-jpege-pdf`; libskia.a 7.6 MB arm64) |
| `cargo build --release --workspace --all-targets` | OK, 9.4 s |
| `cargo fmt --all --check` | OK |
| `cargo clippy --workspace --all-targets -- -D warnings` | OK, 0 warnings |
| `cargo test --workspace` | 6 passed, 0 failed (core 2, renderer integration 4) |
| `cargo run -p fluxframe-renderer --example m0_rect_png` | exit 0, wrote out/m0_rect.png (926 bytes, sha256 `fcd69c98…19e2e`) |
| same command again | exit 1, `File exists` (no overwrite) |
| `ffprobe` on PNG | codec png, 320x240, rgba |
| `ffmpeg -i out/m0_rect.png -f rawvideo -pix_fmt rgba -` | 307200 bytes; exactly 19200 px (124,58,237,255) and 57600 px (16,16,16,255); edges at (79,60)/(240,180) background, (80,60)/(239,179) rect |

Tests cover: tight RGBA layout; exact pixels incl. pixel-aligned edges; determinism (frame and PNG bytes identical across renders); lossless PNG round trip via Skia decode. Timings above are build times only — **no rendering benchmarks exist yet**.

### Not run / deviations
- Linux build not verified (no Linux machine in this session); prerequisites documented from rust-skia docs only.
- `crates/encoder`, `crates/cli`, `packages/`, `examples/`, `benchmarks/` deliberately not created yet (M1).
- No git repository initialised (not requested). No license set (pending owner approval).
- Test code uses `expect` (test-only); production paths return typed errors.

Note (M1): the M0 example `m0_rect_png` and `render_rect_scene` API were replaced by the scene renderer; the M0 rectangle check lives on as test `m0_rect_exact_pixels`.
