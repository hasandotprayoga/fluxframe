# Matched competitor benchmark

Same scenes for every tool: `gen.py` translates the canonical FluxFrame JSON (`examples/bench-*.json`, fixtures A–E) into a HyperFrames project (HTML + GSAP) and a Remotion composition (React). Keyframes, easings, geometry, fonts (same Inter TTF files via `@font-face`) and images are identical. Unsupported features raise instead of being simplified.

| Tool | Version | License | Install (local only) |
|---|---|---|---|
| Remotion | 4.0.549 (+ react 19.3.1) | Remotion License: free for individuals, companies with ≤ 3 employees, and evaluation; larger for-profit organizations need a Company License for real use | `cd remotion && npm ci --ignore-scripts` |
| HyperFrames | 0.10.43 | Apache-2.0 | `cd hyperframes && npm ci --ignore-scripts` |
| GSAP (for HyperFrames scenes) | 3.15.0 | GSAP Standard "no charge" license | vendored into each generated project (no CDN) |

Privacy and network: renders run with `HYPERFRAMES_NO_TELEMETRY=1`. Remotion sends usage events only when a `licenseKey` is passed, and none is passed. Fonts and GSAP are local, so renders need no network. Each tool downloads its own Chrome headless build once into its cache.

Matched encoding: libx264, preset `faster` (HyperFrames' fixed preset; the others are set to match), CRF 20, yuv420p, BT.709, 1080x1920 @ 60 fps. Remaining differences (disclosed): HyperFrames passes JPEG frames to FFmpeg and uses `-bf 0` with its own AQ settings; Remotion uses its bundled FFmpeg with default B-frames; FluxFrame pipes lossless RGBA.

```sh
sh benchmarks/run_competitors.sh                                   # all configs, 1 warm-up + 3 trials
python3 -I benchmarks/summarize_competitors.py benchmarks/results/competitors-<ts> --psnr
```
`benchmarks/measure.py` records wall time and peak RSS summed over the whole process tree (100 ms sampling), so browser helper processes and FFmpeg are included for every tool.
