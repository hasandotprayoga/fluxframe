# ADR 0022 — 3D layers and camera (3D.1)

Status: accepted (2026-12-14). The owner approved 3D.1 + 3D.2 before the studio (docs/plans/3d.md). MOTION_GRAPHICS.md "Product positioning" is amended accordingly.

## Context
The owner's videos need 2.5D motion design: cards and photos in space, camera moves, flips, boxes, a floor. FluxFrame had only a 2D `rotationY` hack (ADR 0020). Constraints: deterministic CPU rendering, random access, JSON canonical, and the existing 2D features (text, effects, masks, cache) should keep working.

## Decisions
- **3D layers are planes.**
  - A layer with `threeD: true` (or any child of a `preserve3d` group) has a 4×4 local transform `T(x, y, z) · Rz(rotation) · Ry(rotationY) · Rx(rotationX) · S(scaleX, scaleY) · T(−anchor)` in a world with x right, y down, z away from the viewer.
  - Its content is drawn in its own 2D coordinates, so camera × world × local collapses to one 3×3 projective matrix per layer (f64 math, rounded once to Skia's f32 `Matrix`).
  - Everything the 2D renderer does (text, images, video, effects, masks, motion blur, raster cache) works unchanged. We do not use Skia's `M44`/`concat_44`: the 3×3 matrix gives the same pixels for planes and keeps bounds, cache keys and culling code shared.
- **Camera.**
  - A two-node camera: position, target, vertical `fov`, `roll`, all animatable.
  - The default camera stands at the frame center at distance `zoom = (height/2) / tan(fov/2)`, so `z = 0` is shown at 1:1 and a 3D layer without depth or rotations renders pixel-identical to its 2D version (tested).
  - The screen rows are `x_c + (W/2)/zoom · z_c`, `y_c + (H/2)/zoom · z_c` and `z_c / zoom`. Projective w is therefore the depth in units of the focal length.
- **Ordering (painter's algorithm without a depth buffer).** Consecutive 3D layers at the top level are expanded through their `preserve3d` groups and ordered back to front:
  - plane A goes before plane B if A lies entirely on the far side of B's plane, or B entirely on the camera side of A's plane;
  - remaining ties and cycles go by center depth (farther first), then by list order.
  - This is correct for planes that do not cross, which fixes the classic "large floor drawn over the object on it" failure of center-depth sorting (test `floor_is_drawn_before_an_object_standing_on_it`).
  - Crossing planes are not split.
  - Runs above 512 planes use center depth only, to bound the O(n²) cost.
- **2D layers keep their place.** A 2D layer between 3D layers splits the 3D run, as in After Effects. 3D layers are allowed only at the top level or inside `preserve3d` groups: a 2D group has no 3D space to give them.
- **`preserve3d` groups** are never composited themselves. Their opacity multiplies into each child (documented difference from 2D group opacity), and effects, mask, clipPath, blendMode and motionBlur are rejected on them.
- **Near plane.** A plane is cut by a clip polygon at w ≥ 0.05 (5 % of the focal length) in its local coordinates, so a camera can fly over a floor that reaches behind it. A plane entirely behind is skipped. Skia also handled the unclipped case correctly in a test render, but the explicit clip guarantees nothing from behind the camera can appear.
- **Back faces.** The front is the side a layer shows unrotated (normal +z). `backfaceVisible: false` skips a plane whose front faces away from the camera.
- **Motion blur** hashes the projected matrix and the ancestor opacity of each sample, so a static layer under a moving camera is blurred (mutation-tested).
- **2D `rotationY`** with `perspective` stays as it was for 2D layers. `perspective` is rejected on 3D layers.

## Consequences
- New schema: the layer fields `threeD`, `z`, `rotationX`, `backfaceVisible`, `preserve3d` (group/use); the root `camera`; and the track properties `z`, `rotationX` (layers) and `x, y, z, targetX/Y/Z, fov, roll` (camera).
- No depth buffer, lighting, shadows or depth of field. Solids with a z-buffer are 3D.2.
- Goldens: `three-d` fixture (floor, two-sided card, `preserve3d` cube, orbiting camera, 2D HUD).
