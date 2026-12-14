# ADR 0015 — Video layers via FFmpeg streaming decode (P2.4)

Status: accepted (2026-12-14, part of the owner-approved P2 motion sub-gates)

## Context
Compositions need footage (backgrounds, screen recordings). Frames must stay a pure function of the frame index with any worker count and render order. The project already requires FFmpeg for encoding and allows no new heavy dependencies. Scene evaluation must not depend on the decoder.

## Decision
- **Schema.** Asset `{"type": "video", "src"}` (local only, same path rules as other assets). Layer `type: "video"` with `asset`, `width`, `height`, `fit`, `sourceStart` (≥ 0) and `loop`.
- **Timing (pure, in core).** Source seconds = `sourceStart + (t − start)`, clamped at 0. The frame is `floor(seconds × avg_frame_rate + 1e-9)`. When the source ends, the layer holds the last frame, or wraps (`loop`). `VideoInfo::frame_index` is unit-tested: exact boundaries under float error, NTSC 30000/1001, clamping, loop, infinity.
- **Interface.** The core defines `VideoSource` (`info`, `frame(asset, index) -> RGBA`) and `VideoSourceFactory`. The renderer only consumes the trait (`SkiaCpuRenderer::with_videos`, `parallel::render_ordered_with_videos`). Scenes with video and no source fail at setup with an asset error.
- **Probe.** ffprobe on the first video stream with `-count_frames`. The frame count comes from decoding, not from container metadata. The container must be one of `mov`, `matroska`, `avi` (single-file demuxers; no playlists or concat). It is opened with the demuxer forced and only the `file` protocol allowed.
- **Decode.** `ffmpeg -f <demuxer> -i file:… -map 0:v:0 -fps_mode passthrough -pix_fmt rgba -f rawvideo pipe:1`, with no shell. Decoding always runs forward from the first frame; a request for an earlier frame restarts the process. `-ss` seeking is not used: its result depends on keyframe placement and edit lists, while a full decode is deterministic.
- **Sharing.** One decoder per asset is shared by all render threads (`SharedVideoDecoders`, mutex + ring of recent frames, `2 × workers + 2`). Workers claim frames in increasing order, so requests stay inside the ring. Before sharing, each worker decoded the whole file, and w4 was slower than w1 (below).
- **Cache.** The raster-cache signature hashes the source time, which is conservative: equal time means equal frame.

## Evidence
- AVI fixture (uncompressed BGRA, written by `generate.py`, so no YUV conversion) decodes exactly. The `video-layer` golden covers plain, late start + `sourceStart`, loop wrap and hold. The fixture-wide tests pass with it: cache on/off in mixed order, workers 1 vs N, and random access, which forces decoder restarts.
- H.264 (yuv420p, B-frames, GOP 4) CLI test: frame 15 of a 30 fps composition shows source frame 6 (block position and color checked); w1 and w3 MP4 outputs are byte-identical; a fake `.mp4` exits with code 3.
- Timing, M2, 5 s 1080p30 H.264 source full-frame plus a rect, end-to-end with encode, 3 interleaved trials:
  - without video: w1 1.28–1.31 s, w4 1.20 s;
  - with video, per-worker decoders: w1 2.39–2.44 s, w4 2.58–2.61 s (slower than w1);
  - with video, shared decoders: w1 2.43–2.46 s, w4 1.94 s.

  Shared-decoder w1 and w4 outputs are byte-identical.

## Consequences
- Pixels depend on the FFmpeg build's decoder and its YUV→RGB conversion (stream color tags). That is why the golden uses an RGB AVI. YUV sources are tested with tolerances, not goldens.
- Variable-frame-rate files are mapped with the average rate. Audio inside video files is ignored. Long files take a full decode at probe time (`-count_frames`).
- Memory per video: the ring (`2 × workers + 2` RGBA frames, about 83 MB at 1080p with 4 workers) plus one Skia image per worker.
