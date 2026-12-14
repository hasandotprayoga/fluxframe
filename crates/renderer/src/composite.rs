//! Isolated compositing: clip → effects → mask → opacity → blend.
//!
//! Layer stack for a node that needs isolation (docs/adr/0007-compositing.md):
//! ```text
//! [mask]    L1 paint(alpha = opacity, blend)        // composites into parent
//!             L2 paint(image filter = effects)      // only with effects
//!               clip, content
//!             restore L2                             // effects applied
//!             L3 paint(blend = DstIn), mask path     // multiplies L1 by mask
//!             restore L3
//!           restore L1
//! [no mask] L  paint(alpha, blend, image filter), clip, content, restore
//! ```
//! Every layer is charged against a per-frame budget before it is allocated.

use fluxframe_core::{BlendMode, BlurQuality, Effect, Mask, Node, NodeKind};
use skia_safe::{
    canvas::SaveLayerRec, image_filters, BlendMode as SkBlend, Canvas, ColorSpace, FilterMode,
    ImageFilter, Matrix, MipmapMode, Paint, Path, SamplingOptions, TileMode,
};
use skia_safe::{IRect, Rect, RoundOut};

use skia_safe::image_filters::CropRect;

use crate::{vector::color4f, RenderError};

/// Live offscreen bytes for one frame. The estimate per layer is the device
/// clip bounds outset by the effect padding (mapped through the current
/// matrix), times 4 bytes per pixel. Layers with an image filter are charged
/// [`FILTER_SURFACES`] times: the layer plus up to two filter result surfaces
/// alive during filter evaluation.
pub(crate) struct Budget {
    pub live: u64,
    pub peak: u64,
    pub max: u64,
}

impl Budget {
    pub fn new(max: u64) -> Self {
        Self {
            live: 0,
            peak: 0,
            max,
        }
    }

    fn charge(
        &mut self,
        canvas: &Canvas,
        bounds: Option<&Rect>,
        pad_local: f32,
        surfaces: u64,
    ) -> Result<u64, RenderError> {
        let Some(clip) = canvas.device_clip_bounds() else {
            return Ok(0);
        };
        let m = canvas.local_to_device_as_3x3();
        let pad = (f64::from(pad_local) * f64::from(m.max_scale().max(0.0))).ceil();
        // The layer is the content bounds (when known) clipped to the device
        // clip; Skia may extend it by the filter's input requirement (pad).
        let area = match bounds {
            Some(b) => {
                let (d, _) = m.map_rect(b);
                let d: IRect = RoundOut::round_out(&d);
                match IRect::intersect(&d, &clip) {
                    Some(r) => r,
                    None => return Ok(0),
                }
            }
            None => clip,
        };
        let w = f64::from(area.width()) + 2.0 * pad;
        let h = f64::from(area.height()) + 2.0 * pad;
        let bytes = ((w * h * 4.0).min(u64::MAX as f64) as u64).saturating_mul(surfaces);
        let live = self.live.saturating_add(bytes);
        if live > self.max {
            return Err(RenderError::OffscreenBudget {
                needed: live,
                budget: self.max,
            });
        }
        self.live = live;
        self.peak = self.peak.max(live);
        Ok(bytes)
    }

    /// Charge `surfaces` 4-byte-per-pixel layers over `bounds` (local
    /// coordinates, clipped to the device clip; `None` = the whole clip).
    pub fn charge_layer(
        &mut self,
        canvas: &Canvas,
        bounds: Option<&Rect>,
        surfaces: u64,
    ) -> Result<u64, RenderError> {
        self.charge(canvas, bounds, 0.0, surfaces)
    }

    /// Charge a known byte count (offscreen surfaces outside `save_layer`).
    pub fn charge_bytes(&mut self, bytes: u64) -> Result<(), RenderError> {
        let live = self.live.saturating_add(bytes);
        if live > self.max {
            return Err(RenderError::OffscreenBudget {
                needed: live,
                budget: self.max,
            });
        }
        self.live = live;
        self.peak = self.peak.max(live);
        Ok(())
    }

    pub fn release_bytes(&mut self, bytes: u64) {
        self.release(bytes);
    }

    fn release(&mut self, bytes: u64) {
        self.live = self.live.saturating_sub(bytes);
    }
}

/// Whether `node` must be drawn into an isolated layer. Leaf opacity alone
/// does not need one (it is folded into the paints).
/// Surfaces charged for a layer that evaluates an image filter.
pub(crate) const FILTER_SURFACES: u64 = 3;

pub(crate) fn needs_layer(node: &Node, opacity: f32) -> bool {
    let group = match &node.kind {
        NodeKind::Group { mask, .. } => opacity < 1.0 || mask.is_some(),
        _ => false,
    };
    group || !node.effects.is_empty() || node.blend != BlendMode::Normal
}

/// Nodes drawn through the offscreen effect path (and the raster cache):
/// effects present, no mask.
pub(crate) fn cacheable(node: &Node) -> bool {
    let masked = matches!(&node.kind, NodeKind::Group { mask: Some(_), .. });
    !node.effects.is_empty() && !masked
}

pub(crate) fn sk_blend(b: BlendMode) -> SkBlend {
    match b {
        BlendMode::Normal => SkBlend::SrcOver,
        BlendMode::Multiply => SkBlend::Multiply,
        BlendMode::Screen => SkBlend::Screen,
        BlendMode::Add => SkBlend::Plus,
    }
}

/// Blur of `input` (the source when `None`) at `sigma`, downsampled by `k`
/// when the quality asks for it.
fn blur(sigma: f32, k: Option<f64>, input: Option<ImageFilter>) -> Option<ImageFilter> {
    let Some(k) = k.map(|k| k as f32) else {
        return image_filters::blur(
            (sigma, sigma),
            TileMode::Decal,
            input,
            CropRect::NO_CROP_RECT,
        );
    };
    let linear = SamplingOptions::new(FilterMode::Linear, MipmapMode::None);
    let down = image_filters::matrix_transform(&Matrix::scale((1.0 / k, 1.0 / k)), linear, input);
    let s = sigma / k;
    let small = image_filters::blur((s, s), TileMode::Decal, down, CropRect::NO_CROP_RECT);
    image_filters::matrix_transform(&Matrix::scale((k, k)), linear, small)
}

/// Effects chained in list order (each takes the previous result as input).
fn effect_filter(effects: &[Effect], t: f64, quality: BlurQuality) -> Option<ImageFilter> {
    let mut f: Option<ImageFilter> = None;
    for e in effects {
        let sigma = e.sigma().sample(t).max(0.0);
        let s = sigma as f32;
        let k = quality.factor(sigma);
        let next = match e {
            Effect::Blur { .. } if s <= 0.0 => None, // identity
            Effect::Blur { .. } => blur(s, k, f.clone()),
            Effect::Shadow { dx, dy, color, .. } if k.is_some() => {
                // Shadow from the downsampled blur, then the input on top
                // (what `drop_shadow` does in one step at full resolution).
                let shadow = image_filters::drop_shadow_only(
                    (*dx as f32, *dy as f32),
                    (0.0, 0.0),
                    color4f(*color),
                    None::<ColorSpace>,
                    blur(s, k, f.clone()),
                    CropRect::NO_CROP_RECT,
                );
                image_filters::merge([shadow, f.clone()], CropRect::NO_CROP_RECT)
            }
            Effect::Shadow { dx, dy, color, .. } => image_filters::drop_shadow(
                (*dx as f32, *dy as f32),
                (s, s),
                color4f(*color),
                None::<ColorSpace>,
                f.clone(),
                CropRect::NO_CROP_RECT,
            ),
        };
        if next.is_some() {
            f = next;
        }
    }
    f
}

fn layer_rec(bounds: Option<&Rect>) -> SaveLayerRec<'_> {
    match bounds {
        Some(r) => SaveLayerRec::default().bounds(r),
        None => SaveLayerRec::default(),
    }
}

pub(crate) struct Isolation<'a> {
    effects_bytes: Option<u64>,
    outer_bytes: u64,
    mask: Option<(&'a Mask, &'a Path)>,
    /// Bounds of the outer layer (content + effect padding), if known.
    outer_bounds: Option<Rect>,
}

/// Open the layers for `node`. `mask_path` is the prepared Skia path of the
/// group mask, if any.
#[allow(clippy::too_many_arguments)]
pub(crate) fn begin<'a>(
    canvas: &Canvas,
    node: &'a Node,
    mask_path: Option<&'a Path>,
    content: Option<Rect>,
    t: f64,
    opacity: f32,
    apply_blend: bool,
    quality: BlurQuality,
    budget: &mut Budget,
) -> Result<Isolation<'a>, RenderError> {
    let filter = effect_filter(&node.effects, t, quality);
    let pad: f32 = node
        .effects
        .iter()
        .map(|e| e.padding(t, quality) as f32)
        .sum();
    let mask = match (&node.kind, mask_path) {
        (NodeKind::Group { mask: Some(m), .. }, Some(p)) => Some((m, p)),
        _ => None,
    };
    // Layers are restricted to the content: outside it they would hold only
    // transparent pixels, which every supported blend mode leaves unchanged.
    let padded = content.map(|c| c.with_outset((pad, pad)));
    let mut outer = Paint::default();
    outer.set_alpha_f(opacity);
    if apply_blend {
        outer.set_blend_mode(sk_blend(node.blend));
    }
    if mask.is_some() {
        let outer_bytes = budget.charge(canvas, padded.as_ref(), 0.0, 1)?;
        canvas.save_layer(&layer_rec(padded.as_ref()).paint(&outer));
        let mut effects_bytes = None;
        if let Some(f) = filter {
            effects_bytes = Some(budget.charge(canvas, content.as_ref(), pad, FILTER_SURFACES)?);
            let mut p = Paint::default();
            p.set_image_filter(f);
            canvas.save_layer(&layer_rec(content.as_ref()).paint(&p));
        }
        Ok(Isolation {
            effects_bytes,
            outer_bytes,
            mask,
            outer_bounds: padded,
        })
    } else {
        let outer_bytes = if filter.is_some() {
            budget.charge(canvas, content.as_ref(), pad, FILTER_SURFACES)?
        } else {
            budget.charge(canvas, content.as_ref(), 0.0, 1)?
        };
        outer.set_image_filter(filter);
        // With a filter on the layer paint, the bounds are its input (content).
        canvas.save_layer(&layer_rec(content.as_ref()).paint(&outer));
        Ok(Isolation {
            effects_bytes: None,
            outer_bytes,
            mask,
            outer_bounds: padded,
        })
    }
}

/// Close the layers opened by [`begin`], applying the mask in between.
pub(crate) fn end(canvas: &Canvas, iso: Isolation, budget: &mut Budget) -> Result<(), RenderError> {
    if let Some(bytes) = iso.effects_bytes {
        canvas.restore();
        budget.release(bytes);
    }
    if let Some((mask, path)) = iso.mask {
        // The mask layer covers the whole outer layer: outside the path it is
        // transparent, so DstIn clears the group there.
        let bytes = budget.charge(canvas, iso.outer_bounds.as_ref(), 0.0, 1)?;
        let mut dst_in = Paint::default();
        dst_in.set_blend_mode(SkBlend::DstIn);
        canvas.save_layer(&layer_rec(iso.outer_bounds.as_ref()).paint(&dst_in));
        let mut p = Paint::default();
        p.set_anti_alias(true);
        p.set_alpha_f(mask.opacity as f32);
        canvas.draw_path(path, &p);
        canvas.restore();
        budget.release(bytes);
    }
    canvas.restore();
    budget.release(iso.outer_bytes);
    Ok(())
}
