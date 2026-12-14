# ADR 0003 — FFmpeg encoding, validation and atomic outputs

Status: accepted for M1 (2026-12-14)

## Decisions
- FFmpeg/ffprobe are external binaries (`--ffmpeg-path`, `--ffprobe-path`, default from `PATH`) started with `std::process::Command` — never a shell. Preset is allow-listed, CRF range-checked.
- Command (silent P0):
  `ffmpeg -hide_banner -loglevel error -nostats -n -f rawvideo -pixel_format rgba -video_size WxH -framerate FPS -i pipe:0 -an -vf scale=out_color_matrix=bt709:out_range=tv,format=yuv420p,setparams=color_primaries=bt709:color_trc=bt709:colorspace=bt709:range=tv -c:v libx264 -preset P -crf C -pix_fmt yuv420p -colorspace bt709 -color_primaries bt709 -color_trc bt709 -color_range tv -movflags +faststart -f mp4 TEMP`
  - **Deviation from the PRD example**: explicit BT.709 conversion and tags. Without `out_color_matrix`, swscale's default matrix is BT.601. Verified on FFmpeg 9.0.2 that output flags alone leave `color_primaries`/`color_transfer` as `unknown`; `setparams` in the filter graph is required.
- Stderr is drained on a thread (last 64 KiB kept for error messages). FFmpeg runs in its own process group, so a terminal Ctrl-C reaches only FluxFrame, which stops FFmpeg and deletes partial output (exit 130).
- Frames are written in order (`OutOfOrder` error otherwise); serial path holds exactly one frame buffer — no queue.
- Even dimensions are required for yuv420p; odd sizes are rejected before rendering (exit 2).
- Output: FFmpeg writes `.<name>.fluxframe-<pid>-<nanos>.partial` in the destination directory. After success, ffprobe verifies codec h264, dimensions, exact packet count = frames, duration within one frame, and BT.709 tags. Then the file is published with `hard_link` (atomic no-clobber) or `rename` with `--force`. The temp file is removed on every failure path (RAII guard). Existing outputs are refused up front without `--force` (exit 1).
- Exit codes: 0 ok; 1 output/IO; 2 invalid input/usage (also clap usage errors); 3 asset; 4 render; 5 encoder/ffprobe; 130 interrupted.
- `tracing` is deferred: CLI logs/progress go to stderr via plain lines; stats are machine-readable JSON (`--stats-json`). Revisit when diagnostics need structured spans (M3 profiling).
