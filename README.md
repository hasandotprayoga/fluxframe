# FluxFrame

**A browserless motion-graphics renderer in Rust: declarative JSON in, deterministic video out — no Chrome, no DOM, no JavaScript runtime.**

<p align="center">
  <img src="docs/showcase/brand-reveal.f070.png" width="49%" alt="Brand reveal scene rendered by FluxFrame">
  <img src="docs/showcase/ui-card-transition.f080.png" width="49%" alt="UI card transition scene rendered by FluxFrame">
  <img src="docs/showcase/kinetic-typography.f108.png" width="49%" alt="Kinetic typography scene rendered by FluxFrame">
  <img src="docs/showcase/animated-chart.f119.png" width="49%" alt="Animated chart scene rendered by FluxFrame">
</p>
<p align="center"><sub>Frames from the five showcase compositions in <code>examples/</code>, rendered by FluxFrame's Skia CPU backend.</sub></p>

FluxFrame takes a versioned, strictly validated JSON scene graph (layers, keyframes, effects, text, 3D layers and a camera) and renders it frame by frame with Skia on the CPU, piping raw RGBA to FFmpeg. Every frame is evaluated independently from its index, so output is reproducible and can be rendered in parallel without changing a single byte of the MP4.

It is built for **programmatic video**: templates rendered in batches, data-driven explainers, social clips, and compositions written by scripts or AI agents that should produce *validated data* rather than executable code.

## What it is / what it isn't

| It is | It isn't |
|---|---|
| A CLI + Rust workspace that renders JSON compositions to MP4 / MOV / WebM / PNG | A browser, HTML/CSS renderer, or a Remotion/HyperFrames drop-in |
| Deterministic: same build, fonts and assets give the same pixels; pixel-exact golden tests per platform | An NLE or After Effects clone (no compatibility claims with CSS, GSAP or AE) |
| 2D motion graphics plus 2.5D layers, a camera and simple CPU-rendered solids | A general 3D engine (no glTF import, textures on meshes, physics or GPU requirement) |
| Local-first: assets must be local files inside the project; no network fetches, no scripts | A hosted service. There is no SaaS, account or cloud component |

## Features

Everything below is implemented and covered by tests or fixtures in this repository. Full reference: [`docs/USAGE.md`](docs/USAGE.md); design decisions: [`docs/adr/`](docs/adr/) (24 ADRs).

**Scene model**
- Versioned composition schema (`version: 1`) with a JSON Schema ([`packages/schema/composition.v1.schema.json`](packages/schema/composition.v1.schema.json)) and a Rust validator that agree on 288 valid / invalid / semantic fixtures. Errors carry the JSON path.
- Layers: `rect`, `ellipse`, `path` (full SVG path data), `image`, `svg` (restricted, static subset), `text`, `group`, `video`, `particles`, `mesh`, and `use` (symbol instances with overrides).
- Fills: solid, linear and (elliptical) radial gradients, pattern fills from image/SVG tiles. Strokes with caps, joins, dashes and animated trim (draw-on, spinners).
- Groups with isolated group opacity, `clipPath`, alpha `mask`, blend modes (`normal`, `multiply`, `screen`, `add`) and ordered effects (`blur`, `shadow`).

**Animation**
- Keyframes on transform, opacity, colors (fills, strokes, gradient stops, text runs), corner radius, stroke width, trim, dash offset, effect sigma and pattern offset.
- Easings: built-in curves, `cubicBezier`, and analytic `spring` (no stateful simulation, so any frame can be rendered first).
- Motion paths with auto-orient, seeded deterministic particles (up to 10,000 per layer), per-layer motion blur, and `rotationY` with perspective.
- Timing helpers (stagger, sequence, repeat/yoyo, reverse, parallel) in the TypeScript SDK that compile to plain keyframes.

**Typography**
- Skia paragraph shaping (HarfBuzz + ICU): ligatures, combining marks, Arabic joining, bidi/RTL, multiline wrapping, alignment, letter spacing, italic.
- Per-cluster text animation (`clusterAnimation`) on shaped grapheme clusters, rich text `runs` (karaoke-style captions), color emoji fonts.
- Explicit font registry and fallback list — never a silent system font. `fluxframe measure` returns layout metrics with exactly the shaping the renderer draws.

**3D**
- `threeD` layers placed in world space and seen through an animatable camera (position, target, FOV, roll), `preserve3d` groups, back-face culling, near-plane clipping, depth ordering.
- `mesh` solids: box, sphere, cylinder, plane, and extrusions of SVG paths or text, with roughness/emissive materials, ambient/directional/point lights and shadow maps; CPU rasterized with a depth buffer and 2×2 supersampling.

**Media and output**
- Video layers (MP4/MOV/MKV/WebM/AVI via FFmpeg; deterministic forward decode shared across workers).
- Audio: up to 64 tracks with start/trim/duration/gain/fades, mixed sample-exactly to the video length; optional EBU R128 loudness normalization with a true-peak ceiling.
- Output: H.264 MP4 (AAC), ProRes 4444 MOV with alpha (PCM), VP9 WebM with alpha (Opus), single-frame PNG (RGBA when the background is transparent), contact sheets. BT.709 tagged and verified with ffprobe after every render.

**Engine and tooling**
- Bounded parallel rendering (`--workers N`) with ordered writes and a memory-capped in-flight window; output is byte-identical to `--workers 1`.
- Raster cache for static effect subtrees (including a plane-space cache for projected 3D layers), offscreen memory budget, `--stats-json` timing/memory report.
- `fluxframe preview`: local (127.0.0.1) scrub/play page that live-reloads when the JSON or any asset changes.
- Security posture: asset paths canonicalized and confined to the project directory (symlink escapes rejected), no remote URLs, FFmpeg invoked without a shell with forced demuxers and `file:`-only protocol.

## Architecture

```
JSON / TypeScript SDK / scripts / AI agents
        │
        ▼
fluxframe-core ──── parse, validate, compile scene, sample timeline at frame i
        │             (no Skia, no FFmpeg: pure data + math)
        ▼
fluxframe-renderer ─ Skia CPU raster, text shaping, compositing, 3D, caches,
        │             bounded parallel worker pool
        ▼
fluxframe-encoder ── FFmpeg child process (rawvideo RGBA on stdin), audio mix,
        │             loudness, ffprobe output validation, atomic rename
        ▼
   MP4 / MOV / WebM / PNG
```

| Path | Crate / package | Responsibility |
|---|---|---|
| [`crates/core`](crates/core) | `fluxframe-core` | Composition schema, validation with JSON-path errors, limits, timeline and easing, motion paths, particles, mesh generation, restricted SVG parser. Independent of the renderer and encoder. |
| [`crates/renderer`](crates/renderer) | `fluxframe-renderer` | Skia CPU raster backend: vectors, text, images, video frames, compositing and effects, 3D projection and mesh rasterizer, raster cache, parallel rendering. |
| [`crates/encoder`](crates/encoder) | `fluxframe-encoder` | FFmpeg/ffprobe process management, codecs, audio mixing and loudness, output verification. |
| [`crates/cli`](crates/cli) | `fluxframe-cli` | The `fluxframe` binary: `validate`, `frame`, `render`, `measure`, `sheet`, `preview`. |
| [`packages/schema`](packages/schema) | — | JSON Schema, fixture suite and per-platform golden PNGs. |
| [`packages/sdk`](packages/sdk) | `@fluxframe/sdk` | TypeScript builders and timing helpers that emit canonical JSON (no rendering). |
| [`benchmarks`](benchmarks) | — | Harness, fixtures, matched competitor scenes and raw results. |

## Quick start

Requirements: Rust ≥ 1.87, a C/C++ toolchain (Xcode CLT on macOS; `clang pkg-config libfontconfig1-dev libfreetype-dev` on Debian/Ubuntu), and FFmpeg + ffprobe with `libx264` on `PATH` (FFmpeg ≥ 9 if you render audio). The first build downloads prebuilt Skia binaries. Details: [`docs/SETUP.md`](docs/SETUP.md).

```sh
git clone https://github.com/hasandotprayoga/fluxframe.git
cd fluxframe
cargo build --release -p fluxframe-cli          # binary: target/release/fluxframe

# Check a composition (schema, assets, fonts)
target/release/fluxframe validate examples/showcase-brand-reveal.json

# Render one frame to PNG
target/release/fluxframe frame examples/showcase-brand-reveal.json --frame 70 -o out/brand-reveal-70.png

# Render the full 4 s 1920x1080 clip to H.264
target/release/fluxframe render examples/showcase-brand-reveal.json -o out/brand-reveal.mp4

# Scrub it in the browser with live reload (local only)
target/release/fluxframe preview examples/showcase-brand-reveal.json
```

### Prebuilt binaries

Tagged releases attach `fluxframe` for Linux x86_64 (glibc ≥ 2.35) and macOS arm64 to [GitHub Releases](https://github.com/hasandotprayoga/fluxframe/releases). On Linux the binary needs `libfontconfig1` and `libfreetype6` at runtime. FFmpeg is not bundled, so install it separately.

```sh
v=v0.1.0   # pick a release tag
curl -fsSLO "https://github.com/hasandotprayoga/fluxframe/releases/download/$v/fluxframe-$v-x86_64-unknown-linux-gnu.tar.gz"
tar -xzf "fluxframe-$v-x86_64-unknown-linux-gnu.tar.gz"
"./fluxframe-$v-x86_64-unknown-linux-gnu/fluxframe" --help
```

On an Apple M2 the `render` above writes 120 frames in about 1.6 s. Other examples worth trying: `examples/product_ad_portrait.json`, `examples/p2-showcase.json`, `examples/cinematic_3d.json` (14 s 3D film with synthesized score) and `examples/brand-film.json` (20 s 1080p60). The Python generators next to them (`python3 -I examples/<name>.py`) regenerate the JSON and their synthesized audio.

A minimal composition (save it in `examples/` so the font path resolves, then `validate`/`render` it like above):

```json
{
  "version": 1, "width": 1080, "height": 1920, "fps": 30, "duration": 3,
  "background": "#0F172A",
  "assets": { "inter": { "type": "font", "src": "assets/fonts/Inter-Regular.ttf", "family": "Inter" } },
  "layers": [
    { "id": "title", "type": "text", "text": "Hello, FluxFrame", "fontFamily": "Inter", "fontSize": 96,
      "color": "#FFFFFF", "x": 540, "y": 960, "anchor": "center",
      "animations": [{ "property": "opacity", "keyframes": [
        { "time": 0, "value": 0, "easing": "easeOutCubic" }, { "time": 1, "value": 1 } ] }] }
  ]
}
```

Run the test suite (CLI integration tests need FFmpeg/ffprobe) or the full acceptance gate used by CI:

```sh
cargo test --workspace
sh scripts/acceptance.sh     # fmt, clippy -D warnings, tests, goldens, SDK, end-to-end renders
```

## Benchmarks

FluxFrame was measured against **Remotion 4.0.549** and **HyperFrames 0.10.43** with scenes generated from the same JSON and matched encoding (x264 `faster`, CRF 20, yuv420p, BT.709, 1080x1920 @ 60 fps). 1 warm-up + 3 interleaved trials, median wall time over the whole process tree; every output was checked for frame count, duration and dimensions. Methodology: [`BENCHMARKS.md`](BENCHMARKS.md). Raw logs and per-trial data: [`benchmarks/results/competitors-20261214-124711/summary.md`](benchmarks/results/competitors-20261214-124711/summary.md); analysis: [`docs/PROGRESS.md`](docs/PROGRESS.md).

**Hardware:** Apple M2 MacBook Air (fanless, 4P+4E cores, 16 GB), macOS 27.2.1, on battery, low power mode off, FFmpeg 9.0.2, Node 24.18.1.

Median wall seconds (lower is better):

| Fixture | FluxFrame w1 | FluxFrame w4 | Remotion (default) | HyperFrames (default, Chrome GPU) | HyperFrames (CPU) |
|---|---|---|---|---|---|
| A rect 5 s | 1.53 | **1.40** | 6.03 | 5.52 | 4.95 |
| B photo+text 5 s | 2.15 | **1.77** | 6.44 | 6.05 | 6.05 |
| C 50 shapes 5 s | 2.18 | **1.95** | 6.95 | 6.38 | 6.97 |
| D text+stagger 5 s | 1.67 | **1.53** | 6.27 | 5.75 | 8.07 |
| E masks/blur/blend 5 s | 23.65 | 8.22 | 11.92 | **6.92** | 12.60 |
| A rect 30 s | 10.90 | **10.58** | 32.95 | 25.81 | 25.80 |
| B photo+text 30 s | 15.77 | **12.89** | 37.13 | 28.51 | 32.13 |

Peak memory for the whole process tree with FluxFrame w4 was 653–874 MiB (mostly FFmpeg/x264), against 2.2–3.0 GiB for Remotion and 1.8–3.7 GiB for HyperFrames.

**Batch of 20 template variants** (fixture B, 1080x1920 @ 30 fps, 5 s each, 3000 frames total):

| Configuration | Total wall s | Per video s | Peak tree RSS MiB |
|---|---|---|---|
| FluxFrame sequential, workers 1 | 33.05 | 1.65 | 582 |
| FluxFrame 4 processes × workers 1 | **25.78** | 1.29 | 2303 |
| Remotion (bundle once + renderMedia) | 80.09 | 4.00 | 2301 |
| HyperFrames `--batch` | 83.33 | 4.17 | 3010 |

**Reading these honestly**
- On the 2D fixtures A–D FluxFrame was 1.8–3.9× faster than the fastest competitor configuration, and the batch finished 2.4–3.1× faster. That holds for these fixtures, these settings and this one machine; it is not a general claim.
- On blur-heavy compositing (E), HyperFrames with Chrome's **GPU** compositing was faster (6.92 s vs 8.22 s). Large-sigma blur on the CPU is FluxFrame's known weak point; an opt-in `"blurQuality": "fast"` mode trades pixel-exactness for speed.
- The machine is a fanless laptop on battery, so sustained runs likely throttled (all tools were interleaved, so the comparison stays fair but absolute times vary). Linux and landscape 30 s variants were not benchmarked.

## Status and roadmap

FluxFrame is **early: version 0.0.0, not published to crates.io, schema `version: 1` may still change.** It has been developed and benchmarked primarily on macOS ARM64; CI runs the full acceptance suite on `macos-15` and `ubuntu-24.04` (x86_64); pixel-exact golden sets exist for macOS ARM64 and Linux x86_64.

Done: the P0/P1 MVP (schema, timeline, vectors, compositing, typography, parallel rendering, audio, SDK), P2 motion features (color animation, trim paths, motion blur, video layers, motion paths, particles), production features (rich text, symbols, patterns, alpha video, loudness, preview server) and 3D (layers + camera, solid meshes + lights, plane-space effect cache).

Not done / possible next steps (no commitments):
- GPU backend (Metal/Vulkan) and hardware encoding — motivated by the blur benchmark, not started.
- Textures, bevels and model import for meshes; depth of field; lit 3D planes.
- A browser studio / visual editor ([`docs/prd/M6-studio.md`](docs/prd/M6-studio.md) is a draft).
- Prebuilt binaries and packaging; the SDK is not published to npm.

Known limitations: no CSS/HTML, CPU blur at large sigma is slow, text features such as underline, justify, vertical text and text-on-path are not supported, and FFmpeg must be installed separately (its licensing applies to your FFmpeg build).

## Repository guide

- [`docs/USAGE.md`](docs/USAGE.md) — CLI and full composition reference.
- [`docs/SETUP.md`](docs/SETUP.md) — platform prerequisites.
- [`docs/adr/`](docs/adr/) — architecture decision records.
- [`docs/PROGRESS.md`](docs/PROGRESS.md) — development log with commands, measurements and deviations per milestone.
- [`PRD.md`](PRD.md), [`MOTION_GRAPHICS.md`](MOTION_GRAPHICS.md), [`BENCHMARKS.md`](BENCHMARKS.md) — original product, motion-graphics and benchmark specifications.

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE) or <https://www.apache.org/licenses/LICENSE-2.0>)
- MIT license ([LICENSE-MIT](LICENSE-MIT) or <https://opensource.org/licenses/MIT>)

at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in this work by you, as defined in the Apache-2.0 license, shall be dual licensed as above, without any additional terms or conditions.

Bundled fonts (Inter, Noto Sans) are under the SIL Open Font License 1.1; their license files and provenance are in [`examples/assets/`](examples/assets/README.md) and [`packages/schema/fixtures/valid/assets/`](packages/schema/fixtures/valid/assets/README.md). All other example images, audio and video were generated for this project.
