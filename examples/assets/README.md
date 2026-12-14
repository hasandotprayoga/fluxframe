# Example assets — provenance

| File | Source | License |
|---|---|---|
| fonts/Inter-Regular.ttf, fonts/Inter-Bold.ttf | Inter v4.1 release zip (`extras/ttf/`), https://github.com/rsms/inter/releases/tag/v4.1, zip sha256 `9883fdd4…6b11e` | SIL OFL 1.1 (fonts/Inter-OFL-1.1.txt) |
| images/product.jpg | Generated locally: `ffmpeg -f lavfi -i "mandelbrot=size=1024x1024:end_pts=1" -frames:v 1 -q:v 3` | Generated for this project |
| images/logo.png | Generated locally with FFmpeg `geq` (orange disc on transparent 256x256) | Generated for this project |
| audio/beat-120bpm.wav, audio/pad-a-minor.wav | Synthesized by `examples/audio_demo.py` (44.1 kHz mono 16-bit; kick at every 0.5 s, A-minor pad) | Generated for this project |
| audio/gravity-score.wav | Synthesized by `examples/gravity_explainer.py` (44.1 kHz mono 16-bit; chord pad, filtered-noise whooshes, sine blips) | Generated for this project |
