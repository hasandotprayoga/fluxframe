# Serial CPU baseline — m2b5-showcase-20261214-114702

Median (min–max) of 3 measured trials after 1 warm-up. Times in seconds unless noted.
Peak RSS is from `/usr/bin/time -l` (max of fluxframe and its waited-for FFmpeg child, not summed).

| Fixture | Frames | Wall s | End-to-end fps | Draw s | Readback s | Pipe write s | Encoder finish s | Render-only fps | CPU s (user+sys) | Peak RSS MiB | Output MB | Warm-up wall s |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| showcase-animated-chart | 120 | 2.92 (2.92–2.92) | 41.1 (41.1–41.2) | 2.37 (2.37–2.37) | 0.18 (0.18–0.18) | 0.25 (0.25–0.25) | 0.08 (0.08–0.08) | 47 (47–47) | 5.1 (5.1–5.1) | 626 (626–626) | 0.11 | 2.92 |
| showcase-brand-reveal | 120 | 12.63 (12.60–12.66) | 9.5 (9.5–9.5) | 12.04 (12.01–12.06) | 0.17 (0.17–0.17) | 0.24 (0.24–0.24) | 0.13 (0.13–0.13) | 10 (10–10) | 16.1 (16.1–16.1) | 605 (605–605) | 0.49 | 12.45 |
| showcase-kinetic-typography | 120 | 1.60 (1.59–1.61) | 75.1 (74.7–75.4) | 0.95 (0.94–0.96) | 0.18 (0.18–0.19) | 0.29 (0.28–0.29) | 0.13 (0.13–0.14) | 105 (105–107) | 4.3 (4.3–4.4) | 635 (635–635) | 0.25 | 1.59 |
| showcase-product-ad | 120 | 27.20 (27.18–27.37) | 4.4 (4.4–4.4) | 26.63 (26.61–26.81) | 0.17 (0.17–0.17) | 0.22 (0.22–0.22) | 0.13 (0.12–0.13) | 4 (4–4) | 31.0 (31.0–31.2) | 601 (601–601) | 1.15 | 27.36 |
| showcase-ui-card-transition | 120 | 24.34 (24.30–24.35) | 4.9 (4.9–4.9) | 23.80 (23.76–23.81) | 0.18 (0.18–0.18) | 0.24 (0.24–0.24) | 0.08 (0.08–0.08) | 5 (5–5) | 27.0 (27.0–27.0) | 623 (623–623) | 0.21 | 24.37 |

All outputs validated by ffprobe inside the CLI (H.264, dimensions, exact frame count, duration within one frame, BT.709 tags).
