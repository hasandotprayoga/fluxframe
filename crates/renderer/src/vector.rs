//! Vector geometry, paints and prepared SVG documents for the Skia backend.

use fluxframe_core::{
    Affine, Fill, FillRule, PathCmd, Rgba8, Stroke, StrokeCap, StrokeJoin, SvgDoc, SvgGeometry,
    SvgNode,
};
use skia_safe::{
    gradient::{interpolation, shaders, Colors, Gradient, Interpolation},
    paint, Canvas, Color4f, ColorSpace, Matrix, Paint, Path, PathBuilder, PathFillType, RRect,
    Rect, TileMode,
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

fn gradient_colors(stops: &[fluxframe_core::GradientStop]) -> (Vec<Color4f>, Vec<f32>) {
    (
        stops.iter().map(|s| color4f(s.color)).collect(),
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

/// Fill paint with node opacity applied. `None` if Skia rejects the gradient.
pub(crate) fn fill_paint(fill: &Fill, opacity: f32) -> Option<Paint> {
    let mut p = Paint::default();
    p.set_anti_alias(true);
    match fill {
        Fill::Solid(c) => {
            p.set_color4f(color4f(*c), None);
            p.set_alpha_f(f32::from(c.a) / 255.0 * opacity);
        }
        Fill::Linear { from, to, stops } => {
            let (colors, pos) = gradient_colors(stops);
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
            let (colors, pos) = gradient_colors(stops);
            let grad = Gradient::new(
                Colors::new(&colors, Some(&pos), TileMode::Clamp, ColorSpace::new_srgb()),
                interpolation(),
            );
            let shader = shaders::radial_gradient(
                ((center[0] as f32, center[1] as f32), *radius as f32),
                &grad,
                None,
            )?;
            p.set_shader(shader);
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
    stroke_paint(
        s.color,
        s.width.sample(t) as f32,
        s.cap,
        s.join,
        s.miter_limit as f32,
        opacity,
    )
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
                    |o| fill.and_then(|c| fill_paint(&Fill::Solid(c), o)),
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
