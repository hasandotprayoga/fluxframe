# ADR 0024 — Effects of projective 3D layers rendered in plane space

Status: accepted (2026-12-15). Requested by the owner after the 3D blur fix (`video-generator/docs/fluxframe-blur-3d.md`, option 2).

## Context
- A node with effects (and no mask) under a projective matrix (a 3D layer off the z=0 plane, or a camera that is not facing the plane straight on) was rendered in device space.
- The raster cache key contained the full device matrix, so a moving camera missed the cache every frame.
- Skia already applies image filters under perspective in a scaled local layer space and projects the result, so the blur was already resampled once.

## Decision
- In `draw_cached`, if the device matrix has perspective, the node's content and effects are rendered into an affine offscreen in the node's own local space, at `scale` pixels per local unit. The image is then drawn through the perspective matrix with linear filtering. Mipmaps are used only where some part of the plane is drawn more than 2× smaller.
- `scale` is the largest local-to-device scale over the padded bounds (singular values of the projective Jacobian at the corners), rounded **up** to a quarter octave. Small camera moves keep the same image.
- Opacity is applied at the blit, not inside the image.
- The cache signature for these images holds the scale, the local region, the subtree state and the effect parameters, plus a domain flag. It does not hold the camera, the node's own transform or the opacity.
- **Fallback to the device-space path** in any of these cases:
  - the padded bounds reach behind the viewer;
  - the offscreen would exceed 8192 px on a side;
  - the offscreen would exceed twice the device clip area.
- Affine matrices, including 3D layers at z=0 seen straight on, keep the device-space path. Their output is unchanged and stays crisp.

## Consequences
- With a moving camera, a static blurred 3D layer is blurred once per scale step instead of every frame. A fading one is also blurred only once.
- Images are resampled onto the device grid. Against a 2D layer scaled to the same size, edges differ by at most 12/255 on about 1 % of the pixels (half-pixel softening). This is tested with a tolerance (`plane_space_effects_match_a_scaled_2d_layer`).
- The cache-on and cache-off paths stay pixel-identical, because both render through the same plane-space image.
- An effect on a group whose children animate is still re-rendered every frame. This is correct: the image changes. Authors should put shadows and blurs on static parts where possible.
