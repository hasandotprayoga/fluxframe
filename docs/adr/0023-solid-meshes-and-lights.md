# ADR 0023 — Solid meshes and lights (3D.2)

Status: accepted (2026-12-14). Scope approved by the owner (docs/plans/3d.md, option B minimal).

## Context
3D.1 planes cannot show solid objects: extruded logos and text, boxes, spheres, cylinders with light and shadow. The constraints still apply:
- deterministic CPU rendering and random access;
- no GPU requirement;
- minimal dependencies;
- JSON canonical, validated in Rust.

## Decisions
- **A `mesh` layer type.** It is always a 3D layer, centered on its origin, with no anchor. `scale` also scales depth.
  - Geometry is built once at setup in the renderer: box (six faces, for `faceColors`), UV sphere, cylinder, two-sided plane, and `extrude`.
  - `extrude` flattens a Skia path, from path data or from the glyph outlines of the existing shaping. It triangulates the caps with **lyon_tessellation** (MIT/Apache-2.0; it adds lyon_path, lyon_geom, euclid, arrayvec, num-traits, float_next_after and libm, all MIT or MIT/Apache).
  - Side walls face out of the filled area. A point-in-path test decides this, so holes, fill rules and overlapping glyphs work.
  - Smooth side normals are used below a 35° corner angle.
  - Limit: 400,000 triangles per mesh; segments 3–256.
- **Rasterizer.** It is our own code, serial and in f64 for geometry. For each mesh:
  1. Transform with the 3D.1 camera.
  2. Cull back faces (planes are two-sided).
  3. Clip at the same near plane as 3D.1 (w ≥ 0.05).
  4. Rasterize into a 2×2 supersampled depth/triangle-id buffer covering only the mesh's device bounds.
  5. Shade once per pixel per distinct triangle, perspective-correct, then average the samples.
  - The result is a premultiplied image drawn in device space and composited like any layer: opacity, effects, blend mode and motion blur. Motion-blur samples always re-render a mesh, because lights and shadows make the hash incomplete.
  - Memory is charged to the offscreen budget: 8 bytes per sample plus 4 per pixel.
- **Lighting** is in linear light, with sRGB in and out.
  - `ambient` adds a flat term.
  - `directional` and `point` add a Lambert diffuse term and a Blinn-Phong highlight from `roughness`: shininess 2–256, strength 0.5·(1−r)²; roughness 1 gives no highlight.
  - Point lights fade linearly to 0 at `range`.
  - `emissive` is added unlit.
  - Without `lights`, defaults apply: ambient 0.35 and a 0.9 key light from the upper left front with shadows.
  - These are no physically based materials and match no other tool.
- **Shadows.**
  - Each `castShadow` directional light gets an orthographic depth map over all visible meshes at the frame time. Its size is twice the larger frame side, clamped to 256–2048.
  - Lookups use 3×3 PCF, normal offset and slope bias.
  - Maps are cached per frame time and rebuilt for motion-blur samples.
  - Only meshes cast and receive shadows. 3D.1 planes do neither.
  - `plane` meshes receive but do not cast. A 9000 px floor in the map made the texels about 4 px wide and smeared every shadow; this was found while making the sample film.
- **Ordering.** Meshes join the 3D.1 painter ordering through the corners of their bounding box.
  - A `plane` mesh is flat and orders by its side test, so floors work.
  - Two solids that overlap in depth fall back to center depth.
  - There is no shared depth buffer across layers, because each layer must stay separately composited for effects and blend modes.

## Consequences
- New schema:
  - root `lights`;
  - the layer type `mesh` with `shape` and `material`;
  - the defs `meshShape`, `material` and `light`.
- 3D.1 change: the uniform `scale` now scales z in 3D transforms. Before, a scaled `preserve3d` box of planes flattened. The existing goldens did not change.
- **Gate evidence:** tests and fixtures as listed in PROGRESS.md; macOS goldens; Linux goldens through CI.
- **Speed:** measured once on one scene at 1920×1080 (PROGRESS.md). There is no speed claim against other tools.
- **Not supported:**
  - textures;
  - bevels;
  - glTF (3D.3);
  - lit planes;
  - depth of field;
  - shadows from point lights.
