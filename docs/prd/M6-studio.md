# PRD — M6: Studio, browser preview, AI composition generation, render jobs

Status: **approved with changes** (owner, 2026-12-14). PRD.md requires a separate PRD before any M6 implementation; this is it. Nothing is implemented yet.

Owner decisions (2026-12-14):
- Web app stack: **Vite + Vue 3** (+ Tailwind, shadcn-vue, Pinia), not Nuxt.
- **No AI generation in M6:** M6.4 is dropped from this milestone and can return as a separate PRD.
- Order (changed by the owner later the same day): **3D first** (3D.1, 3D.2, cinematic sample video), **studio last**.
- Render jobs: local only for now (no remote worker was requested).

## 1. Why
FluxFrame now covers the HaelTech production needs, but authoring still means editing JSON by hand and checking it with `fluxframe preview`. M6 makes authoring faster, without weakening the core promises:
- the JSON composition is canonical;
- rendering is deterministic and Chromium-free;
- the Rust validator decides what is valid.

## 2. Goals and non-goals
Goals:
- **G1 Studio:** a local web app to open a composition, see it, scrub the timeline, select layers, edit properties and keyframes, and save canonical JSON.
- **G2 Fast preview:** interactive playback in the browser at the composition frame rate for typical HaelTech scenes (1080×1920, ≤ 200 layers).
- **G3 AI generation:** turn a prompt (plus optional brand assets) into a *valid* composition, and edit an existing one ("make the title bigger, slower"), with the validator in the loop.
- **G4 Render jobs:** queue renders of many compositions and variants and track progress, locally first. A remote worker is optional.

Non-goals (M6):
- No accounts, billing, teams, marketplace or public SaaS. PRD.md P3 keeps them out.
- No arbitrary JS/HTML in compositions; the studio is an editor, not a runtime.
- No claim that the browser preview is pixel-identical to the export (PRD.md §risks).
- No 3D (planned separately, docs/plans/3d.md).
- No GPU export (that is M5).

## 3. Users and main flows
1. **Producer (owner):** opens `fluxframe studio examples/x.json`, sees the video, drags a layer, changes text/colors, adjusts timing on the timeline, saves the file, and renders MP4/MOV.
2. **AI-assisted:** types "short 9:16 promo, 12 s, product photo, three feature callouts, brand colors #…" and gets a composition that validates and previews. Then they iterate by chat. Every AI change is a JSON patch they can accept or reject.
3. **Batch:** chooses a composition plus a CSV/JSON of variants (titles, images) and queues the renders. Outputs land in a local folder with stats.

## 4. Architecture (proposed)
```
fluxframe studio <file|dir>  (Rust, CLI crate; 127.0.0.1 only)
 ├─ HTTP API: open/save composition, validate, render frame (PNG), measure text,
 │            list assets, start/cancel render job, job events (SSE)
 ├─ serves the studio web app (static files embedded in the binary)
 └─ job runner: bounded queue, one render at a time by default, uses the existing
                render pipeline (no new renderer)
Studio web app (Nuxt 4 + Tailwind + shadcn-vue + Pinia, built to static files)
 ├─ timeline / layer tree / inspector / canvas
 ├─ preview tier A: frames from the Rust server (exact, like `preview`)
 └─ preview tier B (M6.3): CanvasKit (Skia WASM) drawing the same compiled scene
AI service (M6.4): server-side in `fluxframe studio`, calls an LLM API with the
 JSON Schema, validates with the Rust validator, retries with the error paths
```
Key decisions:
- **D1 The Rust server is the source of truth.** The web app never validates or samples on its own: it sends the JSON, gets back issues with JSON paths, and gets back frames or compiled state. This keeps one implementation of the semantics (MOTION_GRAPHICS.md: "Rust remains authoritative").
- **D2 Exact preview first, fast preview second.**
  - Tier A reuses `preview` (PNG over HTTP) and is exact. It renders one PNG per request; whether that is fast enough for 30 fps playback of heavy scenes has not been measured yet (M6.1 measures it).
  - Tier B (CanvasKit) is added only if tier A measures too slow on HaelTech scenes. It draws from a compiled draw list exported by Rust (`/scene/:frame/drawlist`), not from re-implemented animation logic. Differences against the export are measured on the fixtures and reported, not assumed zero.
- **D3 Local first, single binary.** The studio is embedded into the `fluxframe` binary (static assets via `include_bytes!`), so there is no Node at runtime. Node/Nuxt is needed only to build the web app.
- **D4 Security.** The server keeps the same rules as `preview`:
  - binds to 127.0.0.1 only and checks the Host header;
  - file access only inside the opened project directory (`resolve_local_asset`);
  - a CSRF token for writes and no CORS;
  - LLM API keys from an environment variable only, never stored in project files.

## 5. Phases and gates
Each phase stops for owner review.

| Phase | Scope | Gate (acceptance) |
|---|---|---|
| M6.1 Studio shell | `fluxframe studio`: open/save, layer tree, inspector for common props (x, y, size, color, text, opacity, timing), canvas with tier-A frames, undo/redo, validate-on-edit with issue list | Edit + save round-trips byte-stable JSON (canonical key order); every fixture in `fixtures/valid` opens and saves unchanged; e2e test drives one edit through the API |
| M6.2 Timeline | keyframe lanes, drag keyframes, easing picker, stagger helpers (SDK semantics), play/scrub, audio waveform | Timeline edits produce the same JSON as the SDK helpers for the shared helper cases (`fixtures/helpers/cases.json`) |
| M6.3 Fast preview (conditional) | CanvasKit tier B from a Rust draw list | Measured fps on 3 HaelTech scenes before/after; PSNR vs export ≥ 40 dB on the valid fixtures, with differences listed per feature |
| M6.4 AI generation | prompt → composition, chat edits as JSON patches, schema + validator loop, asset suggestions limited to the project's assets | ≥ 90 % of a fixed 30-prompt evaluation set produce valid compositions within 3 attempts; every result is validated by Rust; costs and latency recorded |
| M6.5 Render jobs | queue, variants (CSV/JSON), progress via SSE, cancel, output folder + stats; optional remote worker over SSH/HTTP | 50-variant batch completes with per-item stats; cancel removes partial output; memory stays bounded (no unbounded queue) |

## 6. Requirements detail
- **Canonical JSON:** saving keeps a stable key order and number formatting, so diffs stay small. Unknown fields are rejected, as in the validator.
- **Undo/redo:** a history of JSON patches (RFC 6902) in the browser. The server stays stateless apart from the open file and the jobs.
- **Conflict handling:** if the file changes on disk while open (an external editor or AI CLI), the studio shows a reload/merge prompt. It never overwrites silently.
- **AI:**
  - Model: Claude (current: `claude-opus-5-5` for quality, `claude-sonnet-5-5` for speed). The exact API usage (structured output / tool use) is verified against the official docs at implementation time.
  - The prompt contains the JSON Schema, USAGE excerpts and the project's asset list.
  - Output is validated by Rust. Error paths go back to the model, at most 3 attempts.
  - Nothing is sent outside without the owner's key and an explicit setting. Prompts and outputs are logged locally only.
- **Jobs:**
  - A bounded queue (default 1 concurrent render; configurable up to the CPU count).
  - Every job writes stats JSON.
  - Crash-safe: an interrupted job leaves no partial output (the existing `TempOutput`).
- **Accessibility and i18n:** keyboard shortcuts for play/pause/frame step. The UI is in English, with Indonesian strings optional later.

## 7. Dependencies and costs
- Build time: Node 22+, Nuxt 4, Tailwind, shadcn-vue, Pinia. These are dev dependencies of a new `apps/studio` package, installed locally only.
- Runtime: none beyond the `fluxframe` binary, FFmpeg and, for M6.4, network access to the LLM API.
- CanvasKit (M6.3): the official `canvaskit-wasm` package. Its size and API are to be checked against the installed version when started.
- LLM cost per generation is unknown until measured in M6.4. No number is promised here.

## 8. Risks
- **Preview speed (tier A)** may be too low for real-time playback at 1080×1920. Mitigation: measure in M6.1, then use lower-resolution preview frames or tier B.
- **Browser parity (tier B):** CanvasKit is a different Skia build. Fonts and gradients can differ. Mitigation: tier B is for interaction, and exports always go through Rust.
- **AI quality:** models invent fields. Mitigation: schema in the prompt, strict validation, an evaluation set and a patch review UI.
- **Scope creep** into a full NLE or SaaS. Mitigation: the phase gates above and the non-goals list.

## 9. Open questions for the owner
1. Approve this PRD and the phase order (M6.1 → M6.2 → M6.4 → M6.5, with M6.3 only if tier A is too slow)?
2. Nuxt 4 + shadcn-vue as in PRD.md, or a lighter stack (Vite + Vue without Nuxt)? Recommendation: Vite + Vue 3 + Tailwind + shadcn-vue, because the studio is a static single-page app embedded in the binary, and Nuxt's server features are not used.
3. AI generation: Claude API with your own API key (environment variable), or skip AI in M6?
4. Render jobs: local only, or also a remote worker (which machine)?
