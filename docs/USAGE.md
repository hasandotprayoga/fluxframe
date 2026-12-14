# FluxFrame usage (M4 + P2)

```sh
cargo build --release -p fluxframe-cli          # binary: target/release/fluxframe
fluxframe validate examples/m1_integration.json [--ffprobe-path PATH]
fluxframe frame examples/m1_integration.json --frame 30 -o frame.png [--force] [--ffmpeg-path PATH] [--ffprobe-path PATH]
fluxframe render examples/product_ad_portrait.json -o ad.mp4 [--codec h264|prores4444|vp9] [--preset fast] [--crf N] \
  [--stats-json stats.json] [--force] [--ffmpeg-path PATH] [--ffprobe-path PATH] [--workers N]
```

Output formats (`render`). The codec follows the output extension unless `--codec` is given; a `--codec` that contradicts a known extension is rejected (exit 2).

| Extension | Codec | Pixels | Audio | Alpha |
|---|---|---|---|---|
| `.mp4` (and any other extension) | H.264, `--preset`, `--crf` 0–51 (default 20) | yuv420p | AAC 192 kb/s | no |
| `.mov` | ProRes 4444 (`prores_ks`) | yuv444p10le / yuva444p10le | PCM 24-bit | yes |
| `.webm` | VP9 (`libvpx-vp9`), `--crf` 0–63 (default 24) | yuv420p / yuva420p | Opus 192 kb/s | yes |

All outputs are BT.709 limited range with color tags, verified with ffprobe (codec, size, frame count, duration, alpha). The alpha plane is written only when `background` is `"transparent"`; alpha is straight (not premultiplied). To decode VP9 alpha with FFmpeg, force the libvpx decoder (`ffmpeg -c:v libvpx-vp9 -i in.webm ...`); FFmpeg's built-in VP9 decoder drops alpha. Opus audio is not sample-exact (it was 8 ms longer than the video in tests, within the one-frame check).

Exit codes: 0 ok · 1 output/IO (e.g. exists without `--force`) · 2 invalid input · 3 asset error · 4 render error · 5 encoder error · 130 interrupted.

## Composition v1
JSON Schema: `packages/schema/composition.v1.schema.json` (structural rules; the Rust validator also enforces the semantic rules listed in `packages/schema/README.md`).

```json
{
  "version": 1, "width": 1080, "height": 1920, "fps": 60, "duration": 5,
  "background": "#101010",
  "assets": {
    "photo": {"type": "image", "src": "assets/images/product.jpg"},
    "inter": {"type": "font", "src": "assets/fonts/Inter-Regular.ttf", "family": "Inter"}
  },
  "layers": [
    {"id": "box", "type": "rect", "x": 0, "y": 0, "width": 200, "height": 100, "color": "#7C3AED80"},
    {"id": "photo", "type": "image", "asset": "photo", "x": 540, "y": 700, "width": 800, "height": 800,
     "anchor": "center", "fit": "contain"},
    {"id": "title", "type": "text", "text": "Hello", "fontFamily": "Inter", "fontSize": 80, "color": "#FFFFFF",
     "x": 540, "y": 1400, "anchor": "center", "start": 0.5, "end": 4,
     "animations": [{"property": "opacity", "keyframes": [
       {"time": 0.5, "value": 0, "easing": "easeOutCubic"}, {"time": 1.5, "value": 1}]}]}
  ]
}
```
- Common layer fields: `id`, `type`, `x`, `y` (default 0), `scale` (1), `scaleX`/`scaleY` (1, multiplied with `scale`), `rotation` (0, clockwise degrees), `opacity` (1), `start`/`end` seconds (`[start,end)`, default whole duration), `animations`. Leaf layers also accept `anchor` (`top-left` | `center`).
- `rect`: `width`, `height` plus paint (see vector shapes below). `image`: `asset`, `width`, `height`, `fit` (`contain` default | `cover` | `stretch`). `text`: `text` (`\n` breaks lines), `fontFamily`, `fontSize`, `color`; see Typography below.
- `group`: `children` (layers in the group's local coordinates). No `anchor`; rotation and scale pivot at the group origin. Group opacity composites the children as one layer. Children are visible only while every ancestor is visible.
  ```json
  {"id": "card", "type": "group", "x": 540, "y": 960, "rotation": 5, "opacity": 0.8, "children": [
    {"id": "bg", "type": "rect", "x": -200, "y": -100, "width": 400, "height": 200, "color": "#7C3AED"},
    {"id": "label", "type": "text", "text": "Card", "fontFamily": "Inter", "fontSize": 48, "color": "#FFFFFF", "anchor": "center"}
  ]}
  ```
- Vector shapes (`rect`, `ellipse`, `path`) take `color` (solid shorthand) **or** `fill`, and/or `stroke`; at least one is required.
  - `rect`: `width`, `height`, optional `cornerRadius` (clamped to half the shorter side). `ellipse`: `width`, `height`.
  - `path`: `d` (SVG path data, all commands M L H V C S Q T A Z, absolute or relative), `fillRule` (`nonzero` default | `evenodd`). `anchor: "top-left"` keeps the authored coordinates; `"center"` uses the geometry's bounds.
  - `fill`: `{"type": "solid", "color"}`, `{"type": "linear", "from": [x,y], "to": [x,y], "stops"}`, `{"type": "radial", "center": [x,y], "radius", "stops"}`; `stops` = 2–64 `{"offset": 0..1, "color"}`, non-decreasing (equal offsets = hard stop). Coordinates are layer-local pixels; interpolation is unpremultiplied sRGB, clamped outside the stops.
  - `stroke`: `{"color", "width" (default 1, 0 = none), "cap": butt|round|square, "join": miter|round|bevel, "miterLimit" (default 4)}`, centered on the outline, drawn after the fill.
  ```json
  {"id": "badge", "type": "path", "d": "M30 4 L45 52 L5 22 H55 L15 52 Z", "fillRule": "evenodd", "anchor": "center",
   "fill": {"type": "linear", "from": [0, 0], "to": [60, 60], "stops": [{"offset": 0, "color": "#22C55E"}, {"offset": 1, "color": "#7C3AED"}]},
   "stroke": {"color": "#FFFFFF", "width": 2, "join": "round"}}
  ```
- `svg` layer: `asset` (an asset `{"type": "svg", "src": "logo.svg"}`), `width`, `height`, `fit` (`contain` default | `cover` | `stretch`); the viewBox is fitted into the box and clipped to it. Only a restricted static subset is accepted (root `viewBox` required; `g`, `path`, `rect`, `circle`, `ellipse`, `line`, `polyline`, `polygon`; hex/`none`/`black`/`white` paints; `transform`, `opacity`, fill/stroke attributes). Anything else (scripts, CSS/`style`, `use`, `image`, links, gradients, text) is rejected with exit code 3 and the SVG line/column. Details: docs/adr/0005-vector-shapes-and-restricted-svg.md.
- Animatable: `x`, `y`, `scale`, `scaleX`, `scaleY`, `rotation`, `opacity`, `cornerRadius` (rect), `strokeWidth` (needs `stroke`; give the static width there or animate it, not both).
- Path following (P2.5, any layer): `"motionPath": {"d": "M0 0 C…", "progress": 0.5, "autoOrient": true}`. The position is `(x, y)` plus the point at `progress` (0–1 of the path length) in the parent's coordinates; `autoOrient` turns the layer along the path. Animate with a `motionProgress` track (then omit `progress`).
- Particles (P2.5): `{"type": "particles", "x": 960, "y": 1000, "particles": {"count": 500, "seed": 1, "emitDuration": 2, "emitter": {"x": -100, "width": 200}, "lifetime": [1, 2], "speed": [300, 600], "direction": [-120, -60], "gravity": [0, 400], "size": [4, 10], "colors": ["#38BDF8", "#F59E0B"], "shape": "circle", "spin": [0, 0], "fadeOut": 0.25}}`. Ranges are `[min, max]`, and every particle draws seeded values from them: the same seed gives the same particles on every machine and every frame order. Directions are degrees clockwise from +x (−90 = up). Up to 10,000 particles per layer. Details: docs/adr/0016-path-following-and-particles.md.
- Mirroring: `scale`, `scaleX`, `scaleY` accept negative values (−1000…1000); `"scaleX": -1` flips a layer left-right about its anchor. Eased overshoot below 0 (springs) is clamped to 0 unless you write a negative value yourself.
- Dashed strokes: `"stroke": {"color": "#FFF", "width": 3, "dash": [12, 6], "dashOffset": 0}`. Animate `dashOffset` for a marching line; combine with `trimEnd` to draw a dashed line on.
- Elliptical radial gradient: `"fill": {"type": "radial", "center": [cx, cy], "radius": [rx, ry], "stops": […]}`.
- Contact sheet: `fluxframe sheet comp.json --at 0,1.5,4 --cols 5 --width 384 -o sheet.png` (or `--every 0.5` / `--count 10`); cell times are printed in row-major order.
- Blur quality (composition root): `"blurQuality": "fast"` computes blurs and shadows with sigma ≥ 10 at reduced resolution. It is about 1.4–1.8× faster on blur-heavy scenes and visually indistinguishable (PSNR ≥ 44 dB), but not pixel-identical. The default `"exact"` is the reference. Details: docs/adr/0017-blur-quality.md.
- Motion blur (P2.3, any layer): `"motionBlur": {"samples": 8, "shutter": 0.5}`. The layer is drawn at `samples` (2–32) times spread over `shutter` frames (0–1; 0.5 is like a 180° shutter), centered on the frame time, and averaged. Layers that do not change within the shutter are drawn once (identical output). Cost grows with `samples` for the blurred layers only. Motion blur nested inside a blurred layer is ignored. Details: docs/adr/0014-motion-blur.md.
- Stroke trim (P2.2): `stroke.trimStart` / `trimEnd` (fractions 0–1 of the total path length, all contours in order) and `trimOffset` (shifts the segment, wraps). All three are animatable (`trimStart`, `trimEnd`, `trimOffset`) and need a `stroke`; trim affects the stroke only, never the fill. Trimmed strokes run clockwise from the top-left corner (rect), the start of the top edge (rounded rect) or 12 o'clock (ellipse); paths follow `d`. Draw-on: animate `trimEnd` from 0 to 1. Spinner: fixed `trimEnd` 0.3 plus `trimOffset` 0 → 1. Details: docs/adr/0013-stroke-trim.md.
- Color animation (P2.1): `color` (solid `color`/`fill`, or text color), `strokeColor` (needs `stroke`), `stops[i].color` (gradient stop `i`). Keyframe values are color strings; keep the static color on the layer (it declares the paint) and the track overrides it. Channels interpolate in unpremultiplied sRGB and are clamped. Not allowed in `clusterAnimation`.
  ```json
  "animations": [{"property": "stops[0].color", "keyframes": [
    {"time": 0, "value": "#7C3AED", "easing": "easeInOutCubic"}, {"time": 2, "value": "#F59E0B"}]}]
  ```
- Easing (outgoing segment): `linear`, `easeInQuad`, `easeOutCubic`, `easeInOutCubic`, or
  - `{"type": "cubicBezier", "x1": 0.34, "y1": 1.56, "x2": 0.64, "y2": 1}`: x in [0,1], y in [-100,100] (overshoot allowed);
  - `{"type": "spring", "mass": 1, "stiffness": 200, "damping": 12}`: starts at rest, runs in real seconds from the segment start, and is scaled so the segment ends exactly at the next keyframe. Pick a segment long enough for the spring to settle, or it will stop abruptly. A segment in which the spring barely moves is rejected.
  - Overshoot policy: opacity is clamped to [0,1], scales to ≥ 0, cornerRadius/strokeWidth to ≥ 0; position and rotation are not clamped.
- Compositing (any layer): `blendMode` (`normal` | `multiply` | `screen` | `add`), `effects` (up to 8, applied in order): `{"type": "blur", "sigma": 6}`, `{"type": "shadow", "dx": 0, "dy": 8, "sigma": 12, "color": "#00000080"}`. Sigma is animatable as `effects[0].sigma`. Groups also take `clipPath` `{"d", "fillRule"}` and `mask` `{"d", "fillRule", "opacity"}` in local coordinates. Order: clip → effects → mask → opacity → blend.
  ```json
  {"id": "card", "type": "group", "x": 100, "y": 200, "opacity": 0.9, "blendMode": "screen",
   "clipPath": {"d": "M0 0 H400 V240 H0 Z"}, "mask": {"d": "M0 0 H400 V240 H0 Z", "opacity": 0.8},
   "effects": [{"type": "shadow", "dy": 10, "sigma": 16, "color": "#00000099"}],
   "children": [{"id": "bg", "type": "rect", "width": 400, "height": 240, "cornerRadius": 24, "color": "#7C3AED"}]}
  ```
  Offscreen layers per frame are limited to 256 MiB (estimated); exceeding it fails with exit code 4. `--stats-json` reports `offscreen_peak_bytes`.
- Stagger/repeat/yoyo/sequence are authoring helpers that produce plain keyframes (docs/timing-helpers.md); the JSON has no helper syntax.
## Typography (M2B.4)

Text is shaped with Skia paragraph (HarfBuzz + embedded ICU data): ligatures, combining marks, Arabic joining and bidi work for scripts the registered fonts cover.

```json
{"id": "title", "type": "text", "text": "Hello שלום", "fontFamily": "Inter", "fallbackFamilies": ["Noto Sans Hebrew"],
 "fontSize": 40, "color": "#FFFFFF", "maxWidth": 600, "lineHeight": 48, "align": "center", "direction": "auto",
 "clusterAnimation": {"stagger": 0.04, "animations": [
   {"property": "opacity", "keyframes": [{"time": 0, "value": 0}, {"time": 0.3, "value": 1}]},
   {"property": "y", "keyframes": [{"time": 0, "value": 20, "easing": "easeOutCubic"}, {"time": 0.4, "value": 0}]}]}}
```

- `fallbackFamilies`: registered families tried in order for characters the primary font lacks. There is never a system fallback. A character no listed font covers is an error (exit 2) naming the code points.
- `maxWidth` wraps lines and sets the box width (otherwise the box is the widest line). A word wider than `maxWidth` is broken between grapheme clusters. `lineHeight` is in pixels for every line. `align`: `left` (default) | `center` | `right`. `direction`: `auto` (default, first strong character) | `ltr` | `rtl`.
- `clusterAnimation` applies template tracks (`x`, `y`, `scale`, `rotation`, `opacity`; values relative to each cluster) to every shaped cluster. Cluster `i` samples the template at `t − i·stagger`. Clusters are counted in visual order (top line first, left to right), also for RTL text, so Arabic/Hebrew words reveal from the left edge; use a reversed template if you need right-to-left reveal. A cluster is one grapheme, or a whole ligature (`ffi` animates as one).
- `letterSpacing` (pixels, may be negative) adds space after every glyph. `fontStyle: "italic"` uses an italic face registered under the family, else slants the outlines by about 14°.
- Rich text: use `runs` instead of `text`. Each run is `{text, color?, opacity?, fontFamily?, fontSize?, fontStyle?, letterSpacing?}`; unset fields inherit from the layer. Runs wrap and shape as one paragraph. Animate `runs[i].color` (color track) and `runs[i].opacity` (0..1), for example for karaoke captions:

```json
{"id": "cap", "type": "text", "fontFamily": "Inter", "fontSize": 48, "color": "#FFFFFF", "maxWidth": 900,
 "runs": [{"text": "Pernah "}, {"text": "dengar", "color": "#FFB547"}, {"text": " bisikan?", "fontStyle": "italic"}],
 "animations": [{"property": "runs[1].opacity", "keyframes": [{"time": 0, "value": 0.3}, {"time": 0.4, "value": 1}]}]}
```

- Measure text with the same shaping the renderer draws (JSON on stdout, pixels in the layer's layout box before anchor/transform):
  - `fluxframe measure comp.json --layer cap` measures an existing layer.
  - `fluxframe measure comp.json --text "Halo" --font Inter --size 48 [--max-width 900 --line-height 56 --letter-spacing 2 --italic]` measures ad-hoc text.
  - `fluxframe measure comp.json --batch lines.jsonl` takes one text-layer object per line (`text` or `runs`, `fontFamily`, `fontSize`, …) and prints one result per line.
  - Each result is `{width, height, ink: {left, top, right, bottom}, lines: [{text, left, width, baseline, ascent, descent}], clusters: [{text, line, x, width}]}`.
  - Only the composition's font assets are used.
- Not supported: per-run font weight (register bold as its own family), underline, justify, vertical text, text on path, tabs and other control characters, font features/variations, hyphenation. Details: docs/adr/0008-typography.md, docs/adr/0019-rich-text-and-measure.md.

- Asset paths are relative to the composition file and must stay inside its directory. Fonts must be registered; there is no system font fallback.
- Semantics and limits: docs/adr/0002-composition-v1-p0-semantics.md.

## 3D layers and camera (3D.1)
```json
"camera": {"y": 200, "targetX": 960, "targetY": 540, "fov": 45,
           "animations": [{"property": "x", "keyframes": [{"time": 0, "value": 400}, {"time": 6, "value": 1500, "easing": "easeInOutCubic"}]}]},
"layers": [
  {"id": "floor", "type": "rect", "threeD": true, "anchor": "center", "x": 960, "y": 800, "rotationX": 90,
   "width": 4000, "height": 4000, "color": "#1E293B"},
  {"id": "cube", "type": "group", "threeD": true, "preserve3d": true, "x": 960, "y": 540,
   "animations": [{"property": "rotationY", "keyframes": [{"time": 0, "value": 0}, {"time": 6, "value": 360}]}],
   "children": [
     {"id": "front", "type": "rect", "anchor": "center", "z": -100, "width": 200, "height": 200, "color": "#F97316"},
     {"id": "back", "type": "rect", "anchor": "center", "z": 100, "rotationY": 180, "width": 200, "height": 200, "color": "#FACC15"}]}
]
```
- **World and camera:**
  - World axes are x right, y down, z away from the viewer (pixels).
  - A layer with `"threeD": true` is a flat plane in that world. It uses `x`, `y`, `z`, `rotation` (about z), `rotationY`, `rotationX` (positive tilts the top away), `scale` and `anchor`, and it is seen through the `camera`.
  - Rotation order is X, then Y, then Z, like After Effects 3D layers (this is no compatibility claim).
  - **Default camera:** at the frame center, looking along +z with `fov` 40. Its distance is chosen so that `z: 0` appears at exactly 1:1. A 3D layer with no z or rotations looks the same as the 2D layer (tested).
- **`camera`:**
  - Fields: `x`, `y`, `z` (position), `targetX/Y/Z` (the point it looks at), `fov` (vertical, 1–170°) and `roll` (degrees, clockwise).
  - All of them are animatable with `camera.animations`. Moving `x`/`z` while the target stays put orbits around it; moving `z` toward the target dollies in.
  - It is only allowed when the scene has 3D layers.
- **`preserve3d` groups:** a 3D group with `"preserve3d": true` keeps its children in 3D, which is how you build boxes and card stacks. Its children are always 3D.
  - It cannot have effects, mask, clipPath, blendMode or motionBlur.
  - Its opacity multiplies into each child, so overlapping children are not composited as one layer.
- **2D groups flatten:** a 3D group without `preserve3d` is one plane with its 2D children drawn on it.
- **Where 3D layers may appear:** at the top level or inside a `preserve3d` group.
- **Draw order:** consecutive 3D layers (with the children of their `preserve3d` groups) are drawn far to near. Planes that do not cross are ordered by which side of each other they lie on, so a floor stays under the objects standing on it. Crossing planes fall back to their center depth and can show the wrong one in front; split them if that happens. 2D layers keep their place in the list (a 2D title after 3D layers stays on top).
- **`backfaceVisible: false`** hides a plane seen from behind. Use it for two-sided cards: put two layers at the same spot, one turned 180°.
- **Near plane:** the part of a plane closer than 5 % of the focal length (or behind the camera) is cut off, so a camera can fly over a large floor.
- **Other features:** effects, masks, text, images, video, motion blur and the raster cache all work on 3D layers. Motion blur also follows camera motion.
- **Limits:** there is no lighting, shadows or depth of field yet, and no solid objects (planned in 3D.2). `perspective` is for 2D `rotationY` only and is rejected on 3D layers.
- Details: docs/adr/0022-three-d-layers-and-camera.md.

## Solid objects and lights (3D.2)
```json
"lights": [
  {"type": "ambient", "intensity": 0.3},
  {"type": "directional", "direction": [0.4, 1, 0.5], "intensity": 0.9, "castShadow": true},
  {"type": "point", "color": "#60A5FA", "x": 1500, "y": 500, "z": 0, "range": 2000}
],
"layers": [
  {"id": "floor", "type": "mesh", "x": 960, "y": 800, "rotationX": 90,
   "shape": {"type": "plane", "width": 4000, "height": 4000}, "material": {"color": "#334155", "roughness": 0.9}},
  {"id": "ball", "type": "mesh", "x": 960, "y": 680, "shape": {"type": "sphere", "radius": 120},
   "material": {"color": "#E11D48", "roughness": 0.2}},
  {"id": "logo", "type": "mesh", "x": 960, "y": 300,
   "shape": {"type": "extrude", "text": "FLUX", "fontFamily": "Inter", "fontSize": 200, "depth": 40}}
]
```
- **`mesh` layers** are solid objects, always 3D (top level or in a `preserve3d` group).
  - Shapes: `box` (width, height, depth), `sphere` (radius, `segments` default 48), `cylinder` (radius, height, axis along y), `plane` (two-sided; `rotationX: 90` makes a floor) and `extrude`.
  - `extrude` takes either `d` (SVG path data, holes via `fillRule`) or `text` (one line in a font asset), pushed `depth` pixels along z.
  - The shape is centered on `x`, `y`, `z`; there is no `anchor`. `scale` also scales depth.
  - They use the same transforms, animations, camera, effects, motion blur and blend modes as other 3D layers.
- **`material`:**
  - `color` (default light gray);
  - `roughness` 0–1 (0 = sharp highlight, 1 = matte; default 0.5);
  - `emissive` (glows without light);
  - `faceColors` (box only: front, back, left, right, top, bottom).
- **`lights`** (up to 8) light meshes only. 3D.1 planes are not lit.
  - `ambient` lights everything evenly.
  - `directional` travels along `direction` (world axes: x right, y down, z away). With `castShadow: true`, meshes cast shadows on meshes. A `plane` mesh receives shadows but casts none, so a large floor does not blur them.
  - `point` sits at x, y, z and fades to 0 at `range`.
  - Without `lights`, meshes get a soft ambient plus a shadow-casting key light from the upper left front.
- **Rendering:**
  - Each mesh is rasterized on the CPU with its own depth buffer and 2×2 supersampling, then composited.
  - Meshes are ordered with planes the same way 3D layers are: a floor `plane` stays under the objects on it.
  - Two solids that interpenetrate can show the wrong one in front; keep them apart.
- **Speed:** a 1920×1080 scene with five meshes, shadows and a moving camera rendered 120 frames in 8.1 s end to end on an Apple-silicon Mac (one measurement, `/tmp` test scene; not a benchmark).
- **Not supported:** textures on meshes, bevels, glTF models, lit 3D.1 planes, depth of field.
- Details: docs/adr/0023-solid-meshes-and-lights.md.

## Symbols, rotationY, patterns, transparency, color emoji, preview (group C)

- **Symbols.** Define reusable layers once in `"symbols": {"figure": {...group...}}`, then place instances: `{"id": "hero", "type": "use", "symbol": "figure", "x": 200, "start": 3, "scaleX": -1, "overrides": {"shirt": {"color": "#22C55E"}, "hat": {"visible": false}, "badge/dot": {"opacity": 0.4}}}`.
  - An instance behaves like a group: transforms, timing, effects, blend and motion blur all apply.
  - Ids inside become `hero/<layer id>`.
  - Symbol animation times are relative to the instance `start`.
  - Overrides: `color`, `opacity`, `text`, `visible`; not on animated properties.
  - Instances count toward the 10 000-layer limit. Cycles are errors.
- **rotationY.** `"rotationY": 40, "perspective": 600` turns a layer about the vertical axis through its anchor, with perspective (default 1000 px; smaller is stronger). Animate it with a `rotationY` track for card flips or opening doors; use `anchor: "top-left"` on a door to hinge it on the left edge. The viewer always looks at the layer's vertical center, so the top and bottom edges converge alike whatever the anchor.
  - Past 90° you see the mirrored back.
  - Content at or behind the viewer is not drawn.
  - This is a 2D projection only: no depth sorting, no lighting.
- **Pattern fill.** `"fill": {"type": "pattern", "tile": "brick", "size": [24, 12], "offset": [0, 0]}`. `tile` is an `svg` or `image` asset, stretched to `size` and repeated. Animate `patternX` / `patternY` for a slow drift (an offset of one tile size equals no offset).
- **Transparent background.** `"background": "transparent"`, then `fluxframe frame` writes an RGBA PNG, and `fluxframe render -o out.mov` (ProRes 4444) or `-o out.webm` (VP9) writes video with alpha. H.264 MP4 has no alpha, so `render` to `.mp4` rejects it.
- **Color emoji.** Register a color font (COLR, sbix or CBDT, e.g. Noto Color Emoji) and list it in `fallbackFamilies`. Emoji keep their colors and still fade with opacity. There is no system fallback. Apple Color Emoji (~180 MB) exceeds the 64 MiB asset limit.
- **Preview.** `fluxframe preview comp.json` prints `http://127.0.0.1:8787/`. Open it to scrub and play. Saving the JSON or any asset file it uses (image, font, SVG, audio, video) reloads the page within about half a second, and errors are shown on the page. It is local only (127.0.0.1); use `--port 0` for a free port.
- Details: docs/adr/0020-production-needs-group-c.md.

## Rendering performance (M3)
- `--workers N` (1–64, default min(4, CPU threads)) renders frames on N threads. `--workers 1` is the serial reference path. Each thread has its own renderer, so assets are decoded once per worker. Frames go to FFmpeg strictly in order, at most `max_in_flight_frames` frame buffers exist at once (2×N, capped at 512 MiB), and the MP4 is byte-identical to `--workers 1`. Choose N from measurements on your own scenes (docs/PROGRESS.md, M3). More workers cost memory (one renderer, frame buffer and raster cache per worker) and stop helping once FFmpeg or memory bandwidth is the bottleneck.
- Effect layers (blur, shadow) are rendered only inside their content bounds. An effect subtree that does not change between frames (same device transform, opacity, sigmas and child state) is reused from a raster cache (128 MiB per worker). Output is identical with or without the cache.
- `--stats-json` timing fields: `draw_ms`, `readback_ms`, `encode_write_ms` (with workers > 1, draw/readback are summed over workers and `encode_write_ms` is time spent handing frames to FFmpeg), `pipeline_wall_ms`, `worker_setup_ms`, `encode_finish_ms`, `probe_ms`. Memory fields: `max_in_flight_frames`, `peak_in_flight_frames`, `frame_buffer_bound_bytes`, `offscreen_peak_bytes`, `raster_cache{hits, misses, not_stored, peak_bytes, limit_bytes_per_worker}`.

## Video layers (P2.4)
```json
"assets": {"clip": {"type": "video", "src": "assets/clip.mp4"}},
"layers": [{"id": "bg", "type": "video", "asset": "clip", "width": 1920, "height": 1080, "fit": "cover",
            "start": 2, "sourceStart": 0.5, "loop": false}]
```
- Fields: `asset`, `width`, `height`, `fit` (`contain` default | `cover` | `stretch`), `sourceStart` (source seconds shown at the layer's `start`, default 0), `loop` (default false: hold the last frame). Transforms, opacity, effects, blend, masks and motion blur work as for images.
- Timing: source time = `sourceStart + (t − start)`; frame = `floor(source time × fps)` using the file's average frame rate (variable frame rate is treated as constant).
- Containers: MP4/MOV, Matroska/WebM, AVI, with any codec your FFmpeg decodes. They are checked with ffprobe (`-count_frames` decodes the file once to count frames, so long files take a moment). The file is opened with the demuxer forced and only the `file` protocol allowed. FFmpeg converts frames to RGBA using the stream's color tags.
- Decoding: one FFmpeg process per video, shared by all workers. It decodes forward only (no seeking), so frame N is always the same image. A small ring of recent frames is kept (2 × workers + 2). Output is byte-identical for any `--workers`.
- The audio of video files is ignored; add it as an audio asset if needed. Max size 4096 px per side. `validate` and `frame` also need ffprobe/ffmpeg when videos are used. Details: docs/adr/0015-video-layers.md.

## Audio (M4)
```json
"assets": {"music": {"type": "audio", "src": "assets/music.mp3"}, "whoosh": {"type": "audio", "src": "assets/whoosh.wav"}},
"audio": [
  {"asset": "music", "gainDb": -12},
  {"asset": "whoosh", "start": 1.25, "trimStart": 0.1, "duration": 0.8}
]
```
- Track fields: `start` (composition seconds, default 0, must be before the end), `trimStart` (seconds skipped in the source, default 0), `duration` (maximum seconds played, default: until the source or the composition ends), `gainDb` (−60…24, default 0), `fadeIn` / `fadeOut` (seconds, linear; the fade-out ends where the clip stops playing: its `duration`, the source end or the composition end, whichever comes first; both must fit in that time). Up to 64 tracks.
- **Loudness.** `"loudness": {"target": -14, "truePeak": -1}` at the composition root normalizes the mix. Before encoding, FFmpeg's `loudnorm` filter measures the integrated loudness (EBU R128) and true peak of the mix. One linear gain is then applied to reach `target` (LUFS, −70…−5), but never so much that the true peak rises above `truePeak` (dBTP, −9…0, default −1). Then the output is quieter than the target and `render` prints a warning. There is no compressor or limiter, so the sound is not changed apart from its level. The ceiling holds exactly for PCM (.mov); AAC and Opus can overshoot it a little (+0.9 dB was measured on an abruptly gated sine). A silent mix gets no gain. `--stats-json` reports `audio.loudness` (measured values and gain). It needs at least one audio track.
- Output: AAC-LC 192 kb/s, 48 kHz stereo (MP4), 24-bit PCM (MOV) or Opus (WebM). Every source is resampled to 48 kHz stereo, and tracks are summed over silence. The mix is exactly `frames / fps` seconds long (rounded to the nearest sample): longer sources are cut and gaps are silent. `-shortest` is not used.
- Positions are converted to whole samples at 48 kHz, so a sound placed at 1.25 s starts at sample 60000 (tested). Tracks are summed without a limiter, so loud overlapping tracks can clip; lower `gainDb` if needed (`loudness` only scales the whole mix).
- Containers: WAV, MP3, FLAC, Ogg, M4A/MP4, AIFF, ADTS AAC (checked with ffprobe). The file is opened with that demuxer forced and only the `file` protocol allowed. An unreadable file or a `trimStart` past the end of the source fails with exit code 3. `fluxframe frame` ignores audio.
- Not supported: fades/envelopes, animated gain, looping, pitch/tempo changes, audio from video files with several streams (the first audio stream is used), sample-accurate sync beyond the 48 kHz grid.

## TypeScript SDK (M4)
`packages/sdk` contains typed builders and timing helpers that produce canonical JSON. The SDK does not render or sample animation; validate with `fluxframe validate`.
```ts
import { composition, group, rect, text, track, tween, sequence, stagger, repeat, Clip, toJSON } from "@fluxframe/sdk";
const pop = tween(0, 1, 0.4, "easeOutCubic");
const c = composition({ width: 1080, height: 1920, fps: 30, duration: 4, background: "#0F172A",
  layers: [rect("bg", { width: 1080, height: 1920, color: "#1E293B", animations: [track("opacity", pop)] })] });
process.stdout.write(toJSON(c));
```
Helpers (`sequence`, `repeat(…, yoyo)`, `stagger`, `reverse`, `parallel`) follow docs/timing-helpers.md and pass the shared contract cases bit-exactly. Requires Node ≥ 22.18 (runs `.ts` directly through type stripping); see packages/sdk/README.md.
