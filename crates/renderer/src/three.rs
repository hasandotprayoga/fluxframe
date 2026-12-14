//! 3D layers (3D.1): every 3D layer is a flat plane placed in a world with
//! x right, y down and z away from the viewer, seen through the scene
//! camera. A plane's content is drawn in its own 2D coordinates, so the
//! whole camera and world transform reduces to one 3x3 projective matrix per
//! layer, and the 2D renderer (text, images, effects, masks, cache) draws it
//! unchanged.
//!
//! All math is f64 and deterministic; the result is rounded to Skia's f32
//! matrix once.

use fluxframe_core::{CameraState, NodeState};
use skia_safe::Matrix;

pub(crate) type V3 = [f64; 3];

/// Row-major 4x4 matrix acting on column vectors `(x, y, z, 1)`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Mat4(pub [[f64; 4]; 4]);

impl Mat4 {
    pub const IDENTITY: Mat4 = Mat4([
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ]);

    pub fn mul(&self, o: &Mat4) -> Mat4 {
        let mut r = [[0.0; 4]; 4];
        for (i, row) in r.iter_mut().enumerate() {
            for (j, v) in row.iter_mut().enumerate() {
                *v = (0..4).map(|k| self.0[i][k] * o.0[k][j]).sum();
            }
        }
        Mat4(r)
    }

    fn translate(x: f64, y: f64, z: f64) -> Mat4 {
        let mut m = Mat4::IDENTITY;
        m.0[0][3] = x;
        m.0[1][3] = y;
        m.0[2][3] = z;
        m
    }

    fn scale(x: f64, y: f64, z: f64) -> Mat4 {
        let mut m = Mat4::IDENTITY;
        m.0[0][0] = x;
        m.0[1][1] = y;
        m.0[2][2] = z;
        m
    }

    /// Clockwise on screen (y down), like 2D `rotation`.
    fn rot_z(deg: f64) -> Mat4 {
        let (s, c) = deg.to_radians().sin_cos();
        let mut m = Mat4::IDENTITY;
        m.0[0] = [c, -s, 0.0, 0.0];
        m.0[1] = [s, c, 0.0, 0.0];
        m
    }

    /// Positive turns the right side away from the viewer (+z).
    fn rot_y(deg: f64) -> Mat4 {
        let (s, c) = deg.to_radians().sin_cos();
        let mut m = Mat4::IDENTITY;
        m.0[0] = [c, 0.0, -s, 0.0];
        m.0[2] = [s, 0.0, c, 0.0];
        m
    }

    /// Positive tilts the top away from the viewer (+z).
    fn rot_x(deg: f64) -> Mat4 {
        let (s, c) = deg.to_radians().sin_cos();
        let mut m = Mat4::IDENTITY;
        m.0[1] = [0.0, c, s, 0.0];
        m.0[2] = [0.0, -s, c, 0.0];
        m
    }

    fn col(&self, j: usize) -> [f64; 4] {
        [self.0[0][j], self.0[1][j], self.0[2][j], self.0[3][j]]
    }

    /// Image of point `p`.
    pub fn point(&self, p: V3) -> V3 {
        let m = &self.0;
        [0, 1, 2].map(|i| m[i][0] * p[0] + m[i][1] * p[1] + m[i][2] * p[2] + m[i][3])
    }

    /// Inverse transpose of the linear part (maps normals), or `None` if it
    /// is singular.
    pub fn normal_matrix(&self) -> Option<[[f64; 3]; 3]> {
        let m = &self.0;
        let a = |i: usize, j: usize| m[i][j];
        let det = a(0, 0) * (a(1, 1) * a(2, 2) - a(1, 2) * a(2, 1))
            - a(0, 1) * (a(1, 0) * a(2, 2) - a(1, 2) * a(2, 0))
            + a(0, 2) * (a(1, 0) * a(2, 1) - a(1, 1) * a(2, 0));
        if det.abs() < 1e-12 || !det.is_finite() {
            return None;
        }
        // (M^-1)^T = cofactor matrix / det.
        let c = |i: usize, j: usize| {
            let (r0, r1) = ((i + 1) % 3, (i + 2) % 3);
            let (c0, c1) = ((j + 1) % 3, (j + 2) % 3);
            (a(r0, c0) * a(r1, c1) - a(r0, c1) * a(r1, c0)) / det
        };
        Some([
            [c(0, 0), c(0, 1), c(0, 2)],
            [c(1, 0), c(1, 1), c(1, 2)],
            [c(2, 0), c(2, 1), c(2, 2)],
        ])
    }
}

/// Local-to-parent transform of a 3D layer:
/// `translate(x, y, z) · rotZ · rotY · rotX · scale(sx, sy, s) · translate(−anchor)`,
/// where the depth scale `s` is the uniform `scale` (it moves the children
/// of a `preserve3d` group in depth and scales meshes).
pub(crate) fn layer_transform(st: &NodeState, anchor: (f64, f64)) -> Mat4 {
    let mut m = Mat4::translate(st.x, st.y, st.z);
    if st.rotation != 0.0 {
        m = m.mul(&Mat4::rot_z(st.rotation));
    }
    if st.rotation_y != 0.0 {
        m = m.mul(&Mat4::rot_y(st.rotation_y));
    }
    if st.rotation_x != 0.0 {
        m = m.mul(&Mat4::rot_x(st.rotation_x));
    }
    m.mul(&Mat4::scale(st.scale_x, st.scale_y, st.scale_z))
        .mul(&Mat4::translate(-anchor.0, -anchor.1, 0.0))
}

fn dot(a: [f64; 4], b: [f64; 4]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2] + a[3] * b[3]
}

fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn normalize(v: V3) -> Option<V3> {
    let n = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    (n > 1e-9 && n.is_finite()).then(|| [v[0] / n, v[1] / n, v[2] / n])
}

/// Camera view and projection as three rows over world `(x, y, z, 1)`:
/// screen `X = row0·p / row2·p`, `Y = row1·p / row2·p`. `row2·p` is the
/// camera-space depth divided by the focal length (1 on the plane shown at
/// 1:1).
#[derive(Debug, Clone, Copy)]
pub(crate) struct View {
    rows: [[f64; 4]; 3],
    /// Camera-space depth row (pixels).
    depth: [f64; 4],
    position: V3,
}

impl View {
    pub fn new(cam: &CameraState, width: f64, height: f64) -> View {
        let c = cam.position;
        let forward = normalize(sub(cam.target, c)).unwrap_or([0.0, 0.0, 1.0]);
        // Screen "down" follows world +y; looking straight up or down falls
        // back to world +x as screen right.
        let right = normalize(cross([0.0, 1.0, 0.0], forward)).unwrap_or([1.0, 0.0, 0.0]);
        let down = cross(forward, right);
        let row = |a: V3| [a[0], a[1], a[2], -(a[0] * c[0] + a[1] * c[1] + a[2] * c[2])];
        let (mut xr, mut yr, zr) = (row(right), row(down), row(forward));
        if cam.roll != 0.0 {
            // Positive roll turns the image clockwise.
            let (s, co) = cam.roll.to_radians().sin_cos();
            let (x0, y0) = (xr, yr);
            for i in 0..4 {
                xr[i] = co * x0[i] - s * y0[i];
                yr[i] = s * x0[i] + co * y0[i];
            }
        }
        let zoom = cam.zoom.max(1e-6);
        let (cx, cy) = (width / 2.0 / zoom, height / 2.0 / zoom);
        let mut rows = [[0.0; 4]; 3];
        for i in 0..4 {
            rows[0][i] = xr[i] + cx * zr[i];
            rows[1][i] = yr[i] + cy * zr[i];
            rows[2][i] = zr[i] / zoom;
        }
        View {
            rows,
            depth: zr,
            position: c,
        }
    }

    /// Projective matrix from a plane's local `(u, v)` to screen pixels.
    pub fn project(&self, world: &Mat4) -> Matrix {
        let (cu, cv, ct) = (world.col(0), world.col(1), world.col(3));
        let e = |i: usize| {
            let r = self.rows[i];
            (dot(r, cu) as f32, dot(r, cv) as f32, dot(r, ct) as f32)
        };
        let (a, b, c) = (e(0), e(1), e(2));
        Matrix::new_all(a.0, a.1, a.2, b.0, b.1, b.2, c.0, c.1, c.2)
    }

    /// Screen numerators and projective depth of world point `p`: screen
    /// `(c[0] / c[2], c[1] / c[2])`.
    pub fn clip(&self, p: V3) -> V3 {
        let q = [p[0], p[1], p[2], 1.0];
        [
            dot(self.rows[0], q),
            dot(self.rows[1], q),
            dot(self.rows[2], q),
        ]
    }

    /// Camera-space depth (pixels along the view direction) of local point `p`.
    pub fn depth(&self, world: &Mat4, p: (f64, f64)) -> f64 {
        let q = world.0.map(|r| r[0] * p.0 + r[1] * p.1 + r[3]);
        dot(self.depth, q)
    }

    /// True if the plane's front side faces the camera. The front is the
    /// side a layer shows with no rotation (its normal points along +z, away
    /// from the viewer).
    pub fn front_facing(&self, world: &Mat4) -> bool {
        let n = world.col(2);
        let p = world.col(3);
        let to_cam = sub(self.position, [p[0], p[1], p[2]]);
        n[0] * to_cam[0] + n[1] * to_cam[1] + n[2] * to_cam[2] <= 0.0
    }
}

/// A placed 3D plane for draw ordering: its corners in world space, its
/// plane, and the camera-space depth of its center.
#[derive(Debug, Clone)]
pub(crate) struct SortPlane {
    pub depth: f64,
    /// World-space corners of the item's bounds.
    corners: Vec<V3>,
    /// (unit normal, point) of a flat item; `None` for solids.
    plane: Option<(V3, V3)>,
}

impl SortPlane {
    /// `bx, by, w, h`: the layer's local box (may be empty).
    pub fn new(view: &View, world: &Mat4, b: (f64, f64, f64, f64)) -> SortPlane {
        let (bx, by, w, h) = b;
        let at = |u: f64, v: f64| world.point([u, v, 0.0]);
        let n = world.col(2);
        SortPlane {
            depth: view.depth(world, (bx + w / 2.0, by + h / 2.0)),
            corners: vec![
                at(bx, by),
                at(bx + w, by),
                at(bx, by + h),
                at(bx + w, by + h),
            ],
            plane: Some((
                normalize([n[0], n[1], n[2]]).unwrap_or([0.0, 0.0, 1.0]),
                at(bx, by),
            )),
        }
    }

    /// A mesh with local bounds `min..max`; flat (zero depth) bounds sort
    /// like a plane.
    pub fn solid(view: &View, world: &Mat4, min: V3, max: V3) -> SortPlane {
        let mut corners = Vec::with_capacity(8);
        for &x in &[min[0], max[0]] {
            for &y in &[min[1], max[1]] {
                for &z in &[min[2], max[2]] {
                    corners.push(world.point([x, y, z]));
                }
            }
        }
        let c = world.point([0, 1, 2].map(|i| (min[i] + max[i]) / 2.0));
        let cq = [c[0], c[1], c[2], 1.0];
        let flat = (max[2] - min[2]).abs() < 1e-9;
        let n = world.col(2);
        SortPlane {
            depth: dot(view.depth, cq),
            corners,
            plane: if flat {
                normalize([n[0], n[1], n[2]]).map(|n| (n, c))
            } else {
                None
            },
        }
    }

    /// Signed distance of `p` from the item's plane (0 for solids).
    fn side(&self, p: V3) -> Option<f64> {
        let (n, q) = self.plane?;
        let d = sub(p, q);
        Some(n[0] * d[0] + n[1] * d[1] + n[2] * d[2])
    }
}

/// Tolerance for "on the plane", in pixels.
const PLANE_EPS: f64 = 0.01;
/// Above this many planes in one run, only the center depth is used.
pub(crate) const MAX_PLANE_SORT: usize = 512;

/// True if `a` must be drawn before `b`: `a` lies entirely on the far side
/// of `b`'s plane, or `b` entirely on the camera side of `a`'s plane.
fn behind(a: &SortPlane, b: &SortPlane, camera: V3) -> bool {
    if let Some(cam_b) = b.side(camera) {
        if cam_b.abs() > PLANE_EPS
            && a.corners
                .iter()
                .all(|&p| b.side(p).unwrap_or(0.0) * cam_b.signum() <= PLANE_EPS)
        {
            return true;
        }
    }
    match a.side(camera) {
        Some(cam_a) => {
            cam_a.abs() > PLANE_EPS
                && b.corners
                    .iter()
                    .all(|&p| a.side(p).unwrap_or(0.0) * cam_a.signum() >= -PLANE_EPS)
        }
        None => false,
    }
}

/// Back-to-front order of `planes` (indices). Planes that do not intersect
/// are ordered by which side of each other they lie on; otherwise (and to
/// break ties or cycles) the farther center goes first, then list order.
pub(crate) fn paint_order(planes: &[SortPlane], camera: V3) -> Vec<usize> {
    let n = planes.len();
    let by_depth =
        |a: &usize, b: &usize| planes[*b].depth.total_cmp(&planes[*a].depth).then(a.cmp(b));
    let mut all: Vec<usize> = (0..n).collect();
    all.sort_by(by_depth);
    if n > MAX_PLANE_SORT {
        return all;
    }
    // before[i][j]: i must be drawn before j.
    let mut indeg = vec![0usize; n];
    let mut after: Vec<Vec<usize>> = vec![Vec::new(); n];
    for i in 0..n {
        for j in (i + 1)..n {
            let ij = behind(&planes[i], &planes[j], camera);
            let ji = behind(&planes[j], &planes[i], camera);
            match (ij, ji) {
                (true, false) => {
                    after[i].push(j);
                    indeg[j] += 1;
                }
                (false, true) => {
                    after[j].push(i);
                    indeg[i] += 1;
                }
                _ => {}
            }
        }
    }
    let mut done = vec![false; n];
    let mut out = Vec::with_capacity(n);
    while out.len() < n {
        // The farthest ready plane; on a cycle, the farthest remaining one.
        let pick = all
            .iter()
            .copied()
            .find(|&i| !done[i] && indeg[i] == 0)
            .or_else(|| all.iter().copied().find(|&i| !done[i]));
        let Some(i) = pick else { break };
        done[i] = true;
        out.push(i);
        for &j in &after[i] {
            indeg[j] = indeg[j].saturating_sub(1);
        }
    }
    out
}

impl View {
    pub fn camera_position(&self) -> V3 {
        self.position
    }
}

/// Clip polygon (local coordinates) of the part of `r` in front of the near
/// plane `w >= min_w`, where `w = px·u + py·v + pz` is the matrix's
/// projective row. `None` = entirely in front (no clip needed); an empty
/// vector = entirely behind.
pub(crate) fn near_clip(m: &Matrix, r: skia_safe::Rect, min_w: f32) -> Option<Vec<(f32, f32)>> {
    let w = |p: (f32, f32)| {
        m.persp_x() * p.0 + m.persp_y() * p.1 + m[skia_safe::matrix::Member::Persp2]
    };
    let poly = [
        (r.left, r.top),
        (r.right, r.top),
        (r.right, r.bottom),
        (r.left, r.bottom),
    ];
    if poly.iter().all(|&p| w(p) >= min_w) {
        return None;
    }
    let mut out = Vec::with_capacity(5);
    for i in 0..4 {
        let (a, b) = (poly[i], poly[(i + 1) % 4]);
        let (wa, wb) = (w(a), w(b));
        if wa >= min_w {
            out.push(a);
        }
        if (wa >= min_w) != (wb >= min_w) {
            let k = (min_w - wa) / (wb - wa);
            out.push((a.0 + (b.0 - a.0) * k, a.1 + (b.1 - a.1) * k));
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cam(w: f64, h: f64) -> CameraState {
        let fov: f64 = 40.0;
        let zoom = h / 2.0 / (fov.to_radians() / 2.0).tan();
        CameraState {
            position: [w / 2.0, h / 2.0, -zoom],
            target: [w / 2.0, h / 2.0, 0.0],
            fov,
            roll: 0.0,
            zoom,
        }
    }

    fn st() -> NodeState {
        NodeState {
            x: 0.0,
            y: 0.0,
            scale_x: 1.0,
            scale_y: 1.0,
            scale_z: 1.0,
            rotation: 0.0,
            rotation_y: 0.0,
            perspective: 1000.0,
            three_d: true,
            z: 0.0,
            rotation_x: 0.0,
            opacity: 1.0,
        }
    }

    fn map(m: &Matrix, x: f32, y: f32) -> (f32, f32) {
        let p = m.map_point((x, y));
        (p.x, p.y)
    }

    #[test]
    fn default_camera_shows_z0_at_one_to_one() {
        let v = View::new(&cam(320.0, 240.0), 320.0, 240.0);
        let world = layer_transform(
            &NodeState {
                x: 30.0,
                y: 40.0,
                ..st()
            },
            (0.0, 0.0),
        );
        let m = v.project(&world);
        for (x, y) in [(0.0, 0.0), (100.0, 50.0), (-20.0, 7.5)] {
            let (px, py) = map(&m, x, y);
            assert!((px - (x + 30.0)).abs() < 1e-3 && (py - (y + 40.0)).abs() < 1e-3);
        }
        assert!(v.front_facing(&world));
    }

    #[test]
    fn depth_shrinks_toward_the_center_and_back_faces_are_detected() {
        let c = cam(320.0, 240.0);
        let v = View::new(&c, 320.0, 240.0);
        // A point at z = zoom is twice as far: half the offset from center.
        let world = layer_transform(
            &NodeState {
                x: 260.0,
                y: 120.0,
                z: c.zoom,
                ..st()
            },
            (0.0, 0.0),
        );
        let (px, py) = map(&v.project(&world), 0.0, 0.0);
        assert!(
            (px - 210.0).abs() < 1e-3 && (py - 120.0).abs() < 1e-3,
            "{px} {py}"
        );
        assert!((v.depth(&world, (0.0, 0.0)) - 2.0 * c.zoom).abs() < 1e-6);
        let flipped = layer_transform(
            &NodeState {
                rotation_y: 180.0,
                ..st()
            },
            (0.0, 0.0),
        );
        assert!(!v.front_facing(&flipped));
        // rotationY 60: the right side goes away (+z, smaller on screen).
        let turned = layer_transform(
            &NodeState {
                x: 160.0,
                rotation_y: 60.0,
                ..st()
            },
            (0.0, 0.0),
        );
        assert!(v.depth(&turned, (50.0, 0.0)) > v.depth(&turned, (-50.0, 0.0)));
        // rotationX 30: the top goes away.
        let tilted = layer_transform(
            &NodeState {
                rotation_x: 30.0,
                ..st()
            },
            (0.0, 0.0),
        );
        assert!(v.depth(&tilted, (0.0, -50.0)) > v.depth(&tilted, (0.0, 50.0)));
    }

    #[test]
    fn floor_is_drawn_before_an_object_standing_on_it() {
        let c = cam(640.0, 360.0);
        let mut cam_above = c;
        cam_above.position = [320.0, 60.0, -600.0];
        cam_above.target = [320.0, 180.0, 0.0];
        let v = View::new(&cam_above, 640.0, 360.0);
        // A 1200x1200 floor at y = 240 whose center is nearer than the box.
        let floor = layer_transform(
            &NodeState {
                x: 320.0,
                y: 240.0,
                z: -400.0,
                rotation_x: 90.0,
                ..st()
            },
            (600.0, 600.0),
        );
        let face = layer_transform(
            &NodeState {
                x: 320.0,
                y: 190.0,
                z: 0.0,
                ..st()
            },
            (50.0, 50.0),
        );
        let planes = [
            SortPlane::new(&v, &face, (0.0, 0.0, 100.0, 100.0)),
            SortPlane::new(&v, &floor, (0.0, 0.0, 1200.0, 1200.0)),
        ];
        assert!(planes[1].depth < planes[0].depth, "floor center is nearer");
        assert_eq!(paint_order(&planes, v.camera_position()), vec![1, 0]);
    }

    #[test]
    fn near_clip_cuts_the_part_behind_the_camera() {
        // w = 1 - u/100: w >= 0.5 keeps u <= 50.
        let m = Matrix::new_all(1.0, 0.0, 0.0, 0.0, 1.0, 0.0, -0.01, 0.0, 1.0);
        let r = skia_safe::Rect::from_xywh(0.0, 0.0, 100.0, 10.0);
        let poly = near_clip(&m, r, 0.5).expect("clipped");
        assert_eq!(poly.len(), 4);
        assert!(poly.iter().all(|p| p.0 <= 50.0 + 1e-4));
        assert!(near_clip(&m, skia_safe::Rect::from_xywh(0.0, 0.0, 40.0, 10.0), 0.5).is_none());
        let behind = near_clip(&m, skia_safe::Rect::from_xywh(60.0, 0.0, 30.0, 10.0), 0.5);
        assert_eq!(behind, Some(Vec::new()));
    }

    #[test]
    fn orbiting_camera_and_roll() {
        let mut c = cam(320.0, 240.0);
        // Camera to the left of the target, looking along +x: a plane at
        // z = 0 is seen edge-on, a plane facing -x is seen head-on.
        c.position = [160.0 - c.zoom, 120.0, 0.0];
        let v = View::new(&c, 320.0, 240.0);
        let facing = layer_transform(
            &NodeState {
                x: 160.0,
                y: 120.0,
                rotation_y: -90.0,
                ..st()
            },
            (0.0, 0.0),
        );
        let (px, py) = map(&v.project(&facing), 0.0, 0.0);
        assert!((px - 160.0).abs() < 1e-3 && (py - 120.0).abs() < 1e-3);
        // Roll 90: a point right of center moves below it.
        let mut r = cam(320.0, 240.0);
        r.roll = 90.0;
        let v = View::new(&r, 320.0, 240.0);
        let p = layer_transform(
            &NodeState {
                x: 200.0,
                y: 120.0,
                ..st()
            },
            (0.0, 0.0),
        );
        let (px, py) = map(&v.project(&p), 0.0, 0.0);
        assert!(
            (px - 160.0).abs() < 1e-3 && (py - 160.0).abs() < 1e-3,
            "{px} {py}"
        );
    }
}
