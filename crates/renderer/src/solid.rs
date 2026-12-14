//! Triangle meshes of `mesh` layers (3D.2), built once at setup in the
//! layer's local coordinates (x right, y down, z away from the viewer),
//! centered on the layer origin.

use fluxframe_core::{MeshShape, Rgba8};
use lyon_tessellation::{
    geom::point, path::Path as LyonPath, BuffersBuilder, FillOptions, FillRule as LyonFillRule,
    FillTessellator, FillVertex, VertexBuffers,
};
use skia_safe::{path::Iter as PathIter, path::Verb, Path, PathFillType, Point};

pub(crate) type V3 = [f64; 3];

/// Maximum triangles of one mesh.
pub(crate) const MAX_MESH_TRIANGLES: usize = 400_000;
/// Flattening: curve segments per pixel of control polygon length.
const FLATTEN_STEP: f32 = 3.0;
/// Adjacent side faces of an extrusion are smoothed below this angle.
const SMOOTH_ANGLE_DEG: f64 = 35.0;

/// Triangles with per-vertex normals. Triangles wind so that
/// `cross(b − a, c − a)` points outward.
#[derive(Debug, Clone, Default)]
pub(crate) struct Geometry {
    pub positions: Vec<V3>,
    pub normals: Vec<V3>,
    pub tris: Vec<[u32; 3]>,
    /// Per triangle: index into the material's face colors (box), or `None`.
    pub face: Vec<Option<u8>>,
    /// Draw both sides (planes); closed solids cull their back faces.
    pub double_sided: bool,
    pub min: V3,
    pub max: V3,
}

impl Geometry {
    fn vertex(&mut self, p: V3, n: V3) -> u32 {
        self.positions.push(p);
        self.normals.push(n);
        (self.positions.len() - 1) as u32
    }

    /// Add a triangle, wound so its geometric normal agrees with `toward`.
    fn tri(&mut self, a: u32, b: u32, c: u32, toward: V3, face: Option<u8>) {
        let (pa, pb, pc) = (
            self.positions[a as usize],
            self.positions[b as usize],
            self.positions[c as usize],
        );
        let n = cross(sub(pb, pa), sub(pc, pa));
        if dot(n, n) < 1e-18 {
            return; // degenerate
        }
        if dot(n, toward) >= 0.0 {
            self.tris.push([a, b, c]);
        } else {
            self.tris.push([a, c, b]);
        }
        self.face.push(face);
    }

    fn quad(&mut self, p: [V3; 4], n: V3, face: Option<u8>) {
        let i: Vec<u32> = p.iter().map(|&q| self.vertex(q, n)).collect();
        self.tri(i[0], i[1], i[2], n, face);
        self.tri(i[0], i[2], i[3], n, face);
    }

    fn finish(mut self) -> Geometry {
        let mut min = [f64::INFINITY; 3];
        let mut max = [f64::NEG_INFINITY; 3];
        for p in &self.positions {
            for k in 0..3 {
                min[k] = min[k].min(p[k]);
                max[k] = max[k].max(p[k]);
            }
        }
        if self.positions.is_empty() {
            (min, max) = ([0.0; 3], [0.0; 3]);
        }
        self.min = min;
        self.max = max;
        self
    }
}

pub(crate) fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

pub(crate) fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub(crate) fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

pub(crate) fn normalize(v: V3) -> V3 {
    let n = dot(v, v).sqrt();
    if n > 1e-12 && n.is_finite() {
        [v[0] / n, v[1] / n, v[2] / n]
    } else {
        [0.0, 0.0, -1.0]
    }
}

/// Mesh of a primitive shape. `outline` is the 2D outline of an extrusion
/// (already built from path data or text); `None` for other shapes.
pub(crate) fn build(shape: &MeshShape, outline: Option<&Path>) -> Result<Geometry, String> {
    let g = match shape {
        MeshShape::Box {
            width,
            height,
            depth,
        } => box_mesh(*width, *height, *depth),
        MeshShape::Sphere { radius, segments } => sphere(*radius, *segments),
        MeshShape::Cylinder {
            radius,
            height,
            segments,
        } => cylinder(*radius, *height, *segments),
        MeshShape::Plane { width, height } => {
            let (w, h) = (width / 2.0, height / 2.0);
            let mut g = Geometry {
                double_sided: true,
                ..Geometry::default()
            };
            g.quad(
                [[-w, -h, 0.0], [w, -h, 0.0], [w, h, 0.0], [-w, h, 0.0]],
                [0.0, 0.0, -1.0],
                None,
            );
            g
        }
        MeshShape::Extrude { depth, .. } => {
            let path = outline.ok_or("extrusion outline missing")?;
            extrude(path, *depth)?
        }
    };
    if g.tris.len() > MAX_MESH_TRIANGLES {
        return Err(format!(
            "{} triangles exceeds the limit of {MAX_MESH_TRIANGLES} per mesh",
            g.tris.len()
        ));
    }
    Ok(g.finish())
}

fn box_mesh(w: f64, h: f64, d: f64) -> Geometry {
    let (x, y, z) = (w / 2.0, h / 2.0, d / 2.0);
    let mut g = Geometry::default();
    // front, back, left, right, top, bottom (matches `faceColors`).
    let faces: [([V3; 4], V3); 6] = [
        (
            [[-x, -y, -z], [x, -y, -z], [x, y, -z], [-x, y, -z]],
            [0.0, 0.0, -1.0],
        ),
        (
            [[x, -y, z], [-x, -y, z], [-x, y, z], [x, y, z]],
            [0.0, 0.0, 1.0],
        ),
        (
            [[-x, -y, z], [-x, -y, -z], [-x, y, -z], [-x, y, z]],
            [-1.0, 0.0, 0.0],
        ),
        (
            [[x, -y, -z], [x, -y, z], [x, y, z], [x, y, -z]],
            [1.0, 0.0, 0.0],
        ),
        (
            [[-x, -y, z], [x, -y, z], [x, -y, -z], [-x, -y, -z]],
            [0.0, -1.0, 0.0],
        ),
        (
            [[-x, y, -z], [x, y, -z], [x, y, z], [-x, y, z]],
            [0.0, 1.0, 0.0],
        ),
    ];
    for (i, (p, n)) in faces.into_iter().enumerate() {
        g.quad(p, n, Some(i as u8));
    }
    g
}

fn sphere(r: f64, segments: u32) -> Geometry {
    let mut g = Geometry::default();
    let around = segments.max(3);
    let rings = (segments / 2).max(2);
    // Vertex grid: ring i (0 = top pole, y = −r) by meridian j.
    let mut idx = vec![0u32; ((rings + 1) * (around + 1)) as usize];
    for i in 0..=rings {
        let phi = std::f64::consts::PI * f64::from(i) / f64::from(rings);
        for j in 0..=around {
            let theta = std::f64::consts::TAU * f64::from(j) / f64::from(around);
            let n = [
                phi.sin() * theta.sin(),
                -phi.cos(),
                -phi.sin() * theta.cos(),
            ];
            idx[(i * (around + 1) + j) as usize] = g.vertex([n[0] * r, n[1] * r, n[2] * r], n);
        }
    }
    for i in 0..rings {
        for j in 0..around {
            let a = idx[(i * (around + 1) + j) as usize];
            let b = idx[(i * (around + 1) + j + 1) as usize];
            let c = idx[((i + 1) * (around + 1) + j + 1) as usize];
            let d = idx[((i + 1) * (around + 1) + j) as usize];
            // Outward = the position direction (centroid).
            let center = |g: &Geometry, k: &[u32]| {
                let mut s = [0.0; 3];
                for &v in k {
                    let p = g.positions[v as usize];
                    s = [s[0] + p[0], s[1] + p[1], s[2] + p[2]];
                }
                s
            };
            let o1 = center(&g, &[a, b, c]);
            g.tri(a, b, c, o1, None);
            let o2 = center(&g, &[a, c, d]);
            g.tri(a, c, d, o2, None);
        }
    }
    g
}

fn cylinder(r: f64, h: f64, segments: u32) -> Geometry {
    let mut g = Geometry::default();
    let n = segments.max(3);
    let y = h / 2.0;
    let ring = |j: u32| {
        let theta = std::f64::consts::TAU * f64::from(j) / f64::from(n);
        (theta.sin(), -theta.cos())
    };
    // Side, smooth.
    for j in 0..n {
        let (s0, c0) = ring(j);
        let (s1, c1) = ring(j + 1);
        let n0 = [s0, 0.0, c0];
        let n1 = [s1, 0.0, c1];
        let a = g.vertex([s0 * r, -y, c0 * r], n0);
        let b = g.vertex([s1 * r, -y, c1 * r], n1);
        let c = g.vertex([s1 * r, y, c1 * r], n1);
        let d = g.vertex([s0 * r, y, c0 * r], n0);
        let out = [s0 + s1, 0.0, c0 + c1];
        g.tri(a, b, c, out, None);
        g.tri(a, c, d, out, None);
    }
    // Caps (top is −y).
    for (cy, ny) in [(-y, -1.0), (y, 1.0)] {
        let nrm = [0.0, ny, 0.0];
        let center = g.vertex([0.0, cy, 0.0], nrm);
        for j in 0..n {
            let (s0, c0) = ring(j);
            let (s1, c1) = ring(j + 1);
            let a = g.vertex([s0 * r, cy, c0 * r], nrm);
            let b = g.vertex([s1 * r, cy, c1 * r], nrm);
            g.tri(center, a, b, nrm, None);
        }
    }
    g
}

/// Closed polylines of `path` (curves flattened).
pub(crate) fn flatten(path: &Path) -> Vec<Vec<(f64, f64)>> {
    let mut out: Vec<Vec<(f64, f64)>> = Vec::new();
    let mut cur: Vec<(f64, f64)> = Vec::new();
    let mut it = PathIter::new(path, true);
    let pt = |p: Point| (f64::from(p.x), f64::from(p.y));
    let steps = |pts: &[Point]| {
        let len: f32 = pts.windows(2).map(|w| (w[1] - w[0]).length()).sum();
        ((len / FLATTEN_STEP).ceil() as usize).clamp(2, 64)
    };
    while let Some((verb, pts)) = it.next() {
        match verb {
            Verb::Move => {
                if cur.len() >= 3 {
                    out.push(std::mem::take(&mut cur));
                }
                cur.clear();
                cur.push(pt(pts[0]));
            }
            Verb::Line => cur.push(pt(pts[1])),
            Verb::Quad | Verb::Conic => {
                let w = if verb == Verb::Conic {
                    f64::from(it.conic_weight().unwrap_or(1.0))
                } else {
                    1.0
                };
                let (p0, p1, p2) = (pt(pts[0]), pt(pts[1]), pt(pts[2]));
                let n = steps(&pts);
                for k in 1..=n {
                    let t = k as f64 / n as f64;
                    let (a, b, c) = ((1.0 - t) * (1.0 - t), 2.0 * t * (1.0 - t) * w, t * t);
                    let den = a + b + c;
                    cur.push((
                        (a * p0.0 + b * p1.0 + c * p2.0) / den,
                        (a * p0.1 + b * p1.1 + c * p2.1) / den,
                    ));
                }
            }
            Verb::Cubic => {
                let (p0, p1, p2, p3) = (pt(pts[0]), pt(pts[1]), pt(pts[2]), pt(pts[3]));
                let n = steps(&pts);
                for k in 1..=n {
                    let t = k as f64 / n as f64;
                    let u = 1.0 - t;
                    let (a, b, c, d) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
                    cur.push((
                        a * p0.0 + b * p1.0 + c * p2.0 + d * p3.0,
                        a * p0.1 + b * p1.1 + c * p2.1 + d * p3.1,
                    ));
                }
            }
            Verb::Close => {
                if cur.len() >= 3 {
                    out.push(std::mem::take(&mut cur));
                }
                cur.clear();
            }
            Verb::Done => break,
        }
    }
    if cur.len() >= 3 {
        out.push(cur);
    }
    // Drop repeated points (including a closing point equal to the first).
    for c in &mut out {
        c.dedup_by(|a, b| (a.0 - b.0).abs() < 1e-6 && (a.1 - b.1).abs() < 1e-6);
        while c.len() > 1 {
            let (f, l) = (c[0], c[c.len() - 1]);
            if (f.0 - l.0).abs() < 1e-6 && (f.1 - l.1).abs() < 1e-6 {
                c.pop();
            } else {
                break;
            }
        }
    }
    out.retain(|c| c.len() >= 3);
    out
}

/// Extrude the filled area of `path` along z, centered on its bounds.
fn extrude(path: &Path, depth: f64) -> Result<Geometry, String> {
    let contours = flatten(path);
    if contours.is_empty() {
        return Err("the outline is empty".into());
    }
    let (mut x0, mut y0, mut x1, mut y1) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
    for c in &contours {
        for &(x, y) in c {
            x0 = x0.min(x);
            y0 = y0.min(y);
            x1 = x1.max(x);
            y1 = y1.max(y);
        }
    }
    let (cx, cy, z) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0, depth / 2.0);
    let mut g = Geometry::default();

    // Caps: tessellate the fill (with holes and the path's fill rule).
    let mut b = LyonPath::builder();
    for c in &contours {
        b.begin(point(c[0].0 as f32, c[0].1 as f32));
        for &(x, y) in &c[1..] {
            b.line_to(point(x as f32, y as f32));
        }
        b.end(true);
    }
    let lyon_path = b.build();
    let rule = match path.fill_type() {
        PathFillType::EvenOdd | PathFillType::InverseEvenOdd => LyonFillRule::EvenOdd,
        _ => LyonFillRule::NonZero,
    };
    let mut buffers: VertexBuffers<(f64, f64), u32> = VertexBuffers::new();
    FillTessellator::new()
        .tessellate_path(
            &lyon_path,
            &FillOptions::tolerance(0.1).with_fill_rule(rule),
            &mut BuffersBuilder::new(&mut buffers, |v: FillVertex| {
                let p = v.position();
                (f64::from(p.x), f64::from(p.y))
            }),
        )
        .map_err(|e| format!("cannot triangulate the outline: {e:?}"))?;
    for (cz, nz) in [(-z, -1.0), (z, 1.0)] {
        let nrm = [0.0, 0.0, nz];
        let base = g.positions.len() as u32;
        for &(x, y) in &buffers.vertices {
            g.vertex([x - cx, y - cy, cz], nrm);
        }
        for t in buffers.indices.chunks_exact(3) {
            g.tri(base + t[0], base + t[1], base + t[2], nrm, None);
        }
    }

    // Sides: one quad per contour edge, facing out of the filled area.
    let inside = |x: f64, y: f64| path.contains((x as f32, y as f32));
    for c in &contours {
        let n = c.len();
        // Outward normal of each edge i (c[i] → c[i+1]).
        let edge_n: Vec<Option<V3>> = (0..n)
            .map(|i| {
                let (a, b) = (c[i], c[(i + 1) % n]);
                let (dx, dy) = (b.0 - a.0, b.1 - a.1);
                let len = (dx * dx + dy * dy).sqrt();
                if len < 1e-9 {
                    return None;
                }
                let nrm = [dy / len, -dx / len, 0.0];
                // Probe just beside the edge midpoint.
                let (mx, my) = ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
                let eps = (len * 0.25).min(0.05);
                let out_in = inside(mx + nrm[0] * eps, my + nrm[1] * eps);
                let in_in = inside(mx - nrm[0] * eps, my - nrm[1] * eps);
                Some(match (out_in, in_in) {
                    (false, true) => nrm,
                    (true, false) => [-nrm[0], -nrm[1], 0.0],
                    _ => return None, // edge inside or outside the fill: no wall
                })
            })
            .collect();
        let cos_smooth = SMOOTH_ANGLE_DEG.to_radians().cos();
        // Vertex normal at the start (end) of edge i: averaged with the
        // previous (next) edge when the corner is smooth.
        let corner = |i: usize, other: usize| -> Option<V3> {
            let a = edge_n[i]?;
            match edge_n[other] {
                Some(b) if dot(a, b) >= cos_smooth => {
                    Some(normalize([a[0] + b[0], a[1] + b[1], 0.0]))
                }
                _ => Some(a),
            }
        };
        for i in 0..n {
            let Some(face_n) = edge_n[i] else { continue };
            let (a, b) = (c[i], c[(i + 1) % n]);
            let na = corner(i, (i + n - 1) % n).unwrap_or(face_n);
            let nb = corner(i, (i + 1) % n).unwrap_or(face_n);
            let v0 = g.vertex([a.0 - cx, a.1 - cy, -z], na);
            let v1 = g.vertex([b.0 - cx, b.1 - cy, -z], nb);
            let v2 = g.vertex([b.0 - cx, b.1 - cy, z], nb);
            let v3 = g.vertex([a.0 - cx, a.1 - cy, z], na);
            g.tri(v0, v1, v2, face_n, None);
            g.tri(v0, v2, v3, face_n, None);
        }
    }
    Ok(g)
}

/// Color of triangle `i` (box face colors or the material color).
pub(crate) fn tri_color(g: &Geometry, i: usize, base: Rgba8, faces: Option<&[Rgba8; 6]>) -> Rgba8 {
    match (g.face.get(i).copied().flatten(), faces) {
        (Some(f), Some(fc)) => fc.get(usize::from(f)).copied().unwrap_or(base),
        _ => base,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Signed volume via the divergence theorem: positive iff the closed
    /// mesh winds outward.
    fn volume(g: &Geometry) -> f64 {
        g.tris
            .iter()
            .map(|t| {
                let [a, b, c] = t.map(|i| g.positions[i as usize]);
                dot(a, cross(b, c)) / 6.0
            })
            .sum()
    }

    #[test]
    fn closed_primitives_wind_outward_with_the_right_volume() {
        let b = build(
            &MeshShape::Box {
                width: 2.0,
                height: 3.0,
                depth: 4.0,
            },
            None,
        )
        .expect("box");
        assert!((volume(&b) - 24.0).abs() < 1e-9, "{}", volume(&b));
        assert_eq!(b.tris.len(), 12);
        let s = build(
            &MeshShape::Sphere {
                radius: 10.0,
                segments: 96,
            },
            None,
        )
        .expect("sphere");
        let exact = 4.0 / 3.0 * std::f64::consts::PI * 1000.0;
        assert!((volume(&s) / exact - 1.0).abs() < 0.01, "{}", volume(&s));
        let c = build(
            &MeshShape::Cylinder {
                radius: 1.0,
                height: 2.0,
                segments: 128,
            },
            None,
        )
        .expect("cylinder");
        let exact = std::f64::consts::PI * 2.0;
        assert!((volume(&c) / exact - 1.0).abs() < 0.01);
        assert_eq!((c.min, c.max), ([-1.0, -1.0, -1.0], [1.0, 1.0, 1.0]));
    }

    #[test]
    fn extruded_ring_has_a_hole_and_outward_walls() {
        // 10x10 square with a 4x4 hole (evenodd): area 84, depth 2 → 168.
        let mut b = skia_safe::PathBuilder::new();
        b.add_rect(skia_safe::Rect::from_xywh(0.0, 0.0, 10.0, 10.0), None, None);
        b.add_rect(skia_safe::Rect::from_xywh(3.0, 3.0, 4.0, 4.0), None, None);
        b.set_fill_type(PathFillType::EvenOdd);
        let p = b.detach();
        let g = build(
            &MeshShape::Extrude {
                source: fluxframe_core::ExtrudeSource::Path(fluxframe_core::LocalPath {
                    commands: Vec::new(),
                    fill_rule: fluxframe_core::FillRule::EvenOdd,
                }),
                depth: 2.0,
            },
            Some(&p),
        )
        .expect("extrude");
        assert!((volume(&g) - 168.0).abs() < 1e-6, "{}", volume(&g));
        assert_eq!((g.min, g.max), ([-5.0, -5.0, -1.0], [5.0, 5.0, 1.0]));
    }

    #[test]
    fn curves_flatten_close_to_the_true_outline() {
        let mut b = skia_safe::PathBuilder::new();
        b.add_circle((0.0, 0.0), 50.0, None);
        let p = b.detach();
        let c = flatten(&p);
        assert_eq!(c.len(), 1);
        for &(x, y) in &c[0] {
            assert!(((x * x + y * y).sqrt() - 50.0).abs() < 0.05);
        }
        assert!(c[0].len() >= 40);
    }
}
