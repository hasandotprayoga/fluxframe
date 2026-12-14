//! Vector geometry, paints and prepared SVG documents for the Skia backend.

use fluxframe_core::{
    Affine, ColorProp, Fill, FillRule, PathCmd, Rgba8, Stroke, StrokeCap, StrokeJoin, SvgDoc,
    SvgGeometry, SvgNode,
};
use skia_safe::{
    dash_path_effect,
    gradient::{interpolation, shaders, Colors, Gradient, Interpolation},
    paint, trim_path_effect, Canvas, Color4f, ColorSpace, Matrix, Paint, Path, PathBuilder,
    PathDirection, PathEffect, PathFillType, RRect, Rect, Shader, TileMode,
};

pub(crate) fn color4f(c: Rgba8) -> Color4f {
    Color4f::new(
        f32::from(c.r) / 255.0,
        f32::from(c.g) / 255.0,
        f32::from(c.b) / 255.0,
        f32::from(c.a) / 255.0,
    )
}

pub(crate) fn build_path(cmds: &[PathCmd], rule: FillRule) -> Path {
    let mut b = PathBuilder::new();
    b.set_fill_type(match rule {
        FillRule::NonZero => PathFillType::Winding,
        FillRule::EvenOdd => PathFillType::EvenOdd,
    });
    let f = |v: f64| v as f32;
    for c in cmds {
        match *c {
            PathCmd::MoveTo(x, y) => {
                b.move_to((f(x), f(y)));
            }
            PathCmd::LineTo(x, y) => {
                b.line_to((f(x), f(y)));
            }
            PathCmd::QuadTo(x1, y1, x, y) => {
                b.quad_to((f(x1), f(y1)), (f(x), f(y)));
            }
            PathCmd::CubicTo(x1, y1, x2, y2, x, y) => {
                b.cubic_to((f(x1), f(y1)), (f(x2), f(y2)), (f(x), f(y)));
            }
            PathCmd::Close => {
                b.close();
            }
        }
    }
    b.detach()
}

/// Geometry to draw. Primitives use Skia's dedicated draw calls (faster, and
/// identical rasterization to earlier milestones for plain rectangles).
pub(crate) enum Geom<'a> {
    Rect(Rect),
    RRect(RRect),
    Oval(Rect),
    Path(&'a Path),
}

impl Geom<'_> {
    /// Rectangle with corner radius clamped to half the shorter side.
    pub(crate) fn rounded_rect(w: f32, h: f32, radius: f32) -> Geom<'static> {
        let r = radius.clamp(0.0, w.min(h) / 2.0);
        let rect = Rect::from_xywh(0.0, 0.0, w, h);
        if r > 0.0 {
            Geom::RRect(RRect::new_rect_xy(rect, r, r))
        } else {
            Geom::Rect(rect)
        }
    }

    fn draw(&self, canvas: &Canvas, paint: &Paint) {
        if paint.path_effect().is_some() {
            // Trimmed stroke: draw an explicit contour so the start point is
            // ours, not Skia's per-shape default. Clockwise from the top-left
            // corner (rect), the start of the top edge (rounded rect) or
            // 12 o'clock (ellipse).
            let path = match self {
                Geom::Rect(r) => Path::rect(r, PathDirection::CW),
                Geom::RRect(r) => Path::rrect_with_start_index(r, PathDirection::CW, 0),
                Geom::Oval(r) => Path::oval_with_start_index(r, PathDirection::CW, 0),
                Geom::Path(p) => {
                    canvas.draw_path(p, paint);
                    return;
                }
            };
            canvas.draw_path(&path, paint);
            return;
        }
        match self {
            Geom::Rect(r) => {
                canvas.draw_rect(r, paint);
            }
            Geom::RRect(r) => {
                canvas.draw_rrect(r, paint);
            }
            Geom::Oval(r) => {
                canvas.draw_oval(r, paint);
            }
            Geom::Path(p) => {
                canvas.draw_path(p, paint);
            }
        }
    }
}

fn gradient_colors(stops: &[fluxframe_core::GradientStop], t: f64) -> (Vec<Color4f>, Vec<f32>) {
    (
        stops.iter().map(|s| color4f(s.color.sample(t))).collect(),
        stops.iter().map(|s| s.offset as f32).collect(),
    )
}

/// Unpremultiplied interpolation in the destination (sRGB) color space.
fn interpolation() -> Interpolation {
    Interpolation {
        in_premul: interpolation::InPremul::No,
        color_space: interpolation::ColorSpace::Destination,
        hue_method: interpolation::HueMethod::Shorter,
    }
}

/// Fill paint at time `t` with node opacity applied. `None` if Skia rejects
/// the gradient. `pattern` is the layer's prepared tile shader (pattern
/// fills only).
pub(crate) fn fill_paint(
    fill: &Fill,
    t: f64,
    opacity: f32,
    pattern: Option<&Shader>,
) -> Option<Paint> {
    let mut p = Paint::default();
    p.set_anti_alias(true);
    match fill {
        Fill::Solid(c) => {
            let c = c.sample(t);
            p.set_color4f(color4f(c), None);
            p.set_alpha_f(f32::from(c.a) / 255.0 * opacity);
        }
        Fill::Linear { from, to, stops } => {
            let (colors, pos) = gradient_colors(stops, t);
            let grad = Gradient::new(
                Colors::new(&colors, Some(&pos), TileMode::Clamp, ColorSpace::new_srgb()),
                interpolation(),
            );
            let shader = shaders::linear_gradient(
                (
                    (from[0] as f32, from[1] as f32),
                    (to[0] as f32, to[1] as f32),
                ),
                &grad,
                None,
            )?;
            p.set_shader(shader);
            p.set_alpha_f(opacity);
        }
        Fill::Radial {
            center,
            radius,
            stops,
        } => {
            let (colors, pos) = gradient_colors(stops, t);
            let grad = Gradient::new(
                Colors::new(&colors, Some(&pos), TileMode::Clamp, ColorSpace::new_srgb()),
                interpolation(),
            );
            let c = (center[0] as f32, center[1] as f32);
            let [rx, ry] = radius.map(|r| r as f32);
            // An ellipse is the circle of radius rx scaled by ry/rx in y about
            // the center (identity for a circle).
            let mut m = Matrix::new_identity();
            m.set_scale((1.0, ry / rx), Some(c.into()));
            let shader = shaders::radial_gradient((c, rx), &grad, Some(&m))?;
            p.set_shader(shader);
            p.set_alpha_f(opacity);
        }
        Fill::Pattern { offset, .. } => {
            let [ox, oy] = [offset[0].sample(t) as f32, offset[1].sample(t) as f32];
            p.set_shader(pattern?.with_local_matrix(&Matrix::translate((ox, oy))));
            p.set_alpha_f(opacity);
        }
    }
    Some(p)
}

/// Stroke paint; `None` when the width is 0 (Skia would draw a hairline).
pub(crate) fn stroke_paint(
    color: Rgba8,
    width: f32,
    cap: StrokeCap,
    join: StrokeJoin,
    miter: f32,
    opacity: f32,
) -> Option<Paint> {
    if width <= 0.0 {
        return None;
    }
    let mut p = Paint::default();
    p.set_anti_alias(true);
    p.set_style(paint::Style::Stroke);
    p.set_color4f(color4f(color), None);
    p.set_alpha_f(f32::from(color.a) / 255.0 * opacity);
    p.set_stroke_width(width);
    p.set_stroke_cap(match cap {
        StrokeCap::Butt => paint::Cap::Butt,
        StrokeCap::Round => paint::Cap::Round,
        StrokeCap::Square => paint::Cap::Square,
    });
    p.set_stroke_join(match join {
        StrokeJoin::Miter => paint::Join::Miter,
        StrokeJoin::Round => paint::Join::Round,
        StrokeJoin::Bevel => paint::Join::Bevel,
    });
    p.set_stroke_miter(miter);
    Some(p)
}

pub(crate) fn layer_stroke_paint(s: &Stroke, t: f64, opacity: f32) -> Option<Paint> {
    let mut p = stroke_paint(
        s.color.sample(t),
        s.width.sample(t) as f32,
        s.cap,
        s.join,
        s.miter_limit as f32,
        opacity,
    )?;
    if let Some(trim) = &s.trim {
        let (from, length) = trim.segment(t);
        if length <= 0.0 {
            return None; // nothing visible (not even round caps)
        }
        if length < 1.0 {
            p.set_path_effect(trim_effect(from, length)?);
        }
    }
    if let Some(d) = &s.dash {
        let intervals: Vec<f32> = d.intervals.iter().map(|v| *v as f32).collect();
        let dash = dash_path_effect::new(&intervals, d.offset.sample(t) as f32)?;
        // Dash the trimmed stroke: compose(outer, inner) = outer(inner(path)).
        let effect = match p.path_effect() {
            Some(trim) => PathEffect::compose(dash, trim),
            None => dash,
        };
        p.set_path_effect(effect);
    }
    Some(p)
}

/// Path effect keeping `length` of the path starting at `from` (fractions of
/// the total length), wrapping past the end. `0 < length < 1`.
fn trim_effect(from: f64, length: f64) -> Option<PathEffect> {
    let to = from + length;
    if to <= 1.0 {
        trim_path_effect::new(from as f32, to as f32, trim_path_effect::Mode::Normal)
    } else {
        // Inverted keeps `from..1` then `0..to-1`, the wrapped segment.
        trim_path_effect::new(
            (to - 1.0) as f32,
            from as f32,
            trim_path_effect::Mode::Inverted,
        )
    }
}

/// Draw `path` with optional fill then stroke. With both paints and opacity
/// below 1 the shape is isolated so fill and stroke blend once as a unit.
pub(crate) fn draw_shape(
    canvas: &Canvas,
    geom: &Geom,
    opacity: f32,
    fill: impl Fn(f32) -> Option<Paint>,
    stroke: impl Fn(f32) -> Option<Paint>,
) {
    let has_fill = fill(1.0).is_some();
    let has_stroke = stroke(1.0).is_some();
    if has_fill && has_stroke && opacity < 1.0 {
        canvas.save_layer_alpha_f(None, opacity);
        if let Some(p) = fill(1.0) {
            geom.draw(canvas, &p);
        }
        if let Some(p) = stroke(1.0) {
            geom.draw(canvas, &p);
        }
        canvas.restore();
    } else {
        if let Some(p) = fill(opacity) {
            geom.draw(canvas, &p);
        }
        if let Some(p) = stroke(opacity) {
            geom.draw(canvas, &p);
        }
    }
}

fn matrix(a: &Affine) -> Matrix {
    let [a, b, c, d, e, f] = a.0.map(|v| v as f32);
    Matrix::new_all(a, c, e, b, d, f, 0.0, 0.0, 1.0)
}

/// SVG tree converted once into Skia paths.
pub(crate) enum PreparedSvgNode {
    Group {
        matrix: Matrix,
        opacity: f32,
        children: Vec<PreparedSvgNode>,
    },
    Shape {
        matrix: Matrix,
        opacity: f32,
        path: Path,
        fill: Option<Rgba8>,
        stroke: Option<fluxframe_core::SvgStroke>,
    },
}

pub(crate) struct PreparedSvg {
    pub view_box: [f32; 4],
    pub nodes: Vec<PreparedSvgNode>,
}

pub(crate) fn prepare_svg(doc: &SvgDoc) -> PreparedSvg {
    fn conv(n: &SvgNode) -> PreparedSvgNode {
        match n {
            SvgNode::Group {
                transform,
                opacity,
                children,
            } => PreparedSvgNode::Group {
                matrix: matrix(transform),
                opacity: *opacity as f32,
                children: children.iter().map(conv).collect(),
            },
            SvgNode::Shape {
                transform,
                opacity,
                geometry,
                fill,
                fill_rule,
                stroke,
            } => {
                let path = match geometry {
                    SvgGeometry::Path(cmds) => build_path(cmds, *fill_rule),
                    SvgGeometry::Rect { x, y, w, h, rx, ry } => {
                        let r = Rect::from_xywh(*x as f32, *y as f32, *w as f32, *h as f32);
                        if *rx > 0.0 && *ry > 0.0 {
                            Path::rrect(RRect::new_rect_xy(r, *rx as f32, *ry as f32), None)
                        } else {
                            Path::rect(r, None)
                        }
                    }
                    SvgGeometry::Ellipse { cx, cy, rx, ry } => Path::oval(
                        Rect::from_ltrb(
                            (cx - rx) as f32,
                            (cy - ry) as f32,
                            (cx + rx) as f32,
                            (cy + ry) as f32,
                        ),
                        None,
                    ),
                };
                PreparedSvgNode::Shape {
                    matrix: matrix(transform),
                    opacity: *opacity as f32,
                    path,
                    fill: *fill,
                    stroke: stroke.clone(),
                }
            }
        }
    }
    PreparedSvg {
        view_box: doc.view_box.map(|v| v as f32),
        nodes: doc.children.iter().map(conv).collect(),
    }
}

pub(crate) fn draw_svg_nodes(canvas: &Canvas, nodes: &[PreparedSvgNode]) {
    for n in nodes {
        match n {
            PreparedSvgNode::Group {
                matrix,
                opacity,
                children,
            } => {
                if *opacity <= 0.0 {
                    continue;
                }
                canvas.save();
                canvas.concat(matrix);
                if *opacity < 1.0 {
                    canvas.save_layer_alpha_f(None, *opacity);
                    draw_svg_nodes(canvas, children);
                    canvas.restore();
                } else {
                    draw_svg_nodes(canvas, children);
                }
                canvas.restore();
            }
            PreparedSvgNode::Shape {
                matrix,
                opacity,
                path,
                fill,
                stroke,
            } => {
                if *opacity <= 0.0 {
                    continue;
                }
                canvas.save();
                canvas.concat(matrix);
                draw_shape(
                    canvas,
                    &Geom::Path(path),
                    *opacity,
                    |o| {
                        fill.and_then(|c| {
                            fill_paint(&Fill::Solid(ColorProp::Static(c)), 0.0, o, None)
                        })
                    },
                    |o| {
                        stroke.as_ref().and_then(|s| {
                            stroke_paint(
                                s.color,
                                s.width as f32,
                                s.cap,
                                s.join,
                                s.miter_limit as f32,
                                o,
                            )
                        })
                    },
                );
                canvas.restore();
            }
        }
    }
}
