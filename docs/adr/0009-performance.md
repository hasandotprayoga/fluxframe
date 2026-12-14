# ADR 0009 — Performance: bounded layers, parallel workers, static raster cache (M3)

Status: accepted (M3)

## Context
The M2B.5 profile showed draw time dominating effect-heavy scenes. In the 1080x1920 product ad, Skia's three-box blur took about 88% of main-thread samples (`sample`, 5 s). PRD M3 asks for profiling, bounded parallel workers, a cache and memory metrics, with pixel equivalence and measured evidence for every optimization that is kept.

## Decisions

### 1. Bounded isolation layers
`save_layer` was called without bounds, so every effect/opacity/blend/mask layer covered the whole clip (often the full frame), and Skia blurred the whole layer. Layers now get conservative local **content bounds**, outset by 2 device pixels for antialiasing:
- rect/ellipse: box plus stroke half-width × max(miterLimit, √2);
- path: path bounds plus the same stroke padding;
- image/svg: the box (both are drawn inside it);
- text: union of glyph bounds; with `clusterAnimation` the bounds are unknown, so the layer is unbounded;
- group: union of the visible children's bounds (each outset by its own effect padding and mapped through its matrix), intersected with the group clip.

The outer layer of a masked group and its DstIn mask layer use the same padded bounds, so the mask still clears the whole layer. Outside the bounds a layer holds only transparent pixels, which every supported blend mode (srcOver, multiply, screen, plus) leaves unchanged. The offscreen budget now charges the bounded area.

**Pixel effect (measured, not zero):** Skia's filter pipeline rounds a few pixels differently when the layer origin and size change. Against the previous output: 4 of 25 fixture goldens changed (at most 49 pixels, max delta 6). In the 20 showcase sample frames, at most 453 of 2,073,600 pixels changed per frame; all but 3 of them by ≤ 1, and one corner AA pixel of a bar under non-uniform `scaleY` with a filter by 10. The goldens were regenerated after review. A regression test (`bounded_layers_never_cut_content`) checks miter spikes, square caps and rotation against unisolated drawing. Removing the miter padding makes it fail.

### 2. Bounded parallel workers (`--workers N`, 1..=64)
`fluxframe_renderer::parallel::render_ordered`: N threads each build their own `SkiaCpuRenderer` (Skia surfaces are thread-affine, and the renderer is not `Send`). Frames are claimed in index order, but frame `f` may start only while `f < written + max_in_flight`. `max_in_flight` = 2 × workers, reduced to fit a 512 MiB frame-buffer budget and never below `workers`. Buffers are pooled. The calling thread reorders and writes frames 0, 1, 2, … to FFmpeg. Sink errors, render errors and SIGINT stop all workers. `--workers 1` keeps the serial reference path. Default: min(4, available CPU threads); changed from 1 on 2026-12-14 (PROGRESS: w4 was never slower than w1 in the M3 matrix; w8 was slower on light scenes). Per-worker cost: one renderer setup (decoded assets, fonts, shaped text, caches) per worker, reported as `worker_setup_ms`.

### 3. Static raster cache
Effect nodes without a mask render through a device-space offscreen: the filter layer, with the node's opacity applied inside, is blitted with the node's blend mode. That path is pixel-identical to the bounded layer path (goldens unchanged). The offscreen image is memoized per node under a signature (FNV-1a) of:
- the node index and opacity;
- the exact device matrix and the device region;
- the effect sigmas;
- recursively, every child's visibility, sampled transform/opacity, effect sigmas, corner radius, stroke width, and `t` itself when text has cluster animation.

One entry per node, capped by `Limits::max_raster_cache_bytes` (128 MiB per renderer, so per worker; 0 disables reuse). Because the cache only memoizes the same computation, output with the cache on is identical to output with it off, in any frame order. This is tested on all valid fixtures plus synthetic scenes that isolate each signature input. Mutation runs (dropping opacity, child x, corner radius, stroke width or nested sigma from the hash) fail the tests. Dropping the visibility bit is an equivalent mutant: a newly visible child already changes the hashed sequence. Opacity is part of the key, so an effect node whose opacity animates (e.g. the brand-reveal glow) does not hit. That cost was chosen to keep the pixels exact.

Decoded images, fonts, shaped text (glyph runs and clusters), paths, SVG geometry and clip/mask paths were already prepared once per renderer at setup. They are immutable for the job, and their size is reported as `decoded_asset_bytes`.

### Metrics (`--stats-json`)
`workers`, `max_in_flight_frames`, `peak_in_flight_frames`, `frame_buffer_bound_bytes`, `pipeline_wall_ms`, `worker_setup_ms`, `raster_cache{hits, misses, not_stored, peak_bytes, limit_bytes_per_worker}` and `offscreen_peak_bytes`. With workers > 1, `draw_ms`/`readback_ms` are summed over workers.

## Evidence
See docs/PROGRESS.md (M3) for the benchmark matrix (workers 1/2/4/8 × fixtures A–E and the 5 showcase scenes), the stage breakdown and memory.

## Rejected or deferred
- Downsampled blur for large sigma: measured on 2026-12-14 (PROGRESS, CPU blur investigation). It is 1.6–3× faster on blur-heavy scenes at PSNR 51–62 dB (max delta 3–15) and changes pixels, so it was not adopted. It needs an owner decision on a tolerance or a `blurQuality` option.
- Translating cached images for moving effect nodes: fractional offsets would need resampling, which is not pixel-equivalent. Not done (the product-ad orbs move every frame and stay uncached).
- Sharing decoded assets across workers: needs `Send` Skia images; each worker decodes its own for now.
