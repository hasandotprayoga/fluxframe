//! FluxFrame renderer — Skia CPU raster backend.
//!
//! Renders a [`CompiledScene`] frame by frame. Each frame is a pure function
//! of the scene and the frame index (random access; no state carried between
//! frames). Output pixels are tightly packed RGBA8888, unpremultiplied, sRGB.

use std::{
    io::Read,
    path::Path,
    time::{Duration, Instant},
};

use fluxframe_core::{Anchor, CompiledScene, FitMode, FrameSize, Limits, Node, NodeKind, Rgba8};
use skia_safe::{
    canvas::SrcRectConstraint,
    codec::{codecs::Decoder, jpeg_decoder, png_decoder},
    png_encoder, surfaces, AlphaType, Canvas, Codec, Color, ColorSpace, ColorType, Data,
    FilterMode, FontMgr, IPoint, IRect, Image, ImageInfo, Matrix, MipmapMode, Paint,
    Path as SkPath, Pixmap, Rect, RoundOut, SamplingOptions, Surface, Typeface,
};
use thiserror::Error;

mod cache;
pub use cache::CacheStats;
mod composite;
pub mod parallel;
mod text;
mod vector;
use vector::{
    build_path, draw_shape, draw_svg_nodes, fill_paint, layer_stroke_paint, prepare_svg, Geom,
    PreparedSvg,
};

/// Errors while preparing assets and resources (before any frame is drawn).
#[derive(Debug, Error)]
pub enum SetupError {
    /// Asset unreadable, undecodable or over budget (CLI exit code 3).
    #[error("{path}: {message}")]
    Asset { path: String, message: String },
    /// Content cannot be rendered with the given assets, e.g. missing glyphs (exit code 2).
    #[error("{path}: {message}")]
    Content { path: String, message: String },
    #[error("failed to allocate a {width}x{height} Skia raster surface")]
    SurfaceAllocation { width: u32, height: u32 },
}

/// Errors while rendering a frame.
#[derive(Debug, Error)]
pub enum RenderError {
    #[error("frame {frame} is out of range (frame count {frame_count})")]
    FrameOutOfRange { frame: u32, frame_count: u32 },
    #[error("frame buffer length {actual} does not match expected {expected}")]
    BufferSize { expected: usize, actual: usize },
    #[error("failed to read back pixels from the Skia surface")]
    Readback,
    #[error("PNG encoding failed")]
    PngEncode,
    #[error("failed to allocate a {width}x{height} offscreen surface")]
    OffscreenAllocation { width: i32, height: i32 },
    #[error("offscreen layers need {needed} bytes, over the {budget}-byte budget (reduce nesting of effects, masks, blend modes or group opacity)")]
    OffscreenBudget { needed: u64, budget: u64 },
}

/// Time spent in each stage of one frame.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FrameStats {
    /// Timeline evaluation and Skia drawing.
    pub draw: Duration,
    /// Surface readback into the caller's RGBA buffer.
    pub readback: Duration,
}

/// Serial CPU renderer owning one raster surface (one per worker in P1).
pub struct SkiaCpuRenderer {
    scene: CompiledScene,
    surface: Surface,
    images: Vec<Image>,
    /// Indexed like `scene.nodes`; `Some` only for text nodes.
    texts: Vec<Option<text::ShapedText>>,
    /// Indexed like `texts`; `Some((path, tight bounds))` only for path layers.
    paths: Vec<Option<(SkPath, Rect)>>,
    /// Indexed like `scene.svgs`.
    svgs: Vec<PreparedSvg>,
    /// Group clip and mask paths, indexed by node index.
    clips: Vec<Option<SkPath>>,
    masks: Vec<Option<SkPath>>,
    max_offscreen_bytes: u64,
    last_offscreen_peak: u64,
    cache: cache::RasterCache,
    cache_enabled: bool,
    /// Total decoded asset bytes accounted against the budget.
    decoded_asset_bytes: u64,
}

/// Explicit output layout: RGBA8888, unpremultiplied, sRGB. Never rely on the
/// platform-native N32 channel order (PRD §6.3).
fn output_image_info(size: FrameSize) -> ImageInfo {
    ImageInfo::new(
        (size.width() as i32, size.height() as i32),
        ColorType::RGBA8888,
        AlphaType::Unpremul,
        ColorSpace::new_srgb(),
    )
}

fn to_skia(c: Rgba8) -> Color {
    Color::from_argb(c.a, c.r, c.g, c.b)
}

fn read_capped(path: &Path, limit: u64, json_path: &str) -> Result<Vec<u8>, SetupError> {
    let err = |message: String| SetupError::Asset {
        path: json_path.to_owned(),
        message,
    };
    let file = std::fs::File::open(path)
        .map_err(|e| err(format!("cannot open {}: {e}", path.display())))?;
    let mut bytes = Vec::new();
    file.take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| err(format!("cannot read {}: {e}", path.display())))?;
    if bytes.len() as u64 > limit {
        return Err(err(format!("file exceeds {limit} bytes")));
    }
    Ok(bytes)
}

/// Image sampling used for all image draws: bilinear with linear mipmaps
/// (mipmaps are built once at load).
fn image_sampling() -> SamplingOptions {
    SamplingOptions::new(FilterMode::Linear, MipmapMode::Linear)
}

impl SkiaCpuRenderer {
    /// Decode all assets once, shape/measure text, allocate the raster surface.
    pub fn new(scene: CompiledScene, limits: &Limits) -> Result<Self, SetupError> {
        let mut decoded_asset_bytes: u64 = 0;
        let mut images = Vec::with_capacity(scene.images.len());
        for asset in &scene.images {
            let jp = format!("$.assets.{}.src", asset.id);
            let err = |message: String| SetupError::Asset {
                path: jp.clone(),
                message,
            };
            let bytes = read_capped(&asset.path, limits.max_asset_file_bytes, &jp)?;
            let decoders: [Decoder; 2] = [png_decoder::decoder(), jpeg_decoder::decoder()];
            let mut codec = Codec::from_data_with_decoders(Data::new_copy(&bytes), &decoders)
                .ok_or_else(|| err("unsupported or corrupt image (PNG and JPEG only)".into()))?;
            let dims = codec.dimensions();
            // Base level plus ~1/3 for mipmaps, checked before decoding.
            let base = u64::try_from(dims.width).unwrap_or(0)
                * u64::try_from(dims.height).unwrap_or(0)
                * 4;
            decoded_asset_bytes += base + base / 3;
            if decoded_asset_bytes > limits.max_decoded_asset_bytes {
                return Err(err(format!(
                    "decoded assets exceed budget of {} bytes",
                    limits.max_decoded_asset_bytes
                )));
            }
            // Decode to explicit premultiplied RGBA8888 sRGB (ICC profiles are
            // converted by Skia; EXIF orientation is applied by the codec).
            let info = ImageInfo::new(
                dims,
                ColorType::RGBA8888,
                AlphaType::Premul,
                ColorSpace::new_srgb(),
            );
            let image = codec
                .get_image(info, None)
                .map_err(|r| err(format!("image decode failed: {r:?}")))?;
            images.push(image.with_default_mipmaps().unwrap_or(image));
        }

        let font_mgr = FontMgr::new();
        let mut typefaces: Vec<Typeface> = Vec::with_capacity(scene.fonts.len());
        for asset in &scene.fonts {
            let jp = format!("$.assets.{}.src", asset.id);
            let bytes = read_capped(&asset.path, limits.max_asset_file_bytes, &jp)?;
            let tf = font_mgr
                .new_from_data(Data::new_copy(&bytes), None)
                .ok_or_else(|| SetupError::Asset {
                    path: jp.clone(),
                    message: "unsupported or corrupt font (TrueType/OpenType expected)".into(),
                })?;
            typefaces.push(tf);
        }

        // Shaped text indexed by `Node::index` (pre-order over the whole tree).
        let registered: Vec<(Typeface, &str)> = typefaces
            .iter()
            .zip(&scene.fonts)
            .map(|(tf, a)| (tf.clone(), a.family.as_str()))
            .collect();
        let collection = text::font_collection(&registered);
        let mut all_nodes: Vec<&Node> = Vec::with_capacity(scene.node_count);
        scene.visit(&mut |n| all_nodes.push(n));
        let mut texts: Vec<Option<text::ShapedText>> =
            (0..scene.node_count).map(|_| None).collect();
        for node in all_nodes {
            let NodeKind::Text {
                text: s,
                font,
                fallbacks,
                font_size,
                max_width,
                line_height,
                align,
                direction,
                ..
            } = &node.kind
            else {
                continue;
            };
            let family = |i: usize| scene.fonts.get(i).map(|a| a.family.as_str());
            let families: Vec<&str> = std::iter::once(*font)
                .chain(fallbacks.iter().copied())
                .filter_map(family)
                .collect();
            let shaped = text::shape(
                &collection,
                &text::TextOptions {
                    text: s,
                    families,
                    font_size: *font_size as f32,
                    max_width: max_width.map(|w| w as f32),
                    line_height: line_height.map(|h| h as f32),
                    align: *align,
                    direction: *direction,
                },
            )
            .map_err(|message| SetupError::Content {
                path: format!("{}.text", node.json_path),
                message,
            })?;
            if let Some(slot) = texts.get_mut(node.index) {
                *slot = Some(shaped);
            }
        }

        let mut paths: Vec<Option<(SkPath, Rect)>> = (0..scene.node_count).map(|_| None).collect();
        scene.visit(&mut |n| {
            if let NodeKind::Path {
                commands,
                fill_rule,
                ..
            } = &n.kind
            {
                let path = build_path(commands, *fill_rule);
                let bounds = path.compute_tight_bounds();
                if let Some(slot) = paths.get_mut(n.index) {
                    *slot = Some((path, bounds));
                }
            }
        });
        let svgs = scene.svgs.iter().map(|a| prepare_svg(&a.doc)).collect();
        let mut clips: Vec<Option<SkPath>> = (0..scene.node_count).map(|_| None).collect();
        let mut masks: Vec<Option<SkPath>> = (0..scene.node_count).map(|_| None).collect();
        scene.visit(&mut |n| {
            if let NodeKind::Group { clip, mask, .. } = &n.kind {
                if let (Some(c), Some(slot)) = (clip, clips.get_mut(n.index)) {
                    *slot = Some(build_path(&c.commands, c.fill_rule));
                }
                if let (Some(m), Some(slot)) = (mask, masks.get_mut(n.index)) {
                    *slot = Some(build_path(&m.path.commands, m.path.fill_rule));
                }
            }
        });

        let size = scene.size;
        let surface_info = ImageInfo::new(
            (size.width() as i32, size.height() as i32),
            ColorType::RGBA8888,
            AlphaType::Premul,
            ColorSpace::new_srgb(),
        );
        let surface =
            surfaces::raster(&surface_info, None, None).ok_or(SetupError::SurfaceAllocation {
                width: size.width(),
                height: size.height(),
            })?;

        Ok(Self {
            scene,
            surface,
            images,
            texts,
            paths,
            svgs,
            clips,
            masks,
            max_offscreen_bytes: limits.max_offscreen_bytes,
            last_offscreen_peak: 0,
            cache: cache::RasterCache::new(limits.max_raster_cache_bytes),
            cache_enabled: limits.max_raster_cache_bytes > 0,
            decoded_asset_bytes,
        })
    }

    /// Static raster cache counters since this renderer was created.
    pub fn cache_stats(&self) -> CacheStats {
        self.cache.stats
    }

    pub fn scene(&self) -> &CompiledScene {
        &self.scene
    }

    pub fn decoded_asset_bytes(&self) -> u64 {
        self.decoded_asset_bytes
    }

    /// Peak estimated offscreen bytes of the last rendered frame.
    pub fn last_offscreen_peak(&self) -> u64 {
        self.last_offscreen_peak
    }

    /// Render `frame` into `out` (length `width*height*4`, RGBA8888 unpremul sRGB).
    pub fn render_frame(&mut self, frame: u32, out: &mut [u8]) -> Result<FrameStats, RenderError> {
        let scene = &self.scene;
        if frame >= scene.frame_count {
            return Err(RenderError::FrameOutOfRange {
                frame,
                frame_count: scene.frame_count,
            });
        }
        let size = scene.size;
        if out.len() != size.rgba_byte_len() {
            return Err(RenderError::BufferSize {
                expected: size.rgba_byte_len(),
                actual: out.len(),
            });
        }
        let t0 = Instant::now();
        let t = scene.frame_time(frame);
        let canvas = self.surface.canvas();
        canvas.clear(to_skia(scene.background));

        let res = Resources {
            images: &self.images,
            texts: &self.texts,
            paths: &self.paths,
            svgs: &self.svgs,
            clips: &self.clips,
            masks: &self.masks,
        };
        let mut ctx = DrawCtx {
            budget: composite::Budget::new(self.max_offscreen_bytes),
            cache: &mut self.cache,
            cache_enabled: self.cache_enabled,
        };
        let base = canvas.save_count();
        let drawn = draw_nodes(canvas, &scene.nodes, frame, t, &res, &mut ctx);
        canvas.restore_to_count(base);
        self.last_offscreen_peak = ctx.budget.peak;
        drawn?;
        let t1 = Instant::now();

        let info = output_image_info(size);
        if !self
            .surface
            .read_pixels(&info, out, size.width() as usize * 4, (0, 0))
        {
            return Err(RenderError::Readback);
        }
        Ok(FrameStats {
            draw: t1 - t0,
            readback: t1.elapsed(),
        })
    }
}

/// Mutable per-frame drawing state.
struct DrawCtx<'c> {
    budget: composite::Budget,
    cache: &'c mut cache::RasterCache,
    cache_enabled: bool,
}

struct Resources<'a> {
    images: &'a [Image],
    texts: &'a [Option<text::ShapedText>],
    paths: &'a [Option<(SkPath, Rect)>],
    svgs: &'a [PreparedSvg],
    clips: &'a [Option<SkPath>],
    masks: &'a [Option<SkPath>],
}

/// Local box used for anchoring: (left, top, width, height). `None` only if
/// a text/path resource is missing (cannot happen after `new`).
fn anchor_box(node: &Node, res: &Resources) -> Option<(f32, f32, f32, f32)> {
    let text = res.texts.get(node.index).and_then(Option::as_ref);
    let path = res.paths.get(node.index).and_then(Option::as_ref);
    Some(match (&node.kind, text, path) {
        (NodeKind::Rect { width, height, .. }, ..)
        | (NodeKind::Image { width, height, .. }, ..)
        | (NodeKind::Ellipse { width, height, .. }, ..)
        | (NodeKind::Svg { width, height, .. }, ..) => (0.0, 0.0, *width as f32, *height as f32),
        (NodeKind::Text { .. }, Some(layout), _) => (0.0, 0.0, layout.width, layout.height),
        (NodeKind::Path { .. }, _, Some((_, b))) => (b.left, b.top, b.width(), b.height()),
        (NodeKind::Text { .. } | NodeKind::Path { .. }, ..) => return None,
        (NodeKind::Group { .. }, ..) => (0.0, 0.0, 0.0, 0.0), // groups have no anchor
    })
}

/// `translate(x, y) · rotate(rotation) · scale(sx, sy) · translate(-anchor)`.
fn node_matrix(node: &Node, st: &fluxframe_core::NodeState, res: &Resources) -> Matrix {
    let (bx, by, w, h) = anchor_box(node, res).unwrap_or_default();
    // Path `top-left` keeps the authored coordinates (origin 0,0).
    let (ax, ay) = match node.anchor {
        Anchor::TopLeft => (0.0, 0.0),
        Anchor::Center => (bx + w / 2.0, by + h / 2.0),
    };
    let mut m = Matrix::translate((st.x as f32, st.y as f32));
    if st.rotation != 0.0 {
        // Skia's positive angle is clockwise in y-down device space.
        m.pre_rotate(st.rotation as f32, None);
    }
    m.pre_scale((st.scale_x as f32, st.scale_y as f32), None);
    m.pre_translate((-ax, -ay));
    m
}

/// Maximum group nesting followed when computing bounds (deeper → unbounded).
const MAX_BOUNDS_DEPTH: u32 = 64;

/// Conservative bounds of everything `node` draws at time `t`, in its local
/// coordinates (after its own transform), before its own effects. `None`
/// means "unknown": the caller must not restrict the layer.
fn content_bounds(node: &Node, frame: u32, t: f64, res: &Resources, depth: u32) -> Option<Rect> {
    let stroke_pad = |s: &Option<fluxframe_core::Stroke>| match s {
        Some(s) => {
            let w = s.width.sample(t).max(0.0) as f32;
            // Miter joins reach miterLimit x w/2; square caps reach sqrt(2) x w/2.
            w / 2.0 * (s.miter_limit as f32).max(std::f32::consts::SQRT_2)
        }
        None => 0.0,
    };
    let (_, _, w, h) = anchor_box(node, res)?;
    match &node.kind {
        NodeKind::Rect { stroke, .. } | NodeKind::Ellipse { stroke, .. } => {
            let p = stroke_pad(stroke);
            Some(Rect::from_xywh(0.0, 0.0, w, h).with_outset((p, p)))
        }
        NodeKind::Path { stroke, .. } => {
            let (_, b) = res.paths.get(node.index).and_then(Option::as_ref)?;
            let p = stroke_pad(stroke);
            Some(b.with_outset((p, p)))
        }
        NodeKind::Image { .. } | NodeKind::Svg { .. } => Some(Rect::from_xywh(0.0, 0.0, w, h)),
        NodeKind::Text { cluster, .. } => {
            if cluster.is_some() {
                return None; // clusters move independently
            }
            res.texts
                .get(node.index)
                .and_then(Option::as_ref)
                .map(|s| s.ink)
        }
        NodeKind::Group { children, .. } => {
            if depth >= MAX_BOUNDS_DEPTH {
                return None;
            }
            let mut u = Rect::new_empty();
            for c in children {
                if !c.is_visible(frame) {
                    continue;
                }
                let st = c.state_at(t);
                if st.opacity <= 0.0 || st.scale_x <= 0.0 || st.scale_y <= 0.0 {
                    continue;
                }
                let pad: f32 = c.effects.iter().map(|e| e.padding(t) as f32).sum();
                let cb = content_bounds(c, frame, t, res, depth + 1)?.with_outset((pad, pad));
                let (mapped, _) = node_matrix(c, &st, res).map_rect(cb);
                u.join(mapped);
            }
            if let Some(clip) = res.clips.get(node.index).and_then(Option::as_ref) {
                if !u.intersect(clip.bounds()) {
                    return Some(Rect::new_empty());
                }
            }
            Some(u)
        }
    }
}

/// Bounds for `node`'s isolation layers in local coordinates: content
/// bounds outset by 2 device pixels (antialiasing), or `None` if unknown or
/// the matrix is degenerate.
fn layer_bounds(canvas: &Canvas, node: &Node, frame: u32, t: f64, res: &Resources) -> Option<Rect> {
    let b = content_bounds(node, frame, t, res, 0)?;
    let min_scale = canvas.local_to_device_as_3x3().min_scale();
    if min_scale.is_nan() || min_scale <= 1e-3 || !b.is_finite() {
        return None;
    }
    let aa = 2.0 / min_scale;
    Some(b.with_outset((aa, aa)))
}

/// Draw `nodes` back-to-front. Transform per node:
/// `translate(x, y) · rotate(rotation) · scale(s) · translate(-anchor)`.
fn draw_nodes(
    canvas: &Canvas,
    nodes: &[Node],
    frame: u32,
    t: f64,
    res: &Resources,
    ctx: &mut DrawCtx,
) -> Result<(), RenderError> {
    for node in nodes {
        // Visibility ranges are pre-intersected with ancestors at compile time.
        if !node.is_visible(frame) {
            continue;
        }
        let st = node.state_at(t);
        if st.opacity <= 0.0 || st.scale_x <= 0.0 || st.scale_y <= 0.0 {
            continue;
        }
        let Some((_, _, w, h)) = anchor_box(node, res) else {
            continue; // unreachable: text/path resources are built in new()
        };
        let opacity = st.opacity as f32;

        canvas.save();
        canvas.concat(&node_matrix(node, &st, res));
        if composite::cacheable(node) {
            match draw_cached(canvas, node, frame, t, opacity, res, ctx, w, h)? {
                Cached::Drawn => {
                    canvas.restore();
                    continue;
                }
                Cached::Fallback => {}
            }
        }
        let iso = if composite::needs_layer(node, opacity) {
            if canvas.device_clip_bounds().is_none() {
                canvas.restore(); // fully clipped: nothing to isolate or draw
                continue;
            }
            let mask_path = res.masks.get(node.index).and_then(Option::as_ref);
            let bounds = layer_bounds(canvas, node, frame, t, res);
            Some(composite::begin(
                canvas,
                node,
                mask_path,
                bounds,
                t,
                opacity,
                true,
                &mut ctx.budget,
            )?)
        } else {
            None
        };
        // Inside an isolation layer the content is drawn opaque; the layer applies opacity.
        let opacity = if iso.is_some() { 1.0 } else { opacity };
        draw_content(canvas, node, frame, t, opacity, res, ctx, w, h)?;
        if let Some(iso) = iso {
            composite::end(canvas, iso, &mut ctx.budget)?;
        }
        canvas.restore();
    }
    Ok(())
}

/// Draw `node`'s own content in its local coordinates (no transform, no
/// isolation): shapes, images, text, or a group's children.
#[allow(clippy::too_many_arguments)]
fn draw_content(
    canvas: &Canvas,
    node: &Node,
    frame: u32,
    t: f64,
    opacity: f32,
    res: &Resources,
    ctx: &mut DrawCtx,
    w: f32,
    h: f32,
) -> Result<(), RenderError> {
    let text = res.texts.get(node.index).and_then(Option::as_ref);
    let path = res.paths.get(node.index).and_then(Option::as_ref);
    let mut paint = Paint::default();
    paint.set_anti_alias(true);
    match &node.kind {
        NodeKind::Rect {
            corner_radius,
            fill,
            stroke,
            ..
        } => {
            let geom = Geom::rounded_rect(w, h, corner_radius.sample(t) as f32);
            draw_shape(
                canvas,
                &geom,
                opacity,
                |o| fill.as_ref().and_then(|f| fill_paint(f, o)),
                |o| stroke.as_ref().and_then(|s| layer_stroke_paint(s, t, o)),
            );
        }
        NodeKind::Ellipse { fill, stroke, .. } => {
            let geom = Geom::Oval(Rect::from_xywh(0.0, 0.0, w, h));
            draw_shape(
                canvas,
                &geom,
                opacity,
                |o| fill.as_ref().and_then(|f| fill_paint(f, o)),
                |o| stroke.as_ref().and_then(|s| layer_stroke_paint(s, t, o)),
            );
        }
        NodeKind::Path { fill, stroke, .. } => {
            if let Some((geom, _)) = path {
                draw_shape(
                    canvas,
                    &Geom::Path(geom),
                    opacity,
                    |o| fill.as_ref().and_then(|f| fill_paint(f, o)),
                    |o| stroke.as_ref().and_then(|s| layer_stroke_paint(s, t, o)),
                );
            }
        }
        NodeKind::Svg { asset, fit, .. } => {
            if let Some(svg) = res.svgs.get(*asset) {
                let [vx, vy, vw, vh] = svg.view_box;
                let (src, dst) = fit_rects(*fit, vw, vh, w, h);
                canvas.clip_rect(Rect::from_xywh(0.0, 0.0, w, h), None, true);
                if opacity < 1.0 {
                    canvas.save_layer_alpha_f(None, opacity);
                }
                canvas.translate((dst.left, dst.top));
                canvas.scale((dst.width() / src.width(), dst.height() / src.height()));
                canvas.translate((-(vx + src.left), -(vy + src.top)));
                draw_svg_nodes(canvas, &svg.nodes);
                if opacity < 1.0 {
                    canvas.restore();
                }
            }
        }
        NodeKind::Image { asset, fit, .. } => {
            if let Some(image) = res.images.get(*asset) {
                paint.set_alpha_f(opacity);
                let (iw, ih) = (image.width() as f32, image.height() as f32);
                let (src, dst) = fit_rects(*fit, iw, ih, w, h);
                canvas.draw_image_rect_with_sampling_options(
                    image,
                    Some((&src, SrcRectConstraint::Strict)),
                    dst,
                    image_sampling(),
                    &paint,
                );
            }
        }
        NodeKind::Text { color, cluster, .. } => {
            if let Some(shaped) = text {
                paint.set_color(to_skia(*color));
                let base_alpha = f32::from(color.a) / 255.0 * opacity;
                paint.set_alpha_f(base_alpha);
                match cluster {
                    None => shaped.draw(canvas, &paint),
                    Some(anim) => {
                        for (i, c) in shaped.clusters.iter().enumerate() {
                            let cs = anim.state(i, t);
                            if cs.opacity <= 0.0 || cs.scale <= 0.0 {
                                continue;
                            }
                            paint.set_alpha_f(base_alpha * cs.opacity as f32);
                            let p = c.center();
                            canvas.save();
                            canvas.translate((p.x + cs.dx as f32, p.y + cs.dy as f32));
                            if cs.rotation != 0.0 {
                                canvas.rotate(cs.rotation as f32, None);
                            }
                            canvas.scale((cs.scale as f32, cs.scale as f32));
                            canvas.translate((-p.x, -p.y));
                            shaped.draw_cluster(canvas, c, &paint);
                            canvas.restore();
                        }
                    }
                }
            }
        }
        NodeKind::Group { children, .. } => {
            // Opacity < 1 was handled by the isolation layer above.
            let clip = res.clips.get(node.index).and_then(Option::as_ref);
            if let Some(c) = clip {
                canvas.save();
                canvas.clip_path(c, None, true);
            }
            draw_nodes(canvas, children, frame, t, res, ctx)?;
            if clip.is_some() {
                canvas.restore();
            }
        }
    }
    Ok(())
}

enum Cached {
    Drawn,
    Fallback,
}

/// Draw an effect node through its offscreen filter layer, reusing the cached
/// image when the subtree signature is unchanged. `Fallback` if the content
/// bounds are unknown (the caller then uses the regular layer path).
#[allow(clippy::too_many_arguments)]
fn draw_cached(
    canvas: &Canvas,
    node: &Node,
    frame: u32,
    t: f64,
    opacity: f32,
    res: &Resources,
    ctx: &mut DrawCtx,
    w: f32,
    h: f32,
) -> Result<Cached, RenderError> {
    let Some(clip) = canvas.device_clip_bounds() else {
        return Ok(Cached::Drawn); // fully clipped
    };
    let Some(bounds) = layer_bounds(canvas, node, frame, t, res) else {
        return Ok(Cached::Fallback);
    };
    let pad: f32 = node.effects.iter().map(|e| e.padding(t) as f32).sum();
    let m = canvas.local_to_device_as_3x3();
    let (dev, _) = m.map_rect(bounds.with_outset((pad, pad)));
    let dev: IRect = RoundOut::round_out(&dev);
    let Some(region) = IRect::intersect(&dev, &clip) else {
        return Ok(Cached::Drawn);
    };
    let sig = cache::signature(node, frame, t, opacity, &m, region);
    let (image, origin) = match ctx.cache.get(node.index, sig) {
        Some(hit) => hit,
        None => {
            let bytes = region.width() as u64 * region.height() as u64 * 4;
            ctx.budget.charge_bytes(bytes)?;
            let mut surface = surfaces::raster_n32_premul((region.width(), region.height()))
                .ok_or(RenderError::OffscreenAllocation {
                    width: region.width(),
                    height: region.height(),
                })?;
            {
                let c = surface.canvas();
                c.translate((-region.left as f32, -region.top as f32));
                c.concat(&m);
                // Opacity is applied inside (same rounding as the layer path);
                // the blend mode is applied at the blit.
                let iso = composite::begin(
                    c,
                    node,
                    None,
                    Some(bounds),
                    t,
                    opacity,
                    false,
                    &mut ctx.budget,
                )?;
                draw_content(c, node, frame, t, 1.0, res, ctx, w, h)?;
                composite::end(c, iso, &mut ctx.budget)?;
            }
            ctx.budget.release_bytes(bytes);
            let image = surface.image_snapshot();
            let origin = IPoint::new(region.left, region.top);
            if ctx.cache_enabled {
                ctx.cache.insert(node.index, sig, image.clone(), origin);
            }
            (image, origin)
        }
    };
    let mut p = Paint::default();
    p.set_blend_mode(composite::sk_blend(node.blend));
    canvas.save();
    canvas.reset_matrix();
    canvas.draw_image(&image, (origin.x as f32, origin.y as f32), Some(&p));
    canvas.restore();
    Ok(Cached::Drawn)
}

/// Source and destination rectangles for drawing an `iw`x`ih` image into a
/// `w`x`h` local box. `contain` letterboxes (centered), `cover` center-crops
/// the source, `stretch` ignores aspect ratio.
pub fn fit_rects(fit: FitMode, iw: f32, ih: f32, w: f32, h: f32) -> (Rect, Rect) {
    let full_src = Rect::from_xywh(0.0, 0.0, iw, ih);
    match fit {
        FitMode::Stretch => (full_src, Rect::from_xywh(0.0, 0.0, w, h)),
        FitMode::Contain => {
            let s = (w / iw).min(h / ih);
            let (dw, dh) = (iw * s, ih * s);
            (
                full_src,
                Rect::from_xywh((w - dw) / 2.0, (h - dh) / 2.0, dw, dh),
            )
        }
        FitMode::Cover => {
            let s = (w / iw).max(h / ih);
            let (sw, sh) = (w / s, h / s);
            (
                Rect::from_xywh((iw - sw) / 2.0, (ih - sh) / 2.0, sw, sh),
                Rect::from_xywh(0.0, 0.0, w, h),
            )
        }
    }
}

/// Encode tightly packed RGBA8888 unpremultiplied sRGB pixels as PNG.
/// Deterministic: no timestamps or text chunks.
pub fn encode_png(size: FrameSize, rgba: &[u8]) -> Result<Vec<u8>, RenderError> {
    if rgba.len() != size.rgba_byte_len() {
        return Err(RenderError::BufferSize {
            expected: size.rgba_byte_len(),
            actual: rgba.len(),
        });
    }
    let info = output_image_info(size);
    // Pixmap requires a mutable slice; copy (snapshot path only, not per video frame).
    let mut pixels = rgba.to_vec();
    let pixmap = Pixmap::new(&info, &mut pixels, size.width() as usize * 4).ok_or(
        RenderError::BufferSize {
            expected: size.rgba_byte_len(),
            actual: rgba.len(),
        },
    )?;
    let mut out = Vec::new();
    if !png_encoder::encode(&pixmap, &mut out, &png_encoder::Options::default()) {
        return Err(RenderError::PngEncode);
    }
    Ok(out)
}
