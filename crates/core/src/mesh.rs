//! Solid 3D objects (3D.2): geometry descriptions, materials and lights.
//! Triangulation and rendering happen in the renderer.

use crate::{color::Rgba8, composite::LocalPath};

/// Segment range of round shapes (sphere, cylinder).
pub const MESH_SEGMENTS: (u32, u32) = (3, 256);
/// Default segments of round shapes.
pub const DEFAULT_SEGMENTS: u32 = 48;
/// Maximum lights in a scene.
pub const MAX_LIGHTS: usize = 8;
/// Maximum light intensity.
pub const MAX_LIGHT_INTENSITY: f64 = 100.0;

/// Geometry of a `mesh` layer in its local coordinates, centered on the
/// layer origin (x right, y down, z away from the viewer).
#[derive(Debug, Clone, PartialEq)]
pub enum MeshShape {
    Box {
        width: f64,
        height: f64,
        depth: f64,
    },
    Sphere {
        radius: f64,
        segments: u32,
    },
    /// Axis along y.
    Cylinder {
        radius: f64,
        height: f64,
        segments: u32,
    },
    /// Two-sided rectangle in the x/y plane.
    Plane {
        width: f64,
        height: f64,
    },
    /// Outline extruded from z = −depth/2 (front) to +depth/2 (back),
    /// centered on its bounds.
    Extrude {
        source: ExtrudeSource,
        depth: f64,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub enum ExtrudeSource {
    Path(LocalPath),
    /// One line of text shaped with `font` (an index into the scene fonts).
    Text {
        text: String,
        font: usize,
        size: f64,
        letter_spacing: f64,
    },
}

/// Surface of a mesh.
#[derive(Debug, Clone, PartialEq)]
pub struct Material {
    pub color: Rgba8,
    /// 0 (sharp highlight) to 1 (matte, no highlight).
    pub roughness: f64,
    pub emissive: Rgba8,
    /// Box only: front, back, left, right, top, bottom.
    pub face_colors: Option<[Rgba8; 6]>,
}

impl Default for Material {
    fn default() -> Self {
        Material {
            color: Rgba8::rgb(0xCB, 0xD5, 0xE1),
            roughness: 0.5,
            emissive: Rgba8::rgb(0, 0, 0),
            face_colors: None,
        }
    }
}

/// A light. `color` is linear RGB already multiplied by the intensity.
#[derive(Debug, Clone, PartialEq)]
pub enum Light {
    Ambient {
        color: [f64; 3],
    },
    /// `direction`: unit vector the light travels along.
    Directional {
        color: [f64; 3],
        direction: [f64; 3],
        cast_shadow: bool,
    },
    Point {
        color: [f64; 3],
        position: [f64; 3],
        range: Option<f64>,
    },
}

/// sRGB 8-bit channel to linear light.
pub fn srgb_to_linear(c: u8) -> f64 {
    let v = f64::from(c) / 255.0;
    if v <= 0.040_45 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

/// Linear light to an sRGB value in 0..=1.
pub fn linear_to_srgb(v: f64) -> f64 {
    let v = v.clamp(0.0, 1.0);
    if v <= 0.003_130_8 {
        v * 12.92
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    }
}

/// Linear RGB of `c` times `intensity`.
pub fn light_color(c: Rgba8, intensity: f64) -> [f64; 3] {
    [c.r, c.g, c.b].map(|v| srgb_to_linear(v) * intensity)
}

/// Lights used when a scene with meshes defines none: a soft ambient fill
/// and a key light from the upper left, in front, that casts shadows.
pub fn default_lights() -> Vec<Light> {
    let d: [f64; 3] = [0.45, 0.75, 0.5];
    let n = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
    vec![
        Light::Ambient { color: [0.35; 3] },
        Light::Directional {
            color: [0.9; 3],
            direction: d.map(|v| v / n),
            cast_shadow: true,
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn srgb_round_trips() {
        for c in [0u8, 1, 10, 128, 200, 255] {
            let back = (linear_to_srgb(srgb_to_linear(c)) * 255.0).round() as u8;
            assert_eq!(back, c);
        }
    }

    #[test]
    fn default_key_light_is_normalized() {
        let Light::Directional { direction: d, .. } = &default_lights()[1] else {
            panic!("directional");
        };
        let n = d.iter().map(|v| v * v).sum::<f64>();
        assert!((n - 1.0).abs() < 1e-12);
    }
}
