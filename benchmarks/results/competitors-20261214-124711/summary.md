# Matched competitor benchmark — competitors-20261214-124711

Mon 14 Dec 2026 12:47:11 WIB
Darwin Mine.local 27.2.0 Darwin Kernel Version 27.2.0: Wed Oct 14 23:48:16 PDT 2026; root:xnu-13432.41.4~25/RELEASE_ARM64_T8112 arm64
ProductName:		macOS
ProductVersion:		27.2.1
BuildVersion:		26B131
Apple M2
17179869184
4
4
 -InternalBattery-0 (id=23658595)	73%; discharging; 17:24 remaining present: true
 lowpowermode         0
ffmpeg version 9.0.2 Copyright (c) 2000-2026 the FFmpeg developers
v24.18.1
fluxframe fluxframe 0.0.0
remotion 4.0.549
hyperframes 0.10.43

Median (min–max) of 3 measured trials after 1 warm-up; the warm-up run is reported as cold start. Peak RSS = maximum over 100 ms samples of the summed RSS of the whole process tree (browsers and FFmpeg included).

| Fixture | Tool | Wall s | Cold (warm-up) s | Peak tree RSS MiB | Frames | Duration s | Output MB | Valid |
|---|---|---|---|---|---|---|---|---|
| bench-a-1080x1920-60fps-30s | fluxframe-w1 | 10.90 (10.64–10.91) | 10.29 | 575 | 1800 | 30.0 | 0.26 | yes |
| bench-a-1080x1920-60fps-30s | fluxframe-w4 | 10.58 (10.37–10.79) | 10.02 | 657 | 1800 | 30.0 | 0.26 | yes |
| bench-a-1080x1920-60fps-30s | remotion | 32.95 (32.41–33.09) | 32.13 | 2193 | 1800 | 30.0 | 0.26 | yes |
| bench-a-1080x1920-60fps-30s | hyperframes | 25.81 (25.60–26.68) | 25.72 | 2204 | 1800 | 30.0 | 0.30 | yes |
| bench-a-1080x1920-60fps-30s | hyperframes-cpu | 25.80 (25.71–26.16) | 26.77 | 1828 | 1800 | 30.0 | 0.30 | yes |
| bench-a-1080x1920-60fps-5s | fluxframe-w1 | 1.53 (1.52–1.54) | 1.53 | 575 | 300 | 5.0 | 0.07 | yes |
| bench-a-1080x1920-60fps-5s | fluxframe-w4 | 1.40 (1.38–1.42) | 1.41 | 653 | 300 | 5.0 | 0.07 | yes |
| bench-a-1080x1920-60fps-5s | remotion | 6.03 (5.93–6.09) | 6.12 | 2184 | 300 | 5.0 | 0.07 | yes |
| bench-a-1080x1920-60fps-5s | hyperframes | 5.52 (5.44–5.63) | 5.37 | 2187 | 300 | 5.0 | 0.07 | yes |
| bench-a-1080x1920-60fps-5s | hyperframes-cpu | 4.95 (4.85–5.13) | 5.14 | 2248 | 300 | 5.0 | 0.06 | yes |
| bench-b-1080x1920-60fps-30s | fluxframe-w1 | 15.77 (15.59–16.47) | 15.33 | 577 | 1800 | 30.0 | 3.79 | yes |
| bench-b-1080x1920-60fps-30s | fluxframe-w4 | 12.89 (12.63–12.95) | 12.53 | 691 | 1800 | 30.0 | 3.79 | yes |
| bench-b-1080x1920-60fps-30s | remotion | 37.13 (36.99–37.39) | 37.19 | 2334 | 1800 | 30.0 | 3.57 | yes |
| bench-b-1080x1920-60fps-30s | hyperframes | 28.51 (28.17–29.84) | 28.50 | 2481 | 1800 | 30.0 | 6.28 | yes |
| bench-b-1080x1920-60fps-30s | hyperframes-cpu | 32.13 (31.96–32.15) | 31.70 | 2057 | 1800 | 30.0 | 6.38 | yes |
| bench-b-1080x1920-60fps-5s | fluxframe-w1 | 2.15 (2.15–2.16) | 2.15 | 578 | 300 | 5.0 | 1.30 | yes |
| bench-b-1080x1920-60fps-5s | fluxframe-w4 | 1.77 (1.67–1.77) | 1.67 | 685 | 300 | 5.0 | 1.30 | yes |
| bench-b-1080x1920-60fps-5s | remotion | 6.44 (6.41–6.49) | 6.46 | 2322 | 300 | 5.0 | 1.18 | yes |
| bench-b-1080x1920-60fps-5s | hyperframes | 6.05 (6.04–6.06) | 6.82 | 2882 | 300 | 5.0 | 2.64 | yes |
| bench-b-1080x1920-60fps-5s | hyperframes-cpu | 6.05 (6.05–6.14) | 6.00 | 2921 | 300 | 5.0 | 2.66 | yes |
| bench-c-1080x1920-60fps-5s | fluxframe-w1 | 2.18 (2.16–2.18) | 2.17 | 569 | 300 | 5.0 | 2.04 | yes |
| bench-c-1080x1920-60fps-5s | fluxframe-w4 | 1.95 (1.93–2.05) | 1.93 | 730 | 300 | 5.0 | 2.04 | yes |
| bench-c-1080x1920-60fps-5s | remotion | 6.95 (6.94–6.96) | 6.82 | 2329 | 300 | 5.0 | 2.01 | yes |
| bench-c-1080x1920-60fps-5s | hyperframes | 6.38 (6.32–6.40) | 7.44 | 2886 | 300 | 5.0 | 4.38 | yes |
| bench-c-1080x1920-60fps-5s | hyperframes-cpu | 6.97 (6.71–7.75) | 6.50 | 3024 | 300 | 5.0 | 4.16 | yes |
| bench-d-1080x1920-60fps-5s | fluxframe-w1 | 1.67 (1.67–1.67) | 1.65 | 580 | 300 | 5.0 | 0.21 | yes |
| bench-d-1080x1920-60fps-5s | fluxframe-w4 | 1.53 (1.53–1.55) | 1.52 | 669 | 300 | 5.0 | 0.21 | yes |
| bench-d-1080x1920-60fps-5s | remotion | 6.27 (6.21–6.53) | 6.16 | 2290 | 300 | 5.0 | 0.21 | yes |
| bench-d-1080x1920-60fps-5s | hyperframes | 5.75 (5.75–6.00) | 5.70 | 2709 | 300 | 5.0 | 0.38 | yes |
| bench-d-1080x1920-60fps-5s | hyperframes-cpu | 8.07 (7.66–8.12) | 7.11 | 2958 | 300 | 5.0 | 0.38 | yes |
| bench-e-1080x1920-60fps-5s | fluxframe-w1 | 23.65 (23.55–24.52) | 23.41 | 704 | 300 | 5.0 | 0.50 | yes |
| bench-e-1080x1920-60fps-5s | fluxframe-w4 | 8.22 (7.69–9.46) | 6.91 | 874 | 300 | 5.0 | 0.50 | yes |
| bench-e-1080x1920-60fps-5s | remotion | 11.92 (11.52–13.48) | 11.85 | 3027 | 300 | 5.0 | 0.48 | yes |
| bench-e-1080x1920-60fps-5s | hyperframes | 6.92 (6.82–7.54) | 10.46 | 2676 | 300 | 5.0 | 1.16 | yes |
| bench-e-1080x1920-60fps-5s | hyperframes-cpu | 12.60 (12.14–13.71) | 14.89 | 3693 | 300 | 5.0 | 1.11 | yes |

## Ratios vs competitors' default configurations (median wall; >1 = FluxFrame faster). HyperFrames default uses the host GPU in Chrome; Remotion default lets Chrome choose its GL backend

| Fixture | Fastest competitor | Its wall s | FluxFrame w1 s | ratio w1 | FluxFrame w4 s | ratio w4 |
|---|---|---|---|---|---|---|
| bench-a-1080x1920-60fps-30s | hyperframes | 25.81 | 10.90 | 2.37× | 10.58 | 2.44× |
| bench-a-1080x1920-60fps-5s | hyperframes | 5.52 | 1.53 | 3.61× | 1.40 | 3.95× |
| bench-b-1080x1920-60fps-30s | hyperframes | 28.51 | 15.77 | 1.81× | 12.89 | 2.21× |
| bench-b-1080x1920-60fps-5s | hyperframes | 6.05 | 2.15 | 2.81× | 1.77 | 3.43× |
| bench-c-1080x1920-60fps-5s | hyperframes | 6.38 | 2.18 | 2.92× | 1.95 | 3.27× |
| bench-d-1080x1920-60fps-5s | hyperframes | 5.75 | 1.67 | 3.45× | 1.53 | 3.75× |
| bench-e-1080x1920-60fps-5s | hyperframes | 6.92 | 23.65 | 0.29× | 8.22 | 0.84× |

## Ratios vs CPU-only browser rendering (HyperFrames --no-browser-gpu; FluxFrame is always CPU)

| Fixture | Fastest competitor | Its wall s | FluxFrame w1 s | ratio w1 | FluxFrame w4 s | ratio w4 |
|---|---|---|---|---|---|---|
| bench-a-1080x1920-60fps-30s | hyperframes-cpu | 25.80 | 10.90 | 2.37× | 10.58 | 2.44× |
| bench-a-1080x1920-60fps-5s | hyperframes-cpu | 4.95 | 1.53 | 3.23× | 1.40 | 3.54× |
| bench-b-1080x1920-60fps-30s | hyperframes-cpu | 32.13 | 15.77 | 2.04× | 12.89 | 2.49× |
| bench-b-1080x1920-60fps-5s | hyperframes-cpu | 6.05 | 2.15 | 2.81× | 1.77 | 3.42× |
| bench-c-1080x1920-60fps-5s | hyperframes-cpu | 6.97 | 2.18 | 3.19× | 1.95 | 3.57× |
| bench-d-1080x1920-60fps-5s | hyperframes-cpu | 8.07 | 1.67 | 4.84× | 1.53 | 5.26× |
| bench-e-1080x1920-60fps-5s | hyperframes-cpu | 12.60 | 23.65 | 0.53× | 8.22 | 1.53× |

## Visual similarity to FluxFrame pre-encode frames (RGB PSNR dB; first / middle / last frame)

| Fixture | fluxframe-w1 (encode loss only) | remotion | hyperframes | hyperframes-cpu |
|---|---|---|---|---|
| bench-a-1080x1920-60fps-30s | 47.5 / 46.9 / 46.2 | 47.5 / 46.4 / 45.2 | 47.5 / 47.0 / 46.8 | 47.5 / 47.0 / 46.9 |
| bench-a-1080x1920-60fps-5s | 47.5 / 46.7 / 43.8 | 47.4 / 46.1 / 43.4 | 47.5 / 47.1 / 44.4 | 47.6 / 47.0 / 44.6 |
| bench-b-1080x1920-60fps-30s | 33.8 / 32.6 / 32.8 | 33.0 / 29.4 / 29.5 | 34.2 / 31.0 / 31.1 | 34.1 / 31.0 / 31.1 |
| bench-b-1080x1920-60fps-5s | 33.8 / 32.5 / 32.6 | 33.0 / 29.4 / 29.5 | 34.1 / 31.0 / 31.1 | 34.1 / 31.0 / 31.0 |
| bench-c-1080x1920-60fps-5s | 37.6 / 36.3 / 36.7 | 37.2 / 35.9 / 36.4 | 37.0 / 35.5 / 36.9 | 37.9 / 36.7 / 37.4 |
| bench-d-1080x1920-60fps-5s | 45.1 / 42.7 / 43.6 | 45.1 / 20.8 / 20.8 | 40.6 / 21.3 / 21.3 | 40.6 / 21.3 / 21.3 |
| bench-e-1080x1920-60fps-5s | 38.4 / 39.9 / 40.3 | 37.2 / 38.8 / 39.3 | 36.6 / 37.3 / 37.9 | 36.7 / 37.4 / 38.0 |
