# ADR 0010 — Audio mixing and TypeScript SDK (M4)

Status: accepted (M4)

## Audio
**Model.** Audio assets (`{"type": "audio", "src"}`) and a top-level `audio` array of tracks `{asset, start, trimStart, duration, gainDb}`. The core validates placement only: the asset is declared and of type audio, `start` is before the composition end, `trimStart ≥ 0`, `duration > 0`, gain is in −60…24 dB, and there are at most 16 tracks. Audio never affects frame evaluation, so the renderer and `frame` ignore it.

**Mixing in FFmpeg, not in Rust.** Decoding MP3/AAC/FLAC/Ogg in Rust would add several crates. FFmpeg is already a hard dependency, and its filters are deterministic. The encoder builds one filter graph:

```
[i:a:0] aresample=48000, aformat=fltp:48000:stereo,
        atrim=start_sample=TS[:end_sample=TS+DS], asetpts=N/SR/TB,
        volume=<gain>dB, adelay=<start samples>S:all=1        -> [a_i]
anullsrc=48000:stereo, atrim=end_sample=N                    -> [bed]
[bed][a_0]…[a_k] amix=duration=first:normalize=0:dropout_transition=0,
        atrim=end_sample=N, apad=whole_len=N                 -> [aout]
```
`N = round(frames × 48000 / fps)`. Every position is converted to whole samples at 48 kHz before FFmpeg sees it. The silent bed of exactly N samples sets the output length, so `-shortest` is never used, and a long, short or late source cannot change the length. `normalize=0` keeps each track's gain exact. The cost: overlapping loud tracks can clip (documented; there is no limiter, because a limiter would change the gain semantics).

**Safety.** Paths never enter the filter graph; it contains only numbers. Each input is opened with `-protocol_whitelist file`, a forced demuxer and a `file:` URL. The demuxer comes from an allowlist (wav, mp3, flac, ogg, mov, aiff, aac) and is chosen by probing the file with ffprobe at setup. As a result, a file name is never interpreted as a protocol, a concat list or an image-sequence pattern. An unreadable file or a `trimStart` past the end of the source fails with exit 3 before any frame is rendered.

**Verification.** After encoding, ffprobe must report AAC, 48 kHz, 2 channels, and an audio duration within one video frame of `frames / fps`. Tests decode the output and check the exact length (144000 samples for 3 s), an onset at the expected sample (asserted within 1/8 frame at 30 and 60 fps; 2 samples late observed at 60 fps, which is detection-threshold latency), trimming, duration limits, −6.02 dB = ×0.5 amplitude, and silence in gaps and padding. Mutations of the trim and gain code fail these tests.

**Deferred.** Fades and envelopes, animated gain, looping, audio from video layers (P2), loudness normalization.

## TypeScript SDK
- `packages/sdk/src/index.ts`: a single module of erasable TypeScript (no enums, namespaces or parameter properties). Node ≥ 22.18 runs it directly with type stripping, so there is no build step and no bundler. Dev dependencies are `typescript` 5.9.3 (typecheck only) and `@types/node`, pinned, installed locally with `--ignore-scripts`. TypeScript 7.0.2 was the newest release at the time; 5.9.3 was chosen as the established line that supports `erasableSyntaxOnly`.
- The helpers port `fluxframe_core::helpers` operation by operation, in the same IEEE-754 order. They pass all 22 shared cases in `fixtures/helpers/cases.json` with `Object.is` equality (no rounding, same error codes). They also reproduce `valid/helpers-yoyo-stagger.json`.
- Builders produce canonical JSON objects. Local checks cover only what the SDK can know without assets: unique ids, one track per property, and static-vs-track conflicts. Everything else is validated by the Rust core; the SDK tests run SDK output through `fluxframe validate`.
- Not provided: rendering or preview in JS, a JS sampling engine (a second evaluator would drift from the Rust one), and publishing (the package is private).
