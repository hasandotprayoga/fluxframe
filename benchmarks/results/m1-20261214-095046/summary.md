# M1 serial CPU baseline — m1-20261214-095046

Median (min–max) of 3 measured trials after 1 warm-up. Times in seconds unless noted.
Peak RSS is from `/usr/bin/time -l` (max of fluxframe and its waited-for FFmpeg child, not summed).

| Fixture | Frames | Wall s | End-to-end fps | Draw s | Readback s | Pipe write s | Encoder finish s | Render-only fps | CPU s (user+sys) | Peak RSS MiB | Output MB | Warm-up wall s |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| bench-a-1080x1920-60fps-5s | 300 | 1.69 (1.66–1.73) | 177.3 (173.6–180.6) | 0.15 (0.12–0.15) | 0.51 (0.50–0.53) | 0.91 (0.87–0.92) | 0.09 (0.09–0.09) | 451 (439–481) | 7.9 (7.9–8.2) | 639 (639–641) | 0.08 | 1.66 |
| bench-b-1080x1920-60fps-5s | 300 | 2.21 (2.20–2.27) | 135.8 (132.4–136.3) | 0.89 (0.88–0.90) | 0.48 (0.47–0.48) | 0.71 (0.70–0.75) | 0.08 (0.08–0.09) | 219 (219–220) | 9.7 (9.7–9.8) | 617 (617–618) | 1.50 | 2.30 |

All outputs validated by ffprobe inside the CLI (H.264, dimensions, exact frame count, duration within one frame, BT.709 tags).
