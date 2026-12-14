//! CPU rasterizer of `mesh` layers (3D.2): triangles with a depth buffer,
//! 2x2 supersampling, per-pixel Lambert + Blinn-Phong lighting and
//! shadow maps for directional lights. Deterministic: no threads, f64 math
//! for geometry, a fixed sample pattern.

use fluxframe_core::{linear_to_srgb, srgb_to_linear, Light, Material};
use skia_safe::{IRect, Matrix};

use crate::{
    composite::Budget,
    solid::{cross, dot, normalize, sub, tri_color, Geometry, V3},
    three::{Mat4, View},
    RenderError,
};

/// Samples per pixel along each axis.
const SS: i64 = 2;
/// Nearest projective depth drawn (fraction of the focal length).
pub(crate) const NEAR_W: f64 = 0.05;
/// Shadow map size range (texels per side); twice the larger frame side.
const SHADOW_SIZE: (usize, usize) = (256, 2048);

/// Shadow map size for a `width`x`height` frame.
pub(crate) fn shadow_size(width: u32, height: u32) -> usize {
    (2 * width.max(height) as usize).clamp(SHADOW_SIZE.0, SHADOW_SIZE.1)
}

/// A triangle after culling and near clipping, in device space.
#[derive(Debug, Clone, Copy)]
struct Vert {
    /// Device pixels.
    x: f64,
    y: f64,
    /// Projective depth (larger = farther).
    w: f64,
    pos: V3,
    nrm: V3,
}

struct Tri {
    v: [Vert; 3],
    /// Linear RGB and alpha.
    color: [f64; 4],
}

/// Lights and their shadow maps (`shadows[i]` belongs to `lights[i]`).
pub(crate) struct Lighting<'a> {
    pub lights: &'a [Light],
    pub shadows: &'a [Option<ShadowMap>],
}

/// Premultiplied RGBA8 pixels of `rect` (device pixels).
pub(crate) struct Raster {
    pub pixels: Vec<u8>,
    pub rect: IRect,
}

/// Rasterize mesh `g` placed by `world`, seen through `view`, into device
/// space (`device` maps scene pixels to device pixels, affine), clipped to
/// `clip`. `None` if nothing is visible.
#[allow(clippy::too_many_arguments)]
pub(crate) fn render(
    g: &Geometry,
    world: &Mat4,
    view: &View,
    material: &Material,
    lighting: &Lighting,
    device: &Matrix,
    clip: IRect,
    budget: &mut Budget,
) -> Result<Option<Raster>, RenderError> {
    let Some(nm) = world.normal_matrix() else {
        return Ok(None); // flattened to nothing
    };
    let cam = view.camera_position();
    let d = |x: f64, y: f64| {
        let m = |i: usize| f64::from(device[i]);
        (m(0) * x + m(1) * y + m(2), m(3) * x + m(4) * y + m(5))
    };
    let pos: Vec<V3> = g.positions.iter().map(|&p| world.point(p)).collect();
    let nrm: Vec<V3> = g
        .normals
        .iter()
        .map(|n| normalize([0, 1, 2].map(|i| dot(nm[i], *n))))
        .collect();
    let clipc: Vec<V3> = pos.iter().map(|&p| view.clip(p)).collect();

    let mut tris: Vec<Tri> = Vec::new();
    for (i, t) in g.tris.iter().enumerate() {
        let [a, b, c] = t.map(|k| k as usize);
        let face_n = cross(sub(pos[b], pos[a]), sub(pos[c], pos[a]));
        let front = dot(face_n, sub(cam, pos[a])) > 0.0;
        if !front && !g.double_sided {
            continue;
        }
        let flip = if front { 1.0 } else { -1.0 };
        let base = tri_color(g, i, material.color, material.face_colors.as_ref());
        let color = [
            srgb_to_linear(base.r),
            srgb_to_linear(base.g),
            srgb_to_linear(base.b),
            f64::from(base.a) / 255.0,
        ];
        // (clip xyz, pos, nrm) per corner, then near clipping.
        let corner = |k: usize| {
            let n = nrm[k];
            (clipc[k], pos[k], [n[0] * flip, n[1] * flip, n[2] * flip])
        };
        let poly = near_clip([corner(a), corner(b), corner(c)]);
        if poly.len() < 3 {
            continue;
        }
        let verts: Vec<Vert> = poly
            .iter()
            .map(|&(c, p, n)| {
                let (x, y) = d(c[0] / c[2], c[1] / c[2]);
                Vert {
                    x,
                    y,
                    w: c[2],
                    pos: p,
                    nrm: n,
                }
            })
            .collect();
        for k in 1..verts.len() - 1 {
            tris.push(Tri {
                v: [verts[0], verts[k], verts[k + 1]],
                color,
            });
        }
    }
    if tris.is_empty() {
        return Ok(None);
    }

    // Device bounds of all triangles, clipped.
    let (mut x0, mut y0, mut x1, mut y1) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
    for t in &tris {
        for v in &t.v {
            x0 = x0.min(v.x);
            y0 = y0.min(v.y);
            x1 = x1.max(v.x);
            y1 = y1.max(v.y);
        }
    }
    if !(x0.is_finite() && y0.is_finite() && x1.is_finite() && y1.is_finite()) {
        return Ok(None);
    }
    let clamp = |v: f64, lo: i32, hi: i32| v.clamp(f64::from(lo), f64::from(hi)) as i32;
    let rect = IRect::from_ltrb(
        clamp(x0.floor(), clip.left, clip.right),
        clamp(y0.floor(), clip.top, clip.bottom),
        clamp(x1.ceil(), clip.left, clip.right),
        clamp(y1.ceil(), clip.top, clip.bottom),
    );
    if rect.is_empty() {
        return Ok(None);
    }
    let (rw, rh) = (i64::from(rect.width()), i64::from(rect.height()));
    let (sw, sh) = (rw * SS, rh * SS);
    let samples = (sw * sh) as usize;
    // Depth (f32) + triangle id (u32) per sample, then RGBA8 per pixel.
    let bytes = samples as u64 * 8 + (rw * rh) as u64 * 4;
    budget.charge_bytes(bytes)?;
    let mut depth = vec![f32::INFINITY; samples];
    let mut ids = vec![u32::MAX; samples];
    let (ox, oy) = (f64::from(rect.left), f64::from(rect.top));
    let ss = SS as f64;

    for (ti, t) in tris.iter().enumerate() {
        let [a, b, c] = t.v;
        let area = edge(a.x, a.y, b.x, b.y, c.x, c.y);
        if area.abs() < 1e-12 {
            continue;
        }
        // Sample-space bounds: sample (i, j) sits at device
        // (ox + (i + 0.5) / SS, oy + (j + 0.5) / SS).
        let to_s = |v: f64, o: f64| (v - o) * ss - 0.5;
        let sx0 = to_s(a.x.min(b.x).min(c.x), ox).ceil().max(0.0) as i64;
        let sy0 = to_s(a.y.min(b.y).min(c.y), oy).ceil().max(0.0) as i64;
        let sx1 = (to_s(a.x.max(b.x).max(c.x), ox).floor() as i64).min(sw - 1);
        let sy1 = (to_s(a.y.max(b.y).max(c.y), oy).floor() as i64).min(sh - 1);
        for sj in sy0..=sy1 {
            let py = oy + (sj as f64 + 0.5) / ss;
            for si in sx0..=sx1 {
                let px = ox + (si as f64 + 0.5) / ss;
                let Some(l) = bary(&t.v, area, px, py) else {
                    continue;
                };
                let iw = l[0] / a.w + l[1] / b.w + l[2] / c.w;
                let z = (1.0 / iw) as f32;
                let k = (sj * sw + si) as usize;
                if z < depth[k] {
                    depth[k] = z;
                    ids[k] = ti as u32;
                }
            }
        }
    }

    // Resolve: shade each pixel once per distinct triangle among its samples.
    let mut pixels = vec![0u8; (rw * rh * 4) as usize];
    let mut cache: Vec<(u32, [f64; 4])> = Vec::with_capacity(4);
    for pj in 0..rh {
        for pi in 0..rw {
            cache.clear();
            let mut acc = [0.0f64; 4];
            let mut covered = 0u32;
            for dj in 0..SS {
                for di in 0..SS {
                    let k = ((pj * SS + dj) * sw + pi * SS + di) as usize;
                    let id = ids[k];
                    if id == u32::MAX {
                        continue;
                    }
                    covered += 1;
                    let rgba = match cache.iter().find(|(c, _)| *c == id) {
                        Some((_, v)) => *v,
                        None => {
                            // Shade at the pixel center when inside the
                            // triangle's plane extension: barycentrics are
                            // affine, so outside values extrapolate safely
                            // but are clamped to the triangle.
                            let t = &tris[id as usize];
                            let px = ox + pi as f64 + 0.5;
                            let py = oy + pj as f64 + 0.5;
                            let v = shade(t, px, py, cam, material, lighting);
                            cache.push((id, v));
                            v
                        }
                    };
                    for (a, v) in acc.iter_mut().zip(rgba) {
                        *a += v;
                    }
                }
            }
            if covered == 0 {
                continue;
            }
            let n = (SS * SS) as f64;
            let o = ((pj * rw + pi) * 4) as usize;
            for (ch, v) in acc.iter().enumerate() {
                pixels[o + ch] = (v / n * 255.0).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    budget.release_bytes(samples as u64 * 8);
    // The pixel buffer stays charged until the caller has drawn it.
    Ok(Some(Raster { pixels, rect }))
}

/// Bytes still charged for a returned raster (release after drawing).
pub(crate) fn raster_bytes(r: &Raster) -> u64 {
    r.pixels.len() as u64
}

fn edge(ax: f64, ay: f64, bx: f64, by: f64, px: f64, py: f64) -> f64 {
    (bx - ax) * (py - ay) - (by - ay) * (px - ax)
}

/// Screen-space barycentrics of `(px, py)`, or `None` if outside. Edges
/// follow a top-left style rule (ties go to one side) so shared edges are
/// covered once.
fn bary(v: &[Vert; 3], area: f64, px: f64, py: f64) -> Option<[f64; 3]> {
    let [a, b, c] = v;
    let s = area.signum();
    let w0 = edge(b.x, b.y, c.x, c.y, px, py) * s;
    let w1 = edge(c.x, c.y, a.x, a.y, px, py) * s;
    let w2 = edge(a.x, a.y, b.x, b.y, px, py) * s;
    let inside = |w: f64, (x0, y0, x1, y1): (f64, f64, f64, f64)| {
        if w > 0.0 {
            return true;
        }
        if w < 0.0 {
            return false;
        }
        // On the edge: include top and left edges only.
        let (dx, dy) = ((x1 - x0) * s, (y1 - y0) * s);
        dy < 0.0 || (dy == 0.0 && dx > 0.0)
    };
    if !(inside(w0, (b.x, b.y, c.x, c.y))
        && inside(w1, (c.x, c.y, a.x, a.y))
        && inside(w2, (a.x, a.y, b.x, b.y)))
    {
        return None;
    }
    let sum = w0 + w1 + w2;
    Some([w0 / sum, w1 / sum, w2 / sum])
}

/// Premultiplied sRGB color (0..1) of triangle `t` seen at device `(px, py)`.
fn shade(t: &Tri, px: f64, py: f64, cam: V3, material: &Material, lighting: &Lighting) -> [f64; 4] {
    let [a, b, c] = &t.v;
    let area = edge(a.x, a.y, b.x, b.y, c.x, c.y);
    let l = {
        let e = |p: &Vert, q: &Vert| edge(p.x, p.y, q.x, q.y, px, py) / area;
        [e(b, c), e(c, a), e(a, b)]
    };
    // Clamp to the triangle (pixel centers of edge pixels may lie outside).
    let l = {
        let m = l.map(|v| v.max(0.0));
        let s = m[0] + m[1] + m[2];
        if s > 0.0 {
            m.map(|v| v / s)
        } else {
            [1.0 / 3.0; 3]
        }
    };
    // Perspective-correct weights.
    let q = [l[0] / a.w, l[1] / b.w, l[2] / c.w];
    let qs = q[0] + q[1] + q[2];
    let wgt = q.map(|v| v / qs);
    let mix = |f: &dyn Fn(&Vert) -> V3| {
        let (fa, fb, fc) = (f(a), f(b), f(c));
        [0, 1, 2].map(|i| fa[i] * wgt[0] + fb[i] * wgt[1] + fc[i] * wgt[2])
    };
    let p = mix(&|v| v.pos);
    let n = normalize(mix(&|v| v.nrm));
    let rgb = light(
        p,
        n,
        cam,
        [t.color[0], t.color[1], t.color[2]],
        material,
        lighting,
    );
    let alpha = t.color[3];
    [
        linear_to_srgb(rgb[0]) * alpha,
        linear_to_srgb(rgb[1]) * alpha,
        linear_to_srgb(rgb[2]) * alpha,
        alpha,
    ]
}

/// Linear RGB leaving surface point `p` (normal `n`) toward the camera.
fn light(p: V3, n: V3, cam: V3, base: V3, m: &Material, lighting: &Lighting) -> V3 {
    let e = m.emissive;
    let mut out = [
        srgb_to_linear(e.r),
        srgb_to_linear(e.g),
        srgb_to_linear(e.b),
    ];
    let v = normalize(sub(cam, p));
    let gloss = (1.0 - m.roughness).powi(2);
    let shininess = 2.0 + gloss * 254.0;
    // No highlight at roughness 1.
    let ks = 0.5 * gloss;
    let mut add = |c: V3, f: f64| {
        for i in 0..3 {
            out[i] += c[i] * f;
        }
    };
    for (i, light) in lighting.lights.iter().enumerate() {
        let (lc, ldir, atten) = match light {
            Light::Ambient { color } => {
                add(
                    [color[0] * base[0], color[1] * base[1], color[2] * base[2]],
                    1.0,
                );
                continue;
            }
            Light::Directional {
                color, direction, ..
            } => (*color, direction.map(|x| -x), 1.0),
            Light::Point {
                color,
                position,
                range,
            } => {
                let d = sub(*position, p);
                let dist = dot(d, d).sqrt();
                let att = match range {
                    Some(r) => (1.0 - dist / r).max(0.0),
                    None => 1.0,
                };
                (*color, normalize(d), att)
            }
        };
        let ndl = dot(n, ldir);
        if ndl <= 0.0 || atten <= 0.0 {
            continue;
        }
        let vis = match lighting.shadows.get(i).and_then(Option::as_ref) {
            Some(sm) => sm.visibility(p, n, ndl),
            None => 1.0,
        };
        if vis <= 0.0 {
            continue;
        }
        let h = normalize([ldir[0] + v[0], ldir[1] + v[1], ldir[2] + v[2]]);
        let spec = ks * dot(n, h).max(0.0).powf(shininess);
        let k = ndl * vis * atten;
        add(
            [
                lc[0] * (base[0] * k + spec * vis * atten),
                lc[1] * (base[1] * k + spec * vis * atten),
                lc[2] * (base[2] * k + spec * vis * atten),
            ],
            1.0,
        );
    }
    out
}

/// Near clipping (Sutherland–Hodgman against `w >= NEAR_W`) of a triangle
/// given as (clip xyz, position, normal) per corner.
fn near_clip(tri: [(V3, V3, V3); 3]) -> Vec<(V3, V3, V3)> {
    if tri.iter().all(|c| c.0[2] >= NEAR_W) {
        return tri.to_vec();
    }
    let lerp = |a: V3, b: V3, k: f64| [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * k);
    let mut out = Vec::with_capacity(4);
    for i in 0..3 {
        let (a, b) = (tri[i], tri[(i + 1) % 3]);
        let (ia, ib) = (a.0[2] >= NEAR_W, b.0[2] >= NEAR_W);
        if ia {
            out.push(a);
        }
        if ia != ib {
            let k = (NEAR_W - a.0[2]) / (b.0[2] - a.0[2]);
            out.push((lerp(a.0, b.0, k), lerp(a.1, b.1, k), lerp(a.2, b.2, k)));
        }
    }
    out
}

/// Depth map seen along a directional light (orthographic).
pub(crate) struct ShadowMap {
    dir: V3,
    u: V3,
    v: V3,
    u0: f64,
    v0: f64,
    texel: f64,
    size: usize,
    depth: Vec<f32>,
}

impl ShadowMap {
    /// Bytes a shadow map of `size` texels per side holds.
    pub fn bytes(size: usize) -> u64 {
        (size * size * 4) as u64
    }

    /// `size`² map of the triangles of `casters` (geometry, world transform)
    /// along unit vector `dir`. `None` if there is nothing to cast.
    pub fn build(casters: &[(&Geometry, Mat4)], dir: V3, size: usize) -> Option<ShadowMap> {
        let up = if dir[1].abs() > 0.99 {
            [1.0, 0.0, 0.0]
        } else {
            [0.0, 1.0, 0.0]
        };
        let u = normalize(cross(dir, up));
        let v = cross(dir, u);
        let mut tris: Vec<[V3; 3]> = Vec::new();
        let (mut u0, mut v0, mut u1, mut v1) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
        for (g, m) in casters {
            let pts: Vec<V3> = g
                .positions
                .iter()
                .map(|&p| {
                    let w = m.point(p);
                    [dot(w, u), dot(w, v), dot(w, dir)]
                })
                .collect();
            for p in &pts {
                u0 = u0.min(p[0]);
                v0 = v0.min(p[1]);
                u1 = u1.max(p[0]);
                v1 = v1.max(p[1]);
            }
            for t in &g.tris {
                tris.push(t.map(|k| pts[k as usize]));
            }
        }
        if tris.is_empty() || !(u0.is_finite() && v1.is_finite()) {
            return None;
        }
        let span = (u1 - u0).max(v1 - v0).max(1e-6);
        let texel = span / (size as f64 - 4.0);
        let (u0, v0) = (u0 - 2.0 * texel, v0 - 2.0 * texel);
        let mut depth = vec![f32::INFINITY; size * size];
        for t in &tris {
            let s = t.map(|p| [(p[0] - u0) / texel, (p[1] - v0) / texel, p[2]]);
            let area = edge(s[0][0], s[0][1], s[1][0], s[1][1], s[2][0], s[2][1]);
            if area.abs() < 1e-12 {
                continue;
            }
            let lo = |k: usize| s[0][k].min(s[1][k]).min(s[2][k]);
            let hi = |k: usize| s[0][k].max(s[1][k]).max(s[2][k]);
            let (i0, i1) = (
                (lo(0) - 0.5).ceil().max(0.0) as usize,
                ((hi(0) - 0.5).floor() as i64).min(size as i64 - 1),
            );
            let (j0, j1) = (
                (lo(1) - 0.5).ceil().max(0.0) as usize,
                ((hi(1) - 0.5).floor() as i64).min(size as i64 - 1),
            );
            if i1 < 0 || j1 < 0 {
                continue;
            }
            for j in j0..=(j1 as usize) {
                let py = j as f64 + 0.5;
                for i in i0..=(i1 as usize) {
                    let px = i as f64 + 0.5;
                    let w0 = edge(s[1][0], s[1][1], s[2][0], s[2][1], px, py) / area;
                    let w1 = edge(s[2][0], s[2][1], s[0][0], s[0][1], px, py) / area;
                    let w2 = 1.0 - w0 - w1;
                    if w0 < 0.0 || w1 < 0.0 || w2 < 0.0 {
                        continue;
                    }
                    let z = (w0 * s[0][2] + w1 * s[1][2] + w2 * s[2][2]) as f32;
                    let k = j * size + i;
                    if z < depth[k] {
                        depth[k] = z;
                    }
                }
            }
        }
        Some(ShadowMap {
            dir,
            u,
            v,
            u0,
            v0,
            texel,
            size,
            depth,
        })
    }

    /// Fraction of light reaching `p` (normal `n`, `ndl` = n·L): 3x3
    /// percentage-closer filtering with normal-offset and slope bias.
    fn visibility(&self, p: V3, n: V3, ndl: f64) -> f64 {
        let off = self.texel * 1.5;
        let q = [p[0] + n[0] * off, p[1] + n[1] * off, p[2] + n[2] * off];
        let (pu, pv, pd) = (dot(q, self.u), dot(q, self.v), dot(q, self.dir));
        let tan = (1.0 - ndl * ndl).max(0.0).sqrt() / ndl.max(0.05);
        let bias = self.texel * (1.0 + tan.min(8.0));
        let ci = ((pu - self.u0) / self.texel - 0.5).round() as i64;
        let cj = ((pv - self.v0) / self.texel - 0.5).round() as i64;
        let mut lit = 0u32;
        for dj in -1..=1 {
            for di in -1..=1 {
                let (i, j) = (ci + di, cj + dj);
                let blocked = i >= 0
                    && j >= 0
                    && (i as usize) < self.size
                    && (j as usize) < self.size
                    && f64::from(self.depth[j as usize * self.size + i as usize]) < pd - bias;
                if !blocked {
                    lit += 1;
                }
            }
        }
        f64::from(lit) / 9.0
    }
}
