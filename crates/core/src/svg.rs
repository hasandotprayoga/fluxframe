//! Restricted static SVG subset → FluxFrame vector primitives.
//!
//! Accepted: root `<svg viewBox>` in the SVG namespace; `g`, `path`, `rect`,
//! `circle`, `ellipse`, `line`, `polyline`, `polygon`; `title`/`desc` (ignored).
//! Presentation attributes: fill, fill-opacity, fill-rule, stroke,
//! stroke-width, stroke-opacity, stroke-linecap, stroke-linejoin,
//! stroke-miterlimit, opacity, transform. Paints: `none`, `#rgb`, `#rrggbb`,
//! `black`, `white`.
//!
//! Rejected with an error (never silently ignored): every other element
//! (script, style, image, use, foreignObject, defs, gradients, text, filters,
//! masks, nested svg…), every other attribute (style, class, href/xlink:href,
//! event handlers, preserveAspectRatio…), namespaced attributes, DTDs,
//! processing instructions, CSS units other than unitless/px, and path arcs.

use roxmltree::{Document, Node, ParsingOptions};
use thiserror::Error;

use crate::{
    color::Rgba8,
    path_data::{parse_path_data, PathCmd},
    vector::{FillRule, StrokeCap, StrokeJoin},
};

const SVG_NS: &str = "http://www.w3.org/2000/svg";

/// Limits for one SVG document.
#[derive(Debug, Clone, Copy)]
pub struct SvgLimits {
    pub max_elements: usize,
    pub max_depth: usize,
    pub max_path_commands: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("SVG line {line}, column {col}: {message}")]
pub struct SvgError {
    pub line: u32,
    pub col: u32,
    pub message: String,
}

/// 2D affine transform `[a b c d e f]`: x' = a·x + c·y + e, y' = b·x + d·y + f.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Affine(pub [f64; 6]);

impl Affine {
    pub const IDENTITY: Affine = Affine([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);

    /// `self × other` (apply `other` first).
    pub fn then(self, other: Affine) -> Affine {
        let [a, b, c, d, e, f] = self.0;
        let [a2, b2, c2, d2, e2, f2] = other.0;
        Affine([
            a * a2 + c * b2,
            b * a2 + d * b2,
            a * c2 + c * d2,
            b * c2 + d * d2,
            a * e2 + c * f2 + e,
            b * e2 + d * f2 + f,
        ])
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum SvgGeometry {
    Path(Vec<PathCmd>),
    Rect {
        x: f64,
        y: f64,
        w: f64,
        h: f64,
        rx: f64,
        ry: f64,
    },
    Ellipse {
        cx: f64,
        cy: f64,
        rx: f64,
        ry: f64,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct SvgStroke {
    pub color: Rgba8,
    pub width: f64,
    pub cap: StrokeCap,
    pub join: StrokeJoin,
    pub miter_limit: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub enum SvgNode {
    Group {
        transform: Affine,
        opacity: f64,
        children: Vec<SvgNode>,
    },
    Shape {
        transform: Affine,
        /// Element opacity: composites fill+stroke as one isolated layer.
        opacity: f64,
        geometry: SvgGeometry,
        /// Fill color including `fill-opacity`.
        fill: Option<Rgba8>,
        fill_rule: FillRule,
        stroke: Option<SvgStroke>,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct SvgDoc {
    /// min-x, min-y, width, height.
    pub view_box: [f64; 4],
    pub children: Vec<SvgNode>,
}

/// Inherited presentation state (SVG property inheritance).
#[derive(Clone)]
struct Style {
    fill: Option<Rgba8>,
    fill_opacity: f64,
    fill_rule: FillRule,
    stroke: Option<Rgba8>,
    stroke_opacity: f64,
    stroke_width: f64,
    cap: StrokeCap,
    join: StrokeJoin,
    miter_limit: f64,
}

impl Default for Style {
    fn default() -> Self {
        Self {
            fill: Some(Rgba8::rgb(0, 0, 0)),
            fill_opacity: 1.0,
            fill_rule: FillRule::NonZero,
            stroke: None,
            stroke_opacity: 1.0,
            stroke_width: 1.0,
            cap: StrokeCap::Butt,
            join: StrokeJoin::Miter,
            miter_limit: 4.0,
        }
    }
}

const PRESENTATION: &[&str] = &[
    "fill",
    "fill-opacity",
    "fill-rule",
    "stroke",
    "stroke-width",
    "stroke-opacity",
    "stroke-linecap",
    "stroke-linejoin",
    "stroke-miterlimit",
    "opacity",
    "transform",
    "id",
];

fn geometry_attrs(tag: &str) -> Option<&'static [&'static str]> {
    Some(match tag {
        "svg" => &["viewBox", "width", "height", "version"],
        "g" => &[],
        "path" => &["d"],
        "rect" => &["x", "y", "width", "height", "rx", "ry"],
        "circle" => &["cx", "cy", "r"],
        "ellipse" => &["cx", "cy", "rx", "ry"],
        "line" => &["x1", "y1", "x2", "y2"],
        "polyline" | "polygon" => &["points"],
        _ => return None,
    })
}

struct Parser<'a, 'i> {
    doc: &'a Document<'i>,
    limits: SvgLimits,
    elements: usize,
}

impl<'a, 'i> Parser<'a, 'i> {
    fn err(&self, node: Node, message: impl Into<String>) -> SvgError {
        let pos = self.doc.text_pos_at(node.range().start);
        SvgError {
            line: pos.row,
            col: pos.col,
            message: message.into(),
        }
    }

    fn check_element(&mut self, node: Node, depth: usize) -> Result<(), SvgError> {
        self.elements += 1;
        if self.elements > self.limits.max_elements {
            return Err(self.err(
                node,
                format!("more than {} elements", self.limits.max_elements),
            ));
        }
        if depth > self.limits.max_depth {
            return Err(self.err(
                node,
                format!("nesting deeper than {}", self.limits.max_depth),
            ));
        }
        let tag = node.tag_name();
        if tag.namespace() != Some(SVG_NS) {
            return Err(self.err(
                node,
                format!("element <{}> is not in the SVG namespace", tag.name()),
            ));
        }
        let Some(geom) = geometry_attrs(tag.name()) else {
            return Err(self.err(
                node,
                format!(
                    "element <{}> is not supported in the restricted SVG subset",
                    tag.name()
                ),
            ));
        };
        for attr in node.attributes() {
            if attr.namespace().is_some() {
                return Err(self.err(
                    node,
                    format!("namespaced attribute '{}' is not allowed", attr.name()),
                ));
            }
            let name = attr.name();
            if !geom.contains(&name) && !PRESENTATION.contains(&name) {
                return Err(self.err(
                    node,
                    format!("attribute '{name}' is not allowed on <{}>", tag.name()),
                ));
            }
        }
        Ok(())
    }

    fn num(&self, node: Node, name: &str, default: f64) -> Result<f64, SvgError> {
        match node.attribute(name) {
            None => Ok(default),
            Some(v) => parse_length(v).ok_or_else(|| {
                self.err(
                    node,
                    format!("invalid number '{v}' for '{name}' (unitless or px only)"),
                )
            }),
        }
    }

    fn non_negative(&self, node: Node, name: &str, default: f64) -> Result<f64, SvgError> {
        let v = self.num(node, name, default)?;
        if v < 0.0 {
            return Err(self.err(node, format!("'{name}' must not be negative")));
        }
        Ok(v)
    }

    fn style(&self, node: Node, parent: &Style) -> Result<Style, SvgError> {
        let mut s = parent.clone();
        let paint = |v: &str| -> Result<Option<Rgba8>, SvgError> {
            parse_paint(v).ok_or_else(|| {
                self.err(
                    node,
                    format!("unsupported paint '{v}' (none, #rgb, #rrggbb, black, white)"),
                )
            })
        };
        if let Some(v) = node.attribute("fill") {
            s.fill = paint(v)?;
        }
        if let Some(v) = node.attribute("stroke") {
            s.stroke = paint(v)?;
        }
        if node.has_attribute("fill-opacity") {
            s.fill_opacity = self.unit_interval(node, "fill-opacity")?;
        }
        if node.has_attribute("stroke-opacity") {
            s.stroke_opacity = self.unit_interval(node, "stroke-opacity")?;
        }
        if node.has_attribute("stroke-width") {
            s.stroke_width = self.non_negative(node, "stroke-width", 1.0)?;
        }
        if node.has_attribute("stroke-miterlimit") {
            let m = self.num(node, "stroke-miterlimit", 4.0)?;
            if m < 1.0 {
                return Err(self.err(node, "'stroke-miterlimit' must be >= 1"));
            }
            s.miter_limit = m;
        }
        if let Some(v) = node.attribute("fill-rule") {
            s.fill_rule = match v.trim() {
                "nonzero" => FillRule::NonZero,
                "evenodd" => FillRule::EvenOdd,
                _ => return Err(self.err(node, format!("invalid fill-rule '{v}'"))),
            };
        }
        if let Some(v) = node.attribute("stroke-linecap") {
            s.cap = match v.trim() {
                "butt" => StrokeCap::Butt,
                "round" => StrokeCap::Round,
                "square" => StrokeCap::Square,
                _ => return Err(self.err(node, format!("invalid stroke-linecap '{v}'"))),
            };
        }
        if let Some(v) = node.attribute("stroke-linejoin") {
            s.join = match v.trim() {
                "miter" => StrokeJoin::Miter,
                "round" => StrokeJoin::Round,
                "bevel" => StrokeJoin::Bevel,
                _ => return Err(self.err(node, format!("invalid stroke-linejoin '{v}'"))),
            };
        }
        Ok(s)
    }

    fn unit_interval(&self, node: Node, name: &str) -> Result<f64, SvgError> {
        let v = self.num(node, name, 1.0)?;
        if !(0.0..=1.0).contains(&v) {
            return Err(self.err(node, format!("'{name}' must be in [0, 1]")));
        }
        Ok(v)
    }

    fn transform(&self, node: Node) -> Result<Affine, SvgError> {
        match node.attribute("transform") {
            None => Ok(Affine::IDENTITY),
            Some(v) => parse_transform(v)
                .ok_or_else(|| self.err(node, format!("invalid or unsupported transform '{v}'"))),
        }
    }

    fn children(
        &mut self,
        parent: Node,
        style: &Style,
        depth: usize,
    ) -> Result<Vec<SvgNode>, SvgError> {
        let mut out = Vec::new();
        for child in parent.children() {
            if child.is_comment() {
                continue;
            }
            if child.is_pi() {
                return Err(self.err(child, "processing instructions are not allowed"));
            }
            if child.is_text() {
                if child.text().is_some_and(|t| !t.trim().is_empty()) {
                    return Err(self.err(child, "unexpected text content"));
                }
                continue;
            }
            if !child.is_element() {
                continue;
            }
            let tag = child.tag_name().name();
            if child.tag_name().namespace() == Some(SVG_NS) && (tag == "title" || tag == "desc") {
                // Metadata: only plain text allowed inside, no attributes.
                if child.attributes().len() > 0
                    || child.children().any(|c| c.is_element() || c.is_pi())
                {
                    return Err(self.err(child, format!("<{tag}> may only contain text")));
                }
                continue;
            }
            self.check_element(child, depth)?;
            if tag == "svg" {
                return Err(self.err(child, "nested <svg> is not supported"));
            }
            if let Some(node) = self.element(child, style, depth)? {
                out.push(node);
            }
        }
        Ok(out)
    }

    fn element(
        &mut self,
        node: Node,
        parent: &Style,
        depth: usize,
    ) -> Result<Option<SvgNode>, SvgError> {
        let style = self.style(node, parent)?;
        let transform = self.transform(node)?;
        let opacity = if node.has_attribute("opacity") {
            self.unit_interval(node, "opacity")?
        } else {
            1.0
        };
        let tag = node.tag_name().name();
        let geometry = match tag {
            "g" => {
                let children = self.children(node, &style, depth + 1)?;
                return Ok(Some(SvgNode::Group {
                    transform,
                    opacity,
                    children,
                }));
            }
            "path" => {
                let d = node
                    .attribute("d")
                    .ok_or_else(|| self.err(node, "<path> requires 'd'"))?;
                let cmds = parse_path_data(d, self.limits.max_path_commands)
                    .map_err(|e| self.err(node, e.to_string()))?;
                SvgGeometry::Path(cmds)
            }
            "rect" => {
                let (w, h) = (
                    self.non_negative(node, "width", 0.0)?,
                    self.non_negative(node, "height", 0.0)?,
                );
                let rx_attr = node.has_attribute("rx");
                let ry_attr = node.has_attribute("ry");
                let mut rx = self.non_negative(node, "rx", 0.0)?;
                let mut ry = self.non_negative(node, "ry", 0.0)?;
                // SVG auto rules: a missing radius equals the other; clamp to half size.
                if rx_attr && !ry_attr {
                    ry = rx;
                } else if ry_attr && !rx_attr {
                    rx = ry;
                }
                SvgGeometry::Rect {
                    x: self.num(node, "x", 0.0)?,
                    y: self.num(node, "y", 0.0)?,
                    w,
                    h,
                    rx: rx.min(w / 2.0),
                    ry: ry.min(h / 2.0),
                }
            }
            "circle" => {
                let r = self.non_negative(node, "r", 0.0)?;
                SvgGeometry::Ellipse {
                    cx: self.num(node, "cx", 0.0)?,
                    cy: self.num(node, "cy", 0.0)?,
                    rx: r,
                    ry: r,
                }
            }
            "ellipse" => SvgGeometry::Ellipse {
                cx: self.num(node, "cx", 0.0)?,
                cy: self.num(node, "cy", 0.0)?,
                rx: self.non_negative(node, "rx", 0.0)?,
                ry: self.non_negative(node, "ry", 0.0)?,
            },
            "line" => SvgGeometry::Path(vec![
                PathCmd::MoveTo(self.num(node, "x1", 0.0)?, self.num(node, "y1", 0.0)?),
                PathCmd::LineTo(self.num(node, "x2", 0.0)?, self.num(node, "y2", 0.0)?),
            ]),
            _ => {
                // polyline / polygon
                let pts = node.attribute("points").unwrap_or("");
                let nums =
                    parse_number_list(pts).ok_or_else(|| self.err(node, "invalid 'points'"))?;
                if nums.len() % 2 != 0 || nums.len() < 4 {
                    return Err(self.err(
                        node,
                        "'points' needs an even number of coordinates (at least 2 points)",
                    ));
                }
                if nums.len() / 2 > self.limits.max_path_commands {
                    return Err(self.err(
                        node,
                        format!("more than {} points", self.limits.max_path_commands),
                    ));
                }
                let mut cmds: Vec<PathCmd> = nums
                    .chunks_exact(2)
                    .enumerate()
                    .map(|(i, p)| {
                        if i == 0 {
                            PathCmd::MoveTo(p[0], p[1])
                        } else {
                            PathCmd::LineTo(p[0], p[1])
                        }
                    })
                    .collect();
                if tag == "polygon" {
                    cmds.push(PathCmd::Close);
                }
                SvgGeometry::Path(cmds)
            }
        };
        if node.children().any(|c| c.is_element()) {
            return Err(self.err(node, format!("<{tag}> must not have child elements")));
        }
        let with_alpha = |c: Rgba8, o: f64| Rgba8 {
            a: (f64::from(c.a) * o).round() as u8,
            ..c
        };
        let fill = style.fill.map(|c| with_alpha(c, style.fill_opacity));
        let stroke = match style.stroke {
            Some(c) if style.stroke_width > 0.0 => Some(SvgStroke {
                color: with_alpha(c, style.stroke_opacity),
                width: style.stroke_width,
                cap: style.cap,
                join: style.join,
                miter_limit: style.miter_limit,
            }),
            _ => None,
        };
        Ok(Some(SvgNode::Shape {
            transform,
            opacity,
            geometry,
            fill,
            fill_rule: style.fill_rule,
            stroke,
        }))
    }
}

/// Parse a restricted SVG document.
pub fn parse_svg(text: &str, limits: SvgLimits) -> Result<SvgDoc, SvgError> {
    let opts = ParsingOptions {
        allow_dtd: false,
        ..ParsingOptions::default()
    };
    let doc = Document::parse_with_options(text, opts).map_err(|e| {
        let pos = e.pos();
        SvgError {
            line: pos.row,
            col: pos.col,
            message: format!("XML error: {e}"),
        }
    })?;
    let mut p = Parser {
        doc: &doc,
        limits,
        elements: 0,
    };
    for n in doc.root().children() {
        if n.is_pi() {
            return Err(p.err(n, "processing instructions are not allowed"));
        }
    }
    let root = doc.root_element();
    p.check_element(root, 1)?;
    if root.tag_name().name() != "svg" {
        return Err(p.err(root, "root element must be <svg>"));
    }
    let vb = root
        .attribute("viewBox")
        .ok_or_else(|| p.err(root, "root <svg> requires a viewBox"))?;
    let v = parse_number_list(vb).filter(|v| v.len() == 4 && v[2] > 0.0 && v[3] > 0.0).ok_or_else(|| {
        p.err(root, format!("invalid viewBox '{vb}' (expected 'min-x min-y width height' with positive size)"))
    })?;
    for a in ["width", "height"] {
        if let Some(val) = root.attribute(a) {
            parse_length(val).ok_or_else(|| {
                p.err(
                    root,
                    format!(
                        "invalid {a} '{val}' (unitless or px only; percentages are not supported)"
                    ),
                )
            })?;
        }
    }
    let style = p.style(root, &Style::default())?;
    let transform = p.transform(root)?;
    let opacity = if root.has_attribute("opacity") {
        p.unit_interval(root, "opacity")?
    } else {
        1.0
    };
    let children = p.children(root, &style, 2)?;
    let children = if transform == Affine::IDENTITY && opacity == 1.0 {
        children
    } else {
        vec![SvgNode::Group {
            transform,
            opacity,
            children,
        }]
    };
    Ok(SvgDoc {
        view_box: [v[0], v[1], v[2], v[3]],
        children,
    })
}

fn parse_length(v: &str) -> Option<f64> {
    let t = v.trim();
    let t = t.strip_suffix("px").unwrap_or(t);
    let n: f64 = t.trim().parse().ok()?;
    n.is_finite().then_some(n)
}

fn parse_paint(v: &str) -> Option<Option<Rgba8>> {
    let t = v.trim();
    match t {
        "none" => return Some(None),
        "black" => return Some(Some(Rgba8::rgb(0, 0, 0))),
        "white" => return Some(Some(Rgba8::rgb(255, 255, 255))),
        _ => {}
    }
    let hex = t.strip_prefix('#')?;
    if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let h = |s: &str| u8::from_str_radix(s, 16).ok();
    match hex.len() {
        3 => {
            let d = |i: usize| h(&hex[i..i + 1]).map(|x| x * 17);
            Some(Some(Rgba8::rgb(d(0)?, d(1)?, d(2)?)))
        }
        6 => Some(Some(Rgba8::rgb(
            h(&hex[0..2])?,
            h(&hex[2..4])?,
            h(&hex[4..6])?,
        ))),
        _ => None,
    }
}

/// Comma/whitespace separated finite numbers.
fn parse_number_list(s: &str) -> Option<Vec<f64>> {
    s.split(|c: char| c == ',' || c.is_ascii_whitespace())
        .filter(|t| !t.is_empty())
        .map(|t| t.parse::<f64>().ok().filter(|v| v.is_finite()))
        .collect()
}

/// SVG transform list: matrix, translate, scale, rotate, skewX, skewY.
fn parse_transform(s: &str) -> Option<Affine> {
    let mut m = Affine::IDENTITY;
    let mut rest = s.trim();
    while !rest.is_empty() {
        let open = rest.find('(')?;
        let name = rest[..open].trim().trim_start_matches(',').trim();
        let close = rest[open..].find(')')? + open;
        let args = parse_number_list(&rest[open + 1..close])?;
        let t = match (name, args.as_slice()) {
            ("matrix", [a, b, c, d, e, f]) => Affine([*a, *b, *c, *d, *e, *f]),
            ("translate", [x]) => Affine([1.0, 0.0, 0.0, 1.0, *x, 0.0]),
            ("translate", [x, y]) => Affine([1.0, 0.0, 0.0, 1.0, *x, *y]),
            ("scale", [s]) => Affine([*s, 0.0, 0.0, *s, 0.0, 0.0]),
            ("scale", [x, y]) => Affine([*x, 0.0, 0.0, *y, 0.0, 0.0]),
            ("rotate", [a]) => rotation(*a),
            ("rotate", [a, cx, cy]) => Affine([1.0, 0.0, 0.0, 1.0, *cx, *cy])
                .then(rotation(*a))
                .then(Affine([1.0, 0.0, 0.0, 1.0, -cx, -cy])),
            ("skewX", [a]) => Affine([1.0, 0.0, a.to_radians().tan(), 1.0, 0.0, 0.0]),
            ("skewY", [a]) => Affine([1.0, a.to_radians().tan(), 0.0, 1.0, 0.0, 0.0]),
            _ => return None,
        };
        if !t.0.iter().all(|v| v.is_finite()) {
            return None;
        }
        m = m.then(t);
        rest = rest[close + 1..]
            .trim_start()
            .trim_start_matches(',')
            .trim_start();
    }
    Some(m)
}

fn rotation(deg: f64) -> Affine {
    let (s, c) = deg.to_radians().sin_cos();
    Affine([c, s, -s, c, 0.0, 0.0])
}

#[cfg(test)]
mod tests {
    use super::*;

    const L: SvgLimits = SvgLimits {
        max_elements: 100,
        max_depth: 8,
        max_path_commands: 100,
    };

    fn svg(body: &str) -> String {
        format!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 50">{body}</svg>"#)
    }

    #[test]
    fn parses_shapes_with_inherited_style() {
        let doc = parse_svg(
            &svg(r##"<title>Logo</title><!-- c -->
              <g fill="#f00" stroke="#00FF00" stroke-width="2" opacity="0.5" transform="translate(10 5) scale(2)">
                <rect x="1" y="2" width="10" height="20" rx="3"/>
                <circle cx="5" cy="5" r="4" fill="none"/>
                <path d="M0 0 L10 10" fill-rule="evenodd" stroke-opacity="0.5"/>
                <polygon points="0,0 10,0 5,5"/>
              </g>"##),
            L,
        )
        .expect("valid");
        assert_eq!(doc.view_box, [0.0, 0.0, 100.0, 50.0]);
        let SvgNode::Group {
            transform,
            opacity,
            children,
        } = &doc.children[0]
        else {
            panic!("group")
        };
        assert_eq!(*opacity, 0.5);
        assert_eq!(transform.0, [2.0, 0.0, 0.0, 2.0, 10.0, 5.0]);
        assert_eq!(children.len(), 4);
        let SvgNode::Shape {
            geometry,
            fill,
            stroke,
            ..
        } = &children[0]
        else {
            panic!()
        };
        assert_eq!(
            *geometry,
            SvgGeometry::Rect {
                x: 1.0,
                y: 2.0,
                w: 10.0,
                h: 20.0,
                rx: 3.0,
                ry: 3.0
            }
        );
        assert_eq!(*fill, Some(Rgba8::rgb(255, 0, 0)));
        assert_eq!(
            stroke.as_ref().map(|s| (s.color, s.width)),
            Some((Rgba8::rgb(0, 255, 0), 2.0))
        );
        let SvgNode::Shape { fill, .. } = &children[1] else {
            panic!()
        };
        assert_eq!(*fill, None);
        let SvgNode::Shape {
            fill_rule, stroke, ..
        } = &children[2]
        else {
            panic!()
        };
        assert_eq!(*fill_rule, FillRule::EvenOdd);
        assert_eq!(stroke.as_ref().map(|s| s.color.a), Some(128));
        let SvgNode::Shape { geometry, .. } = &children[3] else {
            panic!()
        };
        assert!(matches!(geometry, SvgGeometry::Path(c) if c.last() == Some(&PathCmd::Close)));
    }

    #[test]
    fn transforms() {
        let t = parse_transform("rotate(90 10 10)").expect("rotate");
        // (20,10) rotates about (10,10) by +90° → (10,20)
        let [a, b, c, d, e, f] = t.0;
        let (x, y) = (a * 20.0 + c * 10.0 + e, b * 20.0 + d * 10.0 + f);
        assert!(
            (x - 10.0).abs() < 1e-9 && (y - 20.0).abs() < 1e-9,
            "{x},{y}"
        );
        assert_eq!(
            parse_transform("translate(1,2), scale(3)").map(|t| t.0),
            Some([3.0, 0.0, 0.0, 3.0, 1.0, 2.0])
        );
        assert!(parse_transform("perspective(2)").is_none());
        assert!(parse_transform("translate(1").is_none());
    }

    fn rejects(body_or_doc: &str, needle: &str) {
        let full = ["<svg", "<?xml", "<!DOCTYPE"]
            .iter()
            .any(|p| body_or_doc.starts_with(p));
        let text = if full {
            body_or_doc.to_string()
        } else {
            svg(body_or_doc)
        };
        match parse_svg(&text, L) {
            Err(e) => assert!(e.message.contains(needle), "{needle:?} not in {e}"),
            Ok(_) => panic!("accepted: {text}"),
        }
    }

    #[test]
    fn rejects_unsafe_and_unsupported_content() {
        rejects("<script>alert(1)</script>", "<script> is not supported");
        rejects(
            r#"<foreignObject width="10" height="10"></foreignObject>"#,
            "<foreignObject> is not supported",
        );
        rejects(
            r#"<image href="x.png" width="1" height="1"/>"#,
            "<image> is not supported",
        );
        rejects(r##"<use href="#a"/>"##, "<use> is not supported");
        rejects("<style>rect{fill:red}</style>", "<style> is not supported");
        rejects(
            r#"<rect width="1" height="1" style="fill:red"/>"#,
            "attribute 'style'",
        );
        rejects(
            r#"<rect width="1" height="1" onclick="x()"/>"#,
            "attribute 'onclick'",
        );
        rejects(
            r##"<rect width="1" height="1" fill="url(#g)"/>"##,
            "unsupported paint",
        );
        rejects(
            r#"<path d="M0 0 A5 5 0 0 1 10 10"/>"#,
            "unsupported path command 'A'",
        );
        rejects(r#"<rect width="50%" height="1"/>"#, "invalid number");
        rejects(r#"<rect width="-1" height="1"/>"#, "must not be negative");
        rejects(r#"<g><svg viewBox="0 0 1 1"/></g>"#, "nested <svg>");
        rejects(
            r#"<rect width="1" height="1"><rect width="1" height="1"/></rect>"#,
            "must not have child elements",
        );
        rejects("hello", "unexpected text content");
        rejects(
            r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" viewBox="0 0 1 1"><rect width="1" height="1" xlink:href="x"/></svg>"#,
            "namespaced attribute",
        );
        rejects(r#"<svg viewBox="0 0 1 1"/>"#, "not in the SVG namespace");
        rejects(
            r#"<svg xmlns="http://www.w3.org/2000/svg"/>"#,
            "requires a viewBox",
        );
        rejects(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 0 1"/>"#,
            "invalid viewBox",
        );
        rejects(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1 1" preserveAspectRatio="none"/>"#,
            "preserveAspectRatio",
        );
        rejects(
            r#"<?xml-stylesheet href="a.css"?><svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1 1"/>"#,
            "processing instructions",
        );
        rejects(
            r#"<!DOCTYPE svg [<!ENTITY a "aaaa">]><svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1 1"/>"#,
            "XML error",
        );
    }

    #[test]
    fn limits() {
        let many: String = (0..101)
            .map(|_| r#"<rect width="1" height="1"/>"#)
            .collect();
        rejects(&many, "more than 100 elements");
        let deep = format!("{}{}", "<g>".repeat(9), "</g>".repeat(9));
        rejects(&deep, "nesting deeper than 8");
    }
}
