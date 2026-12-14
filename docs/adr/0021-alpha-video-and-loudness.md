# ADR 0021 — Alpha video output, loudness normalization, preview asset reload

Status: accepted (2026-12-14, owner request: follow-ups to the HaelTech feature list)

## Context
ADR 0020 allowed `"background": "transparent"` only for PNG frames, because H.264 MP4 has no alpha channel. The production pipeline also wants videos with a consistent loudness, and the preview did not notice edits to asset files.

## Decisions

### Output codecs
- `render` gets `--codec h264|prores4444|vp9`. Without the flag, the codec follows the output extension (`.mov` → ProRes 4444, `.webm` → VP9, anything else → H.264, as before). A flag that contradicts a known extension is an error (exit 2), so the file extension always matches the container.
- ProRes 4444: FFmpeg `prores_ks`, profile 4444, 10-bit 4:4:4 (`yuva444p10le` with alpha, `yuv444p10le` without), MOV, 24-bit PCM audio. It is lossless enough for compositing in editors. 4:4:4 allows odd frame sizes.
- VP9: `libvpx-vp9`, constant quality (`-b:v 0 -crf N`, default 24, `-deadline good -cpu-used 4 -row-mt 1`), 4:2:0 (`yuva420p` with alpha), WebM, Opus audio. It is small and plays in browsers.
- The alpha plane is written only for a transparent background (an opaque scene gets no alpha plane). Alpha is straight, as rendered.
- Every output is verified with ffprobe as for MP4: codec, size, exact packet count, duration, BT.709 tags. Alpha is a `yuva*` pixel format (ProRes) or the `alpha_mode=1` stream tag (VP9). The audio codec is checked per container. Matroska stores the audio duration as a `DURATION` tag, which is parsed.
- Rejected alternatives: QuickTime Animation (`qtrle`, huge files) and PNG-in-MOV (slow to decode). HEVC with alpha needs VideoToolbox, which is macOS-only and not deterministic across machines.

### Loudness
- The composition root gets `"loudness": {"target": LUFS, "truePeak": dBTP}` (target −70…−5, truePeak −9…0, default −1). It is part of the JSON, so the same composition always gives the same mix.
- Two passes. First FFmpeg runs the exact audio graph of the encode into `loudnorm` in analysis mode (`print_format=json`) and the integrated loudness and true peak are read from its summary. Then one linear gain `min(target − I, truePeak − TP)` is applied to the whole mix with `volume` in the encode graph.
- We do not use loudnorm's own normalization. Its dynamic mode is a compressor that changes the sound, and both modes resample to 192 kHz internally. A single linear gain keeps the mix as it is and keeps the exact sample count.
- If the ceiling limits the gain, the output is quieter than the target and a warning is printed. A silent mix (or one below −70 LUFS) gets no gain.
- The ceiling applies before lossy encoding. PCM (MOV) holds it exactly (−9.00 dBTP measured for a −9 ceiling). AAC overshot it by about 0.9 dB on an abruptly gated sine. A limiter or oversampled limiting is out of scope.
- `--stats-json` reports target, ceiling, measured loudness and peak, and the gain.

### Preview reload
- The preview watches the modification time and size of the JSON file and of every asset file of the last good version (images, fonts, SVGs, audio, video). Asset files added by an edit are watched once that edit loads.

## Consequences
- `fluxframe-encoder::verify` takes an `Expected` (codec, alpha, size, fps, frames), and `verify_audio` takes the codec.
- Opus audio is not sample-exact (8 ms longer in tests, within the one-frame check). AAC and PCM keep the exact sample count.
- CI uses a static FFmpeg build that includes `libvpx` and `libopus`. `prores_ks` is built into FFmpeg.
