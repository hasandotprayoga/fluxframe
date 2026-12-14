# ADR 0014 — Motion blur by temporal supersampling (P2.3)

Status: accepted (2026-12-14, part of the owner-approved P2 motion sub-gates)

## Context
Fast motion at 30/60 fps strobes. Motion blur must keep random access (no frame history, no accumulation across frames) and produce output that does not depend on render order or worker count.

## Decision
- **Opt-in per layer:** `"motionBlur": {"samples": 8, "shutter": 0.5}` on any layer, groups included. `samples` must be in 2..=32 (default 8). `shutter` is in frames, 0..=1 (default 0.5, a "180°" shutter); 0 disables blur. Not animatable.
- **Sampling:** the layer is drawn at times `t + shutter/fps · ((i + 0.5)/N − 0.5)`, i = 0..N−1. These are the slot centers of a window centered on the frame time. Every sample is a pure function of `t`. Tracks clamp outside their range, so the samples at the start and end of a move hold the end values. Visibility (`start`/`end`) is still decided per frame, not per sample.
- **Averaging:** each sample is isolated in its own layer and added (`Plus`, alpha 1/N) into a half-float (`F16`) accumulation layer, which is then composited normally. Each sample is quantized once, as usual; the sum and the 1/N weights are not quantized per sample.
- **Shortcut:** if every sample has the same state signature, the layer is drawn once and the output is byte-identical to no blur. The signature is the one the raster cache uses for completeness, so equal hashes mean equal pixels.
- **Nesting:** motion blur inside an already blurred subtree is ignored, because the outer samples already move it. Otherwise draw counts would multiply (N×M).
- **Cache:** the content signature hashes a blurred child at every sample time. A dedicated cache case covers a move that stops at frame 6: frames 6 and 7 have the same state at `t`, but different samples. With per-sample hashing disabled, the cache test fails (mutation check).
- **Budget:** the accumulator is charged as 2 surfaces (8 bytes per pixel) and each sample layer as 1 surface, over the union of sample bounds.

## Consequences
- Cost grows linearly with samples for the blurred layers only. Measured on this machine (M2, w1, end-to-end with encode, 20 moving rounded rects at 1080p60, 3 s, 3 interleaved trials): no blur 1.14–1.20 s; 8 samples 1.38–1.49 s (+21%); 16 samples with shutter 1, 1.67–1.74 s (+47%).
- This is a box filter over the shutter, not an analytic or velocity-buffer blur. With few samples and a large shutter, very fast motion shows discrete copies. Raising `samples` is the remedy.
- Not compared with other tools' motion blur; no equivalence is claimed.
