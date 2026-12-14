# Benchmark and competitive evaluation — v0.2

No measurements exist yet. All performance targets are hypotheses. Compare FluxFrame with pinned Remotion and HyperFrames versions on identical hardware. Use M2 Mac as initial development target; Linux CPU is secondary. Record OS, RAM, thermal/power state, versions, worker counts, GPU mode and codec availability.

| Fixture | Content | Purpose |
|---|---|---|
| A | Animated rectangle | Baseline overhead |
| B | Product image, logo, animated text | Static cache and assets |
| C | 50 animated vector shapes, gradients | Motion throughput |
| D | Shaped multiline text and stagger | Typography |
| E | Nested groups, masks, blur and blend | Compositing cost |
| F | 30s scene with 5s text revision | Incremental rendering (P2) |
| G | 20 variants of product template | Batch throughput and memory |

Use identical dimensions (1920x1080 and 1080x1920), 30/60 fps, 5/30 seconds, fonts, assets, sampled motion and encoding settings. Compare CPU/default and accelerated configurations separately. Report visual differences; unsupported features are N/A. Warm up, run at least 3 trials, report median/range and cold start separately. For batch jobs report total wall time and peak memory including child processes. Measure startup, asset decode, timeline evaluation, drawing, readback, pipe backpressure and encoder completion; overlapping stages are not additive. Record output bytes, frame count, duration and sampled image comparison (pre-encode where available; otherwise decoded frames with documented tolerance). Store raw logs and reproducible commands. No invented data.

Target: 30s 1080p60 export <=15s end-to-end is aspirational. Secondary target: >=2x throughput vs fastest matched competitor on at least two core 2D fixtures, without material visual-quality regression. Neither is a release guarantee. If improvement is small, investigate bottleneck and reconsider positioning before investing in GPU/studio. Report RSS and cost tradeoffs, not speed alone.

Competitive strengths to test: browserless startup, memory, static cache, batch rendering, deterministic data-driven animation. Weaknesses to disclose: no CSS/DOM, limited effects and 3D, immature SDK, platform distribution, preview parity. Remotion and HyperFrames already have optimized browser pipelines; do not assume browser overhead dominates every workload.

References: https://www.remotion.dev/docs/ ; https://github.com/heygen-com/hyperframes ; https://ffmpeg.org/documentation.html . Verify current versions and licenses before running comparisons.
