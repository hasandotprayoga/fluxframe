# @fluxframe/sdk (M4, private)

Typed builders and timing helpers that compile to canonical FluxFrame composition JSON (`packages/schema/composition.v1.schema.json`). The SDK only builds data. Rendering, sampling and full validation belong to the Rust core (`fluxframe validate`).

- `composition`, `rect`, `ellipse`, `path`, `image`, `svg`, `text`, `group`, `track`, `toJSON`. `composition()` checks locally for unique ids, one track per property, and no static value plus a track for the same property.
- Helpers: `Clip`, `tween`, `sequence`, `repeat` (with `yoyo`), `stagger`, `reverse`, `parallel`, `cubicBezier`, `spring`. They throw `HelperError` with the stable codes from docs/timing-helpers.md.
- The source is plain erasable TypeScript, so there is no build step. Node ≥ 22.18 runs it directly.

```sh
cd packages/sdk
npm ci --ignore-scripts        # local devDependencies only (typescript, @types/node)
npm run typecheck              # tsc --noEmit (strict)
npm test                       # node --test: helper contract, canonical fixture, validator round-trip
```
The validator round-trip test uses `target/release/fluxframe` (build it first; otherwise the test is skipped and reported as skipped). Not published; `"private": true`.
