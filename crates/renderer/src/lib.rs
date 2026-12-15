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

use fluxframe_core::{
    Anchor, BlurQuality, Camera, CompiledScene, Fill, FitMode, FrameSize, Limits, MotionBlur, Node,
    NodeKind, NodeState, ParticleShape, PatternTile, Rgba8, VideoError, VideoInfo, VideoSource,
    MAX_DIMENSION,
};
use skia_safe::{
    canvas::{SaveLayerFlags, SaveLayerRec, SrcRectConstraint},
    codec::{codecs::Decoder, jpeg_decoder, png_decoder},
    images, png_encoder, surfaces, AlphaType, Canvas, Codec, Color, ColorSpace, ColorType, Data,
    FilterMode, FontMgr, IPoint, IRect, Image, ImageInfo, Matrix, MipmapMode, Paint,
    Path as SkPath, PictureRecorder, Pixmap, Rect, RoundOut, SamplingOptions, Shader, Surface,
    TileMode, Typeface,
};
use thiserror::Error;

mod cache;
pub use cache::CacheStats;
mod composite;
pub mod parallel;
mod raster;
mod solid;
mod text;
mod three;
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
    #[error("{0}")]
    Video(#[from] VideoError),
    #[error("video frame {index} of asset {asset} has the wrong size")]
    VideoFrame { asset: usize, index: u64 },
}

/// Time spent in each stage of one frame.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FrameStats {
    /// Timeline evaluation and Skia drawing.
    pub draw: Duration,
    /// Surface readback into the caller's RGBA buffer.
    pub readback: Duration,
}

/// Text layout metrics (`SkiaCpuRenderer::text_metrics`), in pixels of the
/// layer's layout box.
#[derive(Debug, Clone, PartialEq)]
pub struct TextMetrics {
    /// Layout box: `maxWidth` when set, else the intrinsic width (ceil).
    pub width: f32,
    pub height: f32,
    /// Union of glyph outline bounds `[left, top, right, bottom]` (zeros if
    /// no glyph has ink).
    pub ink: [f32; 4],
    pub lines: Vec<LineMetrics>,
    /// Grapheme clusters in visual order (lines top to bottom, left to right).
    pub clusters: Vec<ClusterMetrics>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LineMetrics {
    pub text: String,
    pub left: f32,
    pub width: f32,
    /// Baseline y from the top of the box; ascent/descent are positive.
    pub baseline: f32,
    pub ascent: f32,
    pub descent: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ClusterMetrics {
    pub text: String,
    pub line: usize,
    /// Left edge and advance (including letter spacing).
    pub x: f32,
    pub width: f32,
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
    /// Pattern fill tile shaders (offset 0), indexed by node index.
    patterns: Vec<Option<Shader>>,
    /// Triangle meshes of mesh layers, indexed by node index.
    meshes: Vec<Option<solid::Geometry>>,
    max_offscreen_bytes: u64,
    last_offscreen_peak: u64,
    cache: cache::RasterCache,
    cache_enabled: bool,
    /// Total decoded asset bytes accounted against the budget.
    decoded_asset_bytes: u64,
    videos: VideoFrames,
}

/// Video decoding state of one renderer: the source and, per asset, the
/// last frame turned into a Skia image (reused while the index is unchanged).
struct VideoFrames {
    source: Option<Box<dyn VideoSource>>,
    infos: Vec<VideoInfo>,
    last: Vec<Option<(u64, Image)>>,
}

impl VideoFrames {
    fn image(&mut self, asset: usize, index: u64) -> Result<Option<&Image>, RenderError> {
        let (Some(source), Some(info)) = (self.source.as_mut(), self.infos.get(asset)) else {
            return Ok(None);
        };
        let Some(slot) = self.last.get_mut(asset) else {
            return Ok(None);
        };
        if !matches!(slot, Some((i, _)) if *i == index) {
            let px = source.frame(asset, index)?;
            if px.len() != info.rgba_bytes() {
                return Err(RenderError::VideoFrame { asset, index });
            }
            let ii = ImageInfo::new(
                (info.width as i32, info.height as i32),
                ColorType::RGBA8888,
                AlphaType::Unpremul,
                None,
            );
            let image = images::raster_from_data(&ii, Data::new_copy(px), info.width as usize * 4)
                .ok_or(RenderError::VideoFrame { asset, index })?;
            *slot = Some((index, image));
        }
        Ok(slot.as_ref().map(|(_, img)| img))
    }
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
    /// Scenes with video layers need [`Self::with_videos`].
    pub fn new(scene: CompiledScene, limits: &Limits) -> Result<Self, SetupError> {
        Self::with_videos(scene, limits, None)
    }

    /// Like [`Self::new`], with a decoder for the scene's video assets.
    pub fn with_videos(
        scene: CompiledScene,
        limits: &Limits,
        videos: Option<Box<dyn VideoSource>>,
    ) -> Result<Self, SetupError> {
        let mut infos = Vec::with_capacity(scene.videos.len());
        for (i, asset) in scene.videos.iter().enumerate() {
            let jp = format!("$.assets.{}.src", asset.id);
            let Some(src) = videos.as_ref() else {
                return Err(SetupError::Asset {
                    path: jp,
                    message: VideoError::NoDecoder.to_string(),
                });
            };
            let info = src.info(i).ok_or_else(|| SetupError::Asset {
                path: jp.clone(),
                message: "the video decoder has no information for this asset".into(),
            })?;
            if info.width == 0
                || info.height == 0
                || info.width > MAX_DIMENSION
                || info.height > MAX_DIMENSION
                || info.frame_count == 0
            {
                return Err(SetupError::Asset {
                    path: jp,
                    message: format!(
                        "video is {}x{} with {} frames (need 1..={MAX_DIMENSION} px per side and at least one frame)",
                        info.width, info.height, info.frame_count
                    ),
                });
            }
            infos.push(info);
        }
        let videos = VideoFrames {
            last: vec![None; infos.len()],
            source: videos,
            infos,
        };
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
                spans,
                fallbacks,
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
            let span_options = spans
                .iter()
                .map(|sp| text::SpanOptions {
                    text: &sp.text,
                    families: std::iter::once(sp.font)
                        .chain(fallbacks.iter().copied())
                        .filter_map(family)
                        .collect(),
                    font_size: sp.font_size as f32,
                    italic: sp.italic,
                    letter_spacing: sp.letter_spacing as f32,
                })
                .collect();
            let shaped = text::shape(
                &collection,
                &text::TextOptions {
                    spans: span_options,
                    max_width: max_width.map(|w| w as f32),
                    line_height: line_height.map(|h| h as f32),
                    align: *align,
                    direction: *direction,
                },
            )
            .map_err(|message| SetupError::Content {
                path: format!("{}.text", node.json_path),
                message: format!("text layer {:?}: {message}", node.id),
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
        let svgs: Vec<PreparedSvg> = scene.svgs.iter().map(|a| prepare_svg(&a.doc)).collect();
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

        let mut patterns: Vec<Option<Shader>> = (0..scene.node_count).map(|_| None).collect();
        scene.visit(&mut |n| {
            let fill = match &n.kind {
                NodeKind::Rect { fill, .. }
                | NodeKind::Ellipse { fill, .. }
                | NodeKind::Path { fill, .. } => fill.as_ref(),
                _ => None,
            };
            if let (Some(Fill::Pattern { tile, size, .. }), Some(slot)) =
                (fill, patterns.get_mut(n.index))
            {
                *slot = pattern_shader(*tile, *size, &images, &svgs);
            }
        });

        // Mesh geometry (3D.2), with extrusion outlines from path data or
        // shaped text.
        let mut meshes: Vec<Option<solid::Geometry>> =
            (0..scene.node_count).map(|_| None).collect();
        let mut mesh_nodes: Vec<&Node> = Vec::new();
        scene.visit(&mut |n| {
            if matches!(n.kind, NodeKind::Mesh { .. }) {
                mesh_nodes.push(n);
            }
        });
        for node in mesh_nodes {
            let NodeKind::Mesh { shape, .. } = &node.kind else {
                continue;
            };
            let shape_path = format!("{}.shape", node.json_path);
            let content_err = |message: String| SetupError::Content {
                path: shape_path.clone(),
                message: format!("mesh layer {:?}: {message}", node.id),
            };
            let outline = match shape {
                fluxframe_core::MeshShape::Extrude { source, .. } => Some(match source {
                    fluxframe_core::ExtrudeSource::Path(p) => build_path(&p.commands, p.fill_rule),
                    fluxframe_core::ExtrudeSource::Text {
                        text: s,
                        font,
                        size,
                        letter_spacing,
                    } => {
                        let family = scene
                            .fonts
                            .get(*font)
                            .map(|a| a.family.as_str())
                            .ok_or_else(|| content_err("unknown font".into()))?;
                        let shaped = text::shape(
                            &collection,
                            &text::TextOptions {
                                spans: vec![text::SpanOptions {
                                    text: s,
                                    families: vec![family],
                                    font_size: *size as f32,
                                    italic: false,
                                    letter_spacing: *letter_spacing as f32,
                                }],
                                max_width: None,
                                line_height: None,
                                align: fluxframe_core::TextAlign::Left,
                                direction: fluxframe_core::TextDirection::Ltr,
                            },
                        )
                        .map_err(content_err)?;
                        shaped.outline()
                    }
                }),
                _ => None,
            };
            let geom = solid::build(shape, outline.as_ref()).map_err(content_err)?;
            if let Some(slot) = meshes.get_mut(node.index) {
                *slot = Some(geom);
            }
        }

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
            patterns,
            meshes,
            max_offscreen_bytes: limits.max_offscreen_bytes,
            last_offscreen_peak: 0,
            cache: cache::RasterCache::new(limits.max_raster_cache_bytes),
            cache_enabled: limits.max_raster_cache_bytes > 0,
            decoded_asset_bytes,
            videos,
        })
    }

    /// Static raster cache counters since this renderer was created.
    pub fn cache_stats(&self) -> CacheStats {
        self.cache.stats
    }

    pub fn scene(&self) -> &CompiledScene {
        &self.scene
    }

    /// Layout metrics of text layer `layer_id`, from the same shaping that is
    /// drawn. Coordinates are in the layer's layout box (before anchor and
    /// transform). `None` if no text layer has that id.
    pub fn text_metrics(&self, layer_id: &str) -> Option<TextMetrics> {
        let mut found = None;
        self.scene.visit(&mut |n| {
            if found.is_none() && n.id == layer_id && matches!(n.kind, NodeKind::Text { .. }) {
                found = Some(n);
            }
        });
        let node = found?;
        let NodeKind::Text { text, .. } = &node.kind else {
            return None;
        };
        let shaped = self.texts.get(node.index)?.as_ref()?;
        let slice = |(a, b): (usize, usize)| text.get(a..b).unwrap_or_default().to_string();
        let ink = if shaped.ink.is_empty() {
            [0.0; 4]
        } else {
            [
                shaped.ink.left,
                shaped.ink.top,
                shaped.ink.right,
                shaped.ink.bottom,
            ]
        };
        Some(TextMetrics {
            width: shaped.width,
            height: shaped.height,
            ink,
            lines: shaped
                .lines
                .iter()
                .map(|l| LineMetrics {
                    text: slice(l.text_range).trim_end_matches('\n').to_string(),
                    left: l.left,
                    width: l.width,
                    baseline: l.baseline,
                    ascent: l.ascent,
                    descent: l.descent,
                })
                .collect(),
            clusters: shaped
                .clusters
                .iter()
                .map(|c| ClusterMetrics {
                    text: slice(c.text_range),
                    line: c.line,
                    x: c.x,
                    width: c.advance,
                })
                .collect(),
        })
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
            patterns: &self.patterns,
            meshes: &self.meshes,
            blur: scene.blur_quality,
        };
        let mut ctx = DrawCtx {
            scene,
            shadows: None,
            budget: composite::Budget::new(self.max_offscreen_bytes),
            cache: &mut self.cache,
            cache_enabled: self.cache_enabled,
            in_motion_blur: false,
            videos: &mut self.videos,
        };
        let base = canvas.save_count();
        let drawn = draw_scene(canvas, scene, frame, t, &res, &mut ctx);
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
    scene: &'c CompiledScene,
    /// Shadow maps of the scene lights at one time (`f64::to_bits`), built
    /// on first use by a mesh.
    shadows: Option<(u64, Vec<Option<raster::ShadowMap>>)>,
    budget: composite::Budget,
    cache: &'c mut cache::RasterCache,
    cache_enabled: bool,
    /// Drawing the samples of a motion-blurred node.
    in_motion_blur: bool,
    videos: &'c mut VideoFrames,
}

struct Resources<'a> {
    images: &'a [Image],
    texts: &'a [Option<text::ShapedText>],
    paths: &'a [Option<(SkPath, Rect)>],
    svgs: &'a [PreparedSvg],
    clips: &'a [Option<SkPath>],
    masks: &'a [Option<SkPath>],
    patterns: &'a [Option<Shader>],
    meshes: &'a [Option<solid::Geometry>],
    blur: BlurQuality,
}

/// Repeating shader of a pattern tile drawn stretched into `size` (offset 0).
/// SVG tiles are recorded as a picture (vector, rasterized by Skia at draw
/// scale); image tiles sample with mipmaps like image layers.
fn pattern_shader(
    tile: PatternTile,
    size: [f64; 2],
    images: &[Image],
    svgs: &[PreparedSvg],
) -> Option<Shader> {
    let [w, h] = size.map(|v| v as f32);
    let repeat = (TileMode::Repeat, TileMode::Repeat);
    match tile {
        PatternTile::Image(i) => {
            let image = images.get(i)?;
            let m = Matrix::scale((w / image.width() as f32, h / image.height() as f32));
            image.to_shader(repeat, image_sampling(), Some(&m))
        }
        PatternTile::Svg(i) => {
            let svg = svgs.get(i)?;
            let [vx, vy, vw, vh] = svg.view_box;
            let bounds = Rect::from_wh(w, h);
            let mut rec = PictureRecorder::new();
            let c = rec.begin_recording(bounds, false);
            c.scale((w / vw, h / vh));
            c.translate((-vx, -vy));
            draw_svg_nodes(c, &svg.nodes);
            let picture = rec.finish_recording_as_picture(Some(&bounds))?;
            Some(picture.to_shader(repeat, FilterMode::Linear, None, Some(&bounds)))
        }
    }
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
        | (NodeKind::Svg { width, height, .. }, ..)
        | (NodeKind::Video { width, height, .. }, ..) => (0.0, 0.0, *width as f32, *height as f32),
        (NodeKind::Text { .. }, Some(layout), _) => (0.0, 0.0, layout.width, layout.height),
        (NodeKind::Path { .. }, _, Some((_, b))) => (b.left, b.top, b.width(), b.height()),
        (NodeKind::Text { .. } | NodeKind::Path { .. }, ..) => return None,
        // Groups and particle systems have no anchor box.
        // Meshes are centered on their origin.
        (NodeKind::Group { .. } | NodeKind::Particles(_) | NodeKind::Mesh { .. }, ..) => {
            (0.0, 0.0, 0.0, 0.0)
        }
    })
}

/// `translate(x, y) · rotate(rotation) · project(rotationY) · scale(sx, sy) ·
/// translate(-anchor)`. `project` turns the plane about its vertical axis
/// and divides by the depth seen from `perspective` pixels away:
/// `X = x·cos θ / w`, `Y = y / w`, `w = 1 + x·sin θ / d`.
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
    if st.rotation_y != 0.0 {
        let (sin, cos) = st.rotation_y.to_radians().sin_cos();
        let d = st.perspective.max(1.0);
        // The hinge is the vertical axis through the anchor, but the viewer
        // looks at the layer's vertical center: both horizontal edges
        // converge, whatever the anchor (a top-left anchored door narrows at
        // the top and the bottom alike).
        let cy = (by + h / 2.0 - ay) * st.scale_y as f32;
        m.pre_translate((0.0, cy));
        m.pre_concat(&Matrix::new_all(
            cos as f32,
            0.0,
            0.0,
            0.0,
            1.0,
            0.0,
            (sin / d) as f32,
            0.0,
            1.0,
        ));
        m.pre_translate((0.0, -cy));
    }
    m.pre_scale((st.scale_x as f32, st.scale_y as f32), None);
    m.pre_translate((-ax, -ay));
    m
}

/// Smallest projective depth `w` accepted for any content corner; content at
/// or behind the viewer (|x| ≥ perspective on the far side) is not drawn.
const MIN_PERSPECTIVE_W: f32 = 0.05;

/// True if a corner of `local` (content bounds) is at or behind the viewer.
fn behind_viewer(m: &Matrix, local: Rect) -> bool {
    m.has_perspective()
        && [
            (local.left, local.top),
            (local.right, local.top),
            (local.left, local.bottom),
            (local.right, local.bottom),
        ]
        .iter()
        .any(|&(x, y)| {
            m.persp_x() * x + m.persp_y() * y + m[skia_safe::matrix::Member::Persp2]
                < MIN_PERSPECTIVE_W
        })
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
        NodeKind::Image { .. } | NodeKind::Svg { .. } | NodeKind::Video { .. } => {
            Some(Rect::from_xywh(0.0, 0.0, w, h))
        }
        NodeKind::Particles(_) => None, // particles fly anywhere
        NodeKind::Mesh { .. } => None,  // drawn in device space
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
                if st.is_invisible() {
                    continue;
                }
                let pad: f32 = c
                    .effects
                    .iter()
                    .map(|e| e.padding(t, res.blur) as f32)
                    .sum();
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
    let aa = aa_outset(&canvas.local_to_device_as_3x3(), b)?;
    Some(b.with_outset((aa, aa)))
}

/// Local-space outset that covers 2 device pixels of antialiasing everywhere
/// in `local` under `m`, or `None` if `m` is degenerate there (or `local` is
/// not finite). Affine matrices use `min_scale`; projective ones (3D layers
/// off the z=0 plane, where Skia's `min_scale` is undefined) use the smallest
/// singular value of the map's Jacobian at the corners of `local`.
fn aa_outset(m: &Matrix, local: Rect) -> Option<f32> {
    if !local.is_finite() {
        return None;
    }
    let min_scale = if m.has_perspective() {
        if behind_viewer(m, local) {
            return None;
        }
        projective_scales(m, local).0
    } else {
        m.min_scale()
    };
    if min_scale.is_nan() || min_scale <= 1e-3 {
        return None;
    }
    Some(2.0 / min_scale)
}

/// Smallest and largest local-to-device scale of the projective map `m`
/// over the corners of `r`. Every corner must be in front of the viewer
/// (`behind_viewer`).
fn projective_scales(m: &Matrix, r: Rect) -> (f32, f32) {
    use skia_safe::matrix::Member;
    let [a, b, c, d, e, f, g, h, i] = [
        Member::ScaleX,
        Member::SkewX,
        Member::TransX,
        Member::SkewY,
        Member::ScaleY,
        Member::TransY,
        Member::Persp0,
        Member::Persp1,
        Member::Persp2,
    ]
    .map(|k| f64::from(m[k]));
    let corner = |x: f64, y: f64| {
        let (u, v, w) = (a * x + b * y + c, d * x + e * y + f, g * x + h * y + i);
        let w2 = w * w;
        // Singular values of the Jacobian of (u/w, v/w) with respect to (x, y).
        let (j00, j01) = ((a * w - u * g) / w2, (b * w - u * h) / w2);
        let (j10, j11) = ((d * w - v * g) / w2, (e * w - v * h) / w2);
        let s = j00 * j00 + j01 * j01 + j10 * j10 + j11 * j11;
        let det = j00 * j11 - j01 * j10;
        let root = (s * s - 4.0 * det * det).max(0.0).sqrt();
        (
            ((s - root) / 2.0).max(0.0).sqrt(),
            ((s + root) / 2.0).max(0.0).sqrt(),
        )
    };
    let (l, t, rt, bt) = (
        f64::from(r.left),
        f64::from(r.top),
        f64::from(r.right),
        f64::from(r.bottom),
    );
    let (lo, hi) = [corner(l, t), corner(rt, t), corner(l, bt), corner(rt, bt)]
        .into_iter()
        .fold((f64::INFINITY, 0.0_f64), |(lo, hi), (a, b)| {
            (lo.min(a), hi.max(b))
        });
    (lo as f32, hi as f32)
}

/// Where a 3D layer sits: the scene camera and its `preserve3d` ancestors
/// (outermost first). 2D layers have no `Space`.
struct Space<'a> {
    camera: &'a Camera,
    size: (f64, f64),
    chain: Vec<&'a Node>,
}

/// A placed 3D layer: projective matrix, ancestor opacity, front facing.
struct Placed {
    matrix: Matrix,
    opacity: f32,
    front: bool,
}

impl Space<'_> {
    fn view(&self, t: f64) -> three::View {
        let cam = self.camera.state_at(t, self.size.1);
        three::View::new(&cam, self.size.0, self.size.1)
    }

    /// World transform of `node` (state `st`) at `t` and the product of its
    /// ancestors' opacities; `None` if an ancestor is invisible.
    fn world(
        &self,
        node: &Node,
        st: &NodeState,
        t: f64,
        res: &Resources,
    ) -> Option<(three::Mat4, f64)> {
        let mut world = three::Mat4::IDENTITY;
        let mut opacity = 1.0;
        for a in &self.chain {
            let sa = a.state_at(t);
            if sa.is_invisible() {
                return None;
            }
            world = world.mul(&three::layer_transform(&sa, (0.0, 0.0)));
            opacity *= sa.opacity;
        }
        let anchor = node_anchor(node, res);
        Some((world.mul(&three::layer_transform(st, anchor)), opacity))
    }

    fn place(&self, node: &Node, st: &NodeState, t: f64, res: &Resources) -> Option<Placed> {
        let (world, opacity) = self.world(node, st, t, res)?;
        let view = self.view(t);
        Some(Placed {
            matrix: view.project(&world),
            opacity: opacity as f32,
            front: view.front_facing(&world),
        })
    }
}

/// Anchor point of `node` in its local coordinates.
fn node_anchor(node: &Node, res: &Resources) -> (f64, f64) {
    let (bx, by, w, h) = anchor_box(node, res).unwrap_or_default();
    match node.anchor {
        Anchor::TopLeft => (0.0, 0.0),
        Anchor::Center => (f64::from(bx + w / 2.0), f64::from(by + h / 2.0)),
    }
}

/// Matrix, extra opacity and visibility of `node` at `t`: the 2D node
/// matrix, or the camera projection for 3D layers. `None` = draw nothing.
fn placement(
    node: &Node,
    st: &NodeState,
    t: f64,
    res: &Resources,
    space: Option<&Space>,
) -> Option<(Matrix, f32)> {
    match space {
        None => Some((node_matrix(node, st, res), 1.0)),
        Some(sp) => {
            let p = sp.place(node, st, t, res)?;
            (p.front || node.backface_visible).then_some((p.matrix, p.opacity))
        }
    }
}

/// Draw the top-level layers. Consecutive 3D layers (with the children of
/// their `preserve3d` groups) are drawn far to near by camera depth; 2D
/// layers keep their place in the list.
fn draw_scene(
    canvas: &Canvas,
    scene: &CompiledScene,
    frame: u32,
    t: f64,
    res: &Resources,
    ctx: &mut DrawCtx,
) -> Result<(), RenderError> {
    let size = (
        f64::from(scene.size.width()),
        f64::from(scene.size.height()),
    );
    let nodes = &scene.nodes;
    let mut i = 0;
    while i < nodes.len() {
        if !nodes[i].three_d {
            draw_one(canvas, &nodes[i], frame, t, res, ctx, None)?;
            i += 1;
            continue;
        }
        let end = nodes[i..]
            .iter()
            .position(|n| !n.three_d)
            .map_or(nodes.len(), |k| i + k);
        let mut items: Vec<(&Node, Space)> = Vec::new();
        let mut planes: Vec<three::SortPlane> = Vec::new();
        let view = Space {
            camera: &scene.camera,
            size,
            chain: Vec::new(),
        }
        .view(t);
        for n in &nodes[i..end] {
            collect_3d(n, Vec::new(), frame, &mut |node, chain| {
                let space = Space {
                    camera: &scene.camera,
                    size,
                    chain,
                };
                let st = node.state_at(t);
                if let Some((world, _)) = space.world(node, &st, t, res) {
                    let item = match res.meshes.get(node.index).and_then(Option::as_ref) {
                        Some(g) => three::SortPlane::solid(&view, &world, g.min, g.max),
                        None => {
                            let (bx, by, w, h) = anchor_box(node, res).unwrap_or_default();
                            let b = (f64::from(bx), f64::from(by), f64::from(w), f64::from(h));
                            three::SortPlane::new(&view, &world, b)
                        }
                    };
                    planes.push(item);
                    items.push((node, space));
                }
            });
        }
        for k in three::paint_order(&planes, view.camera_position()) {
            let (node, space) = &items[k];
            draw_one(canvas, node, frame, t, res, ctx, Some(space))?;
        }
        i = end;
    }
    Ok(())
}

/// Visit the 3D leaves of `node` (expanding `preserve3d` groups) with their
/// `preserve3d` ancestors (outermost first).
fn collect_3d<'a>(
    node: &'a Node,
    chain: Vec<&'a Node>,
    frame: u32,
    f: &mut dyn FnMut(&'a Node, Vec<&'a Node>),
) {
    if !node.is_visible(frame) {
        return;
    }
    match &node.kind {
        NodeKind::Group { children, .. } if node.preserve_3d => {
            let mut next = chain;
            next.push(node);
            for c in children {
                collect_3d(c, next.clone(), frame, f);
            }
        }
        _ => f(node, chain),
    }
}

/// Draw one top-level or child node, with motion blur if it has one.
fn draw_one(
    canvas: &Canvas,
    node: &Node,
    frame: u32,
    t: f64,
    res: &Resources,
    ctx: &mut DrawCtx,
    space: Option<&Space>,
) -> Result<(), RenderError> {
    if !node.is_visible(frame) {
        return Ok(());
    }
    match &node.motion_blur {
        Some(mb) if !ctx.in_motion_blur => {
            draw_motion_blurred(canvas, node, mb, frame, t, res, ctx, space)
        }
        _ => draw_node(canvas, node, frame, t, res, ctx, space),
    }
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
    // Visibility ranges are pre-intersected with ancestors at compile time.
    // Nested motion blur inside a blurred subtree is ignored (`draw_one`):
    // the outer samples already cover it.
    for node in nodes {
        draw_one(canvas, node, frame, t, res, ctx, None)?;
    }
    Ok(())
}

/// Draw one visible node at time `t`: transform, cache or isolation, content.
fn draw_node(
    canvas: &Canvas,
    node: &Node,
    frame: u32,
    t: f64,
    res: &Resources,
    ctx: &mut DrawCtx,
    space: Option<&Space>,
) -> Result<(), RenderError> {
    let st = node.state_at(t);
    if st.is_invisible() {
        return Ok(());
    }
    if matches!(node.kind, NodeKind::Mesh { .. }) {
        return draw_mesh(canvas, node, &st, t, res, ctx, space);
    }
    let Some((_, _, w, h)) = anchor_box(node, res) else {
        return Ok(()); // unreachable: text/path resources are built in new()
    };
    let Some((matrix, extra)) = placement(node, &st, t, res, space) else {
        return Ok(()); // hidden back face or invisible ancestor
    };
    let opacity = st.opacity as f32 * extra;
    if opacity <= 0.0 {
        return Ok(());
    }
    let mut near: Option<Vec<(f32, f32)>> = None;

    if matrix.has_perspective() {
        let local = content_bounds(node, frame, t, res, 0);
        if space.is_none() {
            if local.is_some_and(|b| behind_viewer(&matrix, b)) {
                return Ok(());
            }
        } else if let Some(b) = local {
            // 3D: keep the part in front of the near plane.
            match three::near_clip(&matrix, b, MIN_PERSPECTIVE_W) {
                None => {}
                Some(poly) if poly.len() < 3 => return Ok(()),
                Some(poly) => near = Some(poly),
            }
        }
    }
    canvas.save();
    canvas.concat(&matrix);
    if let Some(poly) = &near {
        let pts: Vec<skia_safe::Point> = poly.iter().map(|&p| p.into()).collect();
        canvas.clip_path(&SkPath::polygon(&pts, true, None, None), None, true);
    }
    if composite::cacheable(node) {
        match draw_cached(canvas, node, frame, t, opacity, res, ctx, w, h)? {
            Cached::Drawn => {
                canvas.restore();
                return Ok(());
            }
            Cached::Fallback => {}
        }
    }
    let iso = if composite::needs_layer(node, opacity) {
        if canvas.device_clip_bounds().is_none() {
            canvas.restore(); // fully clipped: nothing to isolate or draw
            return Ok(());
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
            res.blur,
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
    Ok(())
}

/// Draw a mesh layer: rasterized with the scene lights in device space,
/// then composited like any layer (opacity, effects, blend mode).
fn draw_mesh(
    canvas: &Canvas,
    node: &Node,
    st: &NodeState,
    t: f64,
    res: &Resources,
    ctx: &mut DrawCtx,
    space: Option<&Space>,
) -> Result<(), RenderError> {
    let (Some(space), NodeKind::Mesh { material, .. }) = (space, &node.kind) else {
        return Ok(()); // meshes are always 3D layers
    };
    let Some(geom) = res.meshes.get(node.index).and_then(Option::as_ref) else {
        return Ok(());
    };
    let Some((world, extra)) = space.world(node, st, t, res) else {
        return Ok(());
    };
    let opacity = (st.opacity * extra) as f32;
    if opacity <= 0.0 {
        return Ok(());
    }
    let Some(clip) = canvas.device_clip_bounds() else {
        return Ok(());
    };
    let device = canvas.local_to_device_as_3x3();
    if device.has_perspective() {
        return Ok(()); // meshes are drawn by the top-level scene only
    }
    let view = space.view(t);
    let shadows = shadow_maps(ctx, space, t, res)?;
    let lighting = raster::Lighting {
        lights: &ctx.scene.lights,
        shadows: &shadows,
    };
    let result = raster::render(
        geom,
        &world,
        &view,
        material,
        &lighting,
        &device,
        clip,
        &mut ctx.budget,
    );
    ctx.shadows = Some((t.to_bits(), shadows));
    let Some(r) = result? else {
        return Ok(());
    };
    let bytes = raster::raster_bytes(&r);
    let info = ImageInfo::new(
        (r.rect.width(), r.rect.height()),
        ColorType::RGBA8888,
        AlphaType::Premul,
        ColorSpace::new_srgb(),
    );
    let row = r.rect.width() as usize * 4;
    let image = images::raster_from_data(&info, Data::new_copy(&r.pixels), row);
    let draw = |canvas: &Canvas, alpha: f32| {
        if let Some(img) = &image {
            let mut p = Paint::default();
            p.set_alpha_f(alpha);
            canvas.save();
            canvas.reset_matrix();
            canvas.draw_image(img, (r.rect.left as f32, r.rect.top as f32), Some(&p));
            canvas.restore();
        }
    };
    let out = if composite::needs_layer(node, opacity) {
        composite::begin(
            canvas,
            node,
            None,
            None,
            t,
            opacity,
            true,
            res.blur,
            &mut ctx.budget,
        )
        .and_then(|iso| {
            draw(canvas, 1.0);
            composite::end(canvas, iso, &mut ctx.budget)
        })
    } else {
        draw(canvas, opacity);
        Ok(())
    };
    ctx.budget.release_bytes(bytes);
    out
}

/// Shadow maps of the scene lights at `t` (taken out of the frame's cache,
/// or built from every visible mesh). The caller puts them back.
fn shadow_maps(
    ctx: &mut DrawCtx,
    space: &Space,
    t: f64,
    res: &Resources,
) -> Result<Vec<Option<raster::ShadowMap>>, RenderError> {
    let scene = ctx.scene;
    let size = raster::shadow_size(scene.size.width(), scene.size.height());
    match ctx.shadows.take() {
        Some((bits, maps)) if bits == t.to_bits() => return Ok(maps),
        Some((_, old)) => {
            let n = old.iter().flatten().count() as u64;
            ctx.budget.release_bytes(n * raster::ShadowMap::bytes(size));
        }
        None => {}
    }
    let wanted = scene.lights.iter().any(|l| {
        matches!(
            l,
            fluxframe_core::Light::Directional {
                cast_shadow: true,
                ..
            }
        )
    });
    if !wanted {
        return Ok(scene.lights.iter().map(|_| None).collect());
    }
    let frame = (t * f64::from(scene.fps)).round().max(0.0) as u32;
    let mut casters: Vec<(&solid::Geometry, three::Mat4)> = Vec::new();
    for n in scene.nodes.iter().filter(|n| n.three_d) {
        collect_3d(n, Vec::new(), frame, &mut |node, chain| {
            let Some(g) = res.meshes.get(node.index).and_then(Option::as_ref) else {
                return;
            };
            // Planes receive but do not cast: a large floor would stretch
            // the map and blur every other shadow.
            if g.double_sided {
                return;
            }
            let st = node.state_at(t);
            if st.is_invisible() {
                return;
            }
            let sp = Space {
                camera: space.camera,
                size: space.size,
                chain,
            };
            if let Some((w, _)) = sp.world(node, &st, t, res) {
                casters.push((g, w));
            }
        });
    }
    let mut maps = Vec::with_capacity(scene.lights.len());
    for l in &scene.lights {
        maps.push(match l {
            fluxframe_core::Light::Directional {
                direction,
                cast_shadow: true,
                ..
            } => {
                ctx.budget.charge_bytes(raster::ShadowMap::bytes(size))?;
                let m = raster::ShadowMap::build(&casters, *direction, size);
                if m.is_none() {
                    ctx.budget.release_bytes(raster::ShadowMap::bytes(size));
                }
                m
            }
            _ => None,
        });
    }
    Ok(maps)
}

/// Bounds (in the parent's coordinates) of `node` over all motion-blur
/// samples, outset for antialiasing. `None` if any sample is unbounded.
fn motion_bounds(
    canvas: &Canvas,
    node: &Node,
    mb: &MotionBlur,
    frame: u32,
    t: f64,
    res: &Resources,
    space: Option<&Space>,
) -> Option<Rect> {
    let mut u = Rect::new_empty();
    for o in &mb.offsets {
        let ts = t + o;
        let st = node.state_at(ts);
        if st.is_invisible() {
            continue;
        }
        let pad: f32 = node
            .effects
            .iter()
            .map(|e| e.padding(ts, res.blur) as f32)
            .sum();
        let cb = content_bounds(node, frame, ts, res, 0)?.with_outset((pad, pad));
        let Some((m, _)) = placement(node, &st, ts, res, space) else {
            continue;
        };
        if m.has_perspective() && behind_viewer(&m, cb) {
            return None; // projected bounds would be meaningless
        }
        let (mapped, _) = m.map_rect(cb);
        u.join(mapped);
    }
    let aa = aa_outset(&canvas.local_to_device_as_3x3(), u)?;
    Some(u.with_outset((aa, aa)))
}

/// Average of the node drawn at every motion-blur sample time. Each sample
/// is isolated and added with weight 1/N into a half-float layer, so the
/// average is not quantized per sample. If every sample would draw the same
/// pixels (same signature as the raster cache uses), the node is drawn once.
#[allow(clippy::too_many_arguments)]
fn draw_motion_blurred(
    canvas: &Canvas,
    node: &Node,
    mb: &MotionBlur,
    frame: u32,
    t: f64,
    res: &Resources,
    ctx: &mut DrawCtx,
    space: Option<&Space>,
) -> Result<(), RenderError> {
    // 3D layers also depend on the camera and their ancestors: hash the
    // projected matrix and opacity too.
    let sample = |ts: f64| {
        let extra: Vec<f64> = match space {
            None => Vec::new(),
            Some(_) => {
                let st = node.state_at(ts);
                match placement(node, &st, ts, res, space) {
                    Some((m, op)) => (0..9)
                        .map(|i| f64::from(m[i]))
                        .chain([f64::from(op)])
                        .collect(),
                    None => vec![f64::NAN],
                }
            }
        };
        cache::sample_hash_with(node, frame, ts, &extra)
    };
    let mut hashes = mb.offsets.iter().map(|o| sample(t + o));
    let first = hashes.next();
    if hashes.all(|h| Some(h) == first) {
        return draw_node(canvas, node, frame, t, res, ctx, space);
    }
    if canvas.device_clip_bounds().is_none() {
        return Ok(());
    }
    let bounds = motion_bounds(canvas, node, mb, frame, t, res, space);
    let rec = |paint| {
        let r = SaveLayerRec::default().paint(paint);
        match &bounds {
            Some(b) => r.bounds(b),
            None => r,
        }
    };
    // F16 accumulator: 8 bytes per pixel, charged as two 4-byte surfaces.
    let acc_bytes = ctx.budget.charge_layer(canvas, bounds.as_ref(), 2)?;
    let plain = Paint::default();
    canvas.save_layer(&rec(&plain).flags(SaveLayerFlags::F16_COLOR_TYPE));
    let mut add = Paint::default();
    add.set_blend_mode(skia_safe::BlendMode::Plus);
    add.set_alpha_f(1.0 / mb.offsets.len() as f32);
    ctx.in_motion_blur = true;
    let mut result = Ok(());
    for o in &mb.offsets {
        let bytes = match ctx.budget.charge_layer(canvas, bounds.as_ref(), 1) {
            Ok(b) => b,
            Err(e) => {
                result = Err(e);
                break;
            }
        };
        canvas.save_layer(&rec(&add));
        result = draw_node(canvas, node, frame, t + o, res, ctx, space);
        canvas.restore();
        ctx.budget.release_bytes(bytes);
        if result.is_err() {
            break;
        }
    }
    ctx.in_motion_blur = false;
    canvas.restore();
    ctx.budget.release_bytes(acc_bytes);
    result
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
    let pattern = res.patterns.get(node.index).and_then(Option::as_ref);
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
                |o| fill.as_ref().and_then(|f| fill_paint(f, t, o, pattern)),
                |o| stroke.as_ref().and_then(|s| layer_stroke_paint(s, t, o)),
            );
        }
        NodeKind::Ellipse { fill, stroke, .. } => {
            let geom = Geom::Oval(Rect::from_xywh(0.0, 0.0, w, h));
            draw_shape(
                canvas,
                &geom,
                opacity,
                |o| fill.as_ref().and_then(|f| fill_paint(f, t, o, pattern)),
                |o| stroke.as_ref().and_then(|s| layer_stroke_paint(s, t, o)),
            );
        }
        NodeKind::Path { fill, stroke, .. } => {
            if let Some((geom, _)) = path {
                draw_shape(
                    canvas,
                    &Geom::Path(geom),
                    opacity,
                    |o| fill.as_ref().and_then(|f| fill_paint(f, t, o, pattern)),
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
        NodeKind::Particles(ps) => {
            paint.set_anti_alias(true);
            for p in ps.at(t) {
                if p.opacity <= 0.0 || p.size <= 0.0 {
                    continue;
                }
                paint.set_color(to_skia(p.color));
                paint.set_alpha_f(f32::from(p.color.a) / 255.0 * p.opacity as f32 * opacity);
                let half = (p.size / 2.0) as f32;
                let (x, y) = (p.x as f32, p.y as f32);
                match ps.shape {
                    ParticleShape::Circle => {
                        canvas.draw_circle((x, y), half, &paint);
                    }
                    ParticleShape::Square => {
                        canvas.save();
                        canvas.translate((x, y));
                        canvas.rotate(p.rotation as f32, None);
                        canvas.draw_rect(Rect::from_ltrb(-half, -half, half, half), &paint);
                        canvas.restore();
                    }
                }
            }
        }
        NodeKind::Video {
            asset, fit, looped, ..
        } => {
            let index = match (ctx.videos.infos.get(*asset), node.kind.video_seconds(t)) {
                (Some(info), Some(s)) => info.frame_index(s, *looped),
                _ => return Ok(()),
            };
            if let Some(image) = ctx.videos.image(*asset, index)? {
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
        NodeKind::Text {
            color,
            spans,
            cluster,
            ..
        } => {
            if let Some(shaped) = text {
                let layer_color = color.sample(t);
                // Per span: its color (or the layer's) x its opacity x layer opacity.
                let base: Vec<(Rgba8, f32)> = spans
                    .iter()
                    .map(|sp| {
                        let c = sp.color.as_ref().map_or(layer_color, |c| c.sample(t));
                        let a = f32::from(c.a) / 255.0
                            * sp.opacity.sample(t).clamp(0.0, 1.0) as f32
                            * opacity;
                        (c, a)
                    })
                    .collect();
                let paints_at = |k: f32| -> Vec<Option<Paint>> {
                    base.iter()
                        .map(|&(c, a)| {
                            let a = a * k;
                            (a > 0.0).then(|| {
                                let mut p = paint.clone();
                                p.set_color(to_skia(c));
                                p.set_alpha_f(a);
                                p
                            })
                        })
                        .collect()
                };
                match cluster {
                    None => shaped.draw(canvas, &paints_at(1.0)),
                    Some(anim) => {
                        for (i, c) in shaped.clusters.iter().enumerate() {
                            let cs = anim.state(i, t);
                            if cs.opacity <= 0.0 || cs.scale <= 0.0 {
                                continue;
                            }
                            let paints = paints_at(cs.opacity as f32);
                            let p = c.center();
                            canvas.save();
                            canvas.translate((p.x + cs.dx as f32, p.y + cs.dy as f32));
                            if cs.rotation != 0.0 {
                                canvas.rotate(cs.rotation as f32, None);
                            }
                            canvas.scale((cs.scale as f32, cs.scale as f32));
                            canvas.translate((-p.x, -p.y));
                            shaped.draw_cluster(canvas, c, &paints);
                            canvas.restore();
                        }
                    }
                }
            }
        }
        NodeKind::Mesh { .. } => {} // drawn by `draw_mesh`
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
    let pad: f32 = node
        .effects
        .iter()
        .map(|e| e.padding(t, res.blur) as f32)
        .sum();
    let m = canvas.local_to_device_as_3x3();
    if m.has_perspective() {
        if let Some(plan) = local_plan(&m, bounds.with_outset((pad, pad)), clip) {
            draw_cached_local(
                canvas, node, frame, t, opacity, res, ctx, w, h, bounds, plan,
            )?;
            return Ok(Cached::Drawn);
        }
    }
    let (dev, _) = m.map_rect(bounds.with_outset((pad, pad)));
    let dev: IRect = RoundOut::round_out(&dev);
    let Some(region) = IRect::intersect(&dev, &clip) else {
        return Ok(Cached::Drawn);
    };
    let sig = cache::signature(node, frame, t, opacity, &m, region, false);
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
                    res.blur,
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

/// Largest offscreen side for a 3D layer rendered in its local space.
const MAX_LOCAL_SIDE: i64 = 8192;

/// How a projective (3D) effect layer is rendered in its own plane: at
/// `scale` offscreen pixels per local unit, covering `region` (padded local
/// bounds times `scale`, rounded out).
struct LocalPlan {
    scale: f32,
    region: IRect,
    /// Mipmaps are needed if some part is drawn more than 2x smaller.
    mipmaps: bool,
}

/// Plan for rendering a projective layer with padded local bounds `padded`
/// in its own plane. The scale is the largest device scale over the layer,
/// rounded up to a quarter octave, so small camera moves keep the same
/// image. `None` (use the device-space path) if the layer reaches behind
/// the viewer or the offscreen would exceed twice the device clip area.
fn local_plan(m: &Matrix, padded: Rect, clip: IRect) -> Option<LocalPlan> {
    if !padded.is_finite() || behind_viewer(m, padded) {
        return None;
    }
    let (lo, hi) = projective_scales(m, padded);
    if !hi.is_finite() || hi <= 1e-3 {
        return None;
    }
    let scale = 2f32.powf((hi.log2() * 4.0).ceil() / 4.0);
    let scaled = Rect::new(
        padded.left * scale,
        padded.top * scale,
        padded.right * scale,
        padded.bottom * scale,
    );
    let region: IRect = RoundOut::round_out(&scaled);
    let (rw, rh) = (i64::from(region.width()), i64::from(region.height()));
    let clip_area = i64::from(clip.width()) * i64::from(clip.height());
    if rw <= 0 || rh <= 0 || rw > MAX_LOCAL_SIDE || rh > MAX_LOCAL_SIDE || rw * rh > 2 * clip_area {
        return None;
    }
    Some(LocalPlan {
        scale,
        region,
        mipmaps: lo * 2.0 < scale,
    })
}

/// `draw_cached` for a projective layer: content and effects are rendered
/// in the layer's own plane (an affine offscreen), then drawn through the
/// perspective matrix. The signature holds the plane scale and region but
/// not the camera or the opacity, so a moving camera or a fade reuses the
/// image.
#[allow(clippy::too_many_arguments)]
fn draw_cached_local(
    canvas: &Canvas,
    node: &Node,
    frame: u32,
    t: f64,
    opacity: f32,
    res: &Resources,
    ctx: &mut DrawCtx,
    w: f32,
    h: f32,
    bounds: Rect,
    plan: LocalPlan,
) -> Result<(), RenderError> {
    let LocalPlan {
        scale,
        region,
        mipmaps,
    } = plan;
    let local = Matrix::scale((scale, scale));
    // Opacity is applied at the blit, so a fading layer reuses its image.
    let sig = cache::signature(node, frame, t, 1.0, &local, region, true);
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
                c.concat(&local);
                let iso = composite::begin(
                    c,
                    node,
                    None,
                    Some(bounds),
                    t,
                    1.0,
                    false,
                    res.blur,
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
    p.set_alpha_f(opacity);
    p.set_blend_mode(composite::sk_blend(node.blend));
    canvas.save();
    canvas.scale((1.0 / scale, 1.0 / scale));
    canvas.draw_image_with_sampling_options(
        &image,
        (origin.x as f32, origin.y as f32),
        SamplingOptions::new(
            FilterMode::Linear,
            if mipmaps {
                MipmapMode::Linear
            } else {
                MipmapMode::None
            },
        ),
        Some(&p),
    );
    canvas.restore();
    Ok(())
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

/// Grid of frames scaled to `cell_width` (aspect kept), `cols` per row,
/// `gap` pixels between and around cells on an opaque `background`.
/// `frames` are RGBA buffers of `size`. Used by `fluxframe sheet`.
pub fn contact_sheet(
    size: FrameSize,
    frames: &[Vec<u8>],
    cols: u32,
    cell_width: u32,
    gap: u32,
    background: Rgba8,
) -> Result<(FrameSize, Vec<u8>), RenderError> {
    let cols = cols.clamp(1, frames.len().max(1) as u32);
    let rows = (frames.len() as u32).div_ceil(cols).max(1);
    let cell_h = ((f64::from(cell_width) * f64::from(size.height()) / f64::from(size.width()))
        .round() as u32)
        .max(1);
    let w = cols * cell_width + (cols + 1) * gap;
    let h = rows * cell_h + (rows + 1) * gap;
    let out = FrameSize::new(w, h).map_err(|_| RenderError::OffscreenAllocation {
        width: w as i32,
        height: h as i32,
    })?;
    let mut surface = surfaces::raster(&output_image_info(out), None, None).ok_or(
        RenderError::OffscreenAllocation {
            width: w as i32,
            height: h as i32,
        },
    )?;
    let canvas = surface.canvas();
    canvas.clear(to_skia(background));
    // Mipmaps keep large reductions smooth (no aliasing on thin lines).
    let sampling = SamplingOptions::new(FilterMode::Linear, MipmapMode::Linear);
    for (i, px) in frames.iter().enumerate() {
        if px.len() != size.rgba_byte_len() {
            return Err(RenderError::BufferSize {
                expected: size.rgba_byte_len(),
                actual: px.len(),
            });
        }
        let image = images::raster_from_data(
            &output_image_info(size),
            Data::new_copy(px),
            size.width() as usize * 4,
        )
        .ok_or(RenderError::Readback)?
        .with_default_mipmaps()
        .ok_or(RenderError::Readback)?;
        let (c, r) = (i as u32 % cols, i as u32 / cols);
        let dst = Rect::from_xywh(
            (gap + c * (cell_width + gap)) as f32,
            (gap + r * (cell_h + gap)) as f32,
            cell_width as f32,
            cell_h as f32,
        );
        canvas.draw_image_rect_with_sampling_options(
            &image,
            None,
            dst,
            sampling,
            &Paint::default(),
        );
    }
    let mut buf = vec![0u8; out.rgba_byte_len()];
    if !surface.read_pixels(
        &output_image_info(out),
        &mut buf,
        out.width() as usize * 4,
        (0, 0),
    ) {
        return Err(RenderError::Readback);
    }
    Ok((out, buf))
}
