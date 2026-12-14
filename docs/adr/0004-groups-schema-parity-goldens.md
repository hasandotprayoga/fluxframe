# ADR 0004 — Groups, rotation, schema parity and golden snapshots

Status: accepted for M2 (2026-12-14)

## Groups and rotation
- `group` layers have `children` (back-to-front) and the common fields `x`, `y`, `scale`, `rotation`, `opacity`, `start`, `end`, `animations`. Groups have no intrinsic bounds, so `anchor` is rejected; the pivot for rotation and scale is the group origin.
- Transform per node: `translate(x, y) · rotate(rotation) · scale(s) · translate(-anchor)`, composed parent × child (MOTION_GRAPHICS.md order). Rotation is in degrees, clockwise in the y-down space (Skia's convention), and is animatable on every layer type.
- Visibility is compiled to integer frame ranges intersected with all ancestors, so the renderer does a single range check per node.
- Group opacity < 1 uses `saveLayerAlphaf` (isolated offscreen, blended once). Opacity = 1 uses a plain save (no offscreen). Layers are currently unbounded (device-sized). Bounding and budgeting offscreens is part of M2B.3.
- Nodes carry a pre-order `index` used for per-node renderer tables (text layouts). Limits: ≤ 1000 nodes in total and depth ≤ 32.

## Schema parity
- JSON Schema draft 2020-12 at `packages/schema/composition.v1.schema.json`. Layer variants use `allOf` + `unevaluatedProperties: false`; keyframe value ranges are tied to the property with `if/then`.
- Parity test uses the `jsonschema` crate 0.66 (MIT) as a **dev-dependency only**, with default features disabled (no HTTP/file reference resolution).
- Fixture suite is generated from `packages/schema/fixtures/generate.py`. The parity test was mutation-checked: flipping one schema and one Rust expectation in the manifest produced 2 reported failures.

## Golden snapshots
- Valid fixtures are rendered at first, middle and last frame and compared pixel-exactly with PNGs under `golden/<os>-<arch>/`. Only `macos-aarch64` goldens exist. Other platforms fail with "missing golden" until goldens are generated and reviewed on that platform (expected to differ for text: CoreText vs FreeType rasterization). Cross-platform tolerance policy is deferred to M4 CI.
- Updating goldens requires `FLUXFRAME_UPDATE_GOLDEN=1` and a visual review. The initial set was reviewed against the composition semantics (easing positions, visibility boundaries, group pivot, isolated group opacity).
- Every valid fixture is also rendered in reverse and permuted order and must equal sequential rendering.
