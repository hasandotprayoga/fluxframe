//! Raw serde model of composition JSON v1 (P0 subset). Unknown fields are
//! rejected. Type-specific rules are enforced in `compile.rs`.

use std::collections::BTreeMap;

use serde::Deserialize;

#[derive(Debug, Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub(crate) struct Composition {
    #[allow(dead_code)] // checked on the raw JSON value before typed deserialization
    pub version: f64,
    #[serde(deserialize_with = "integer_u32")]
    pub width: u32,
    #[serde(deserialize_with = "integer_u32")]
    pub height: u32,
    #[serde(deserialize_with = "integer_u32")]
    pub fps: u32,
    pub duration: f64,
    pub background: String,
    #[serde(default, rename = "blurQuality")]
    pub blur_quality: BlurQualityDef,
    #[serde(default)]
    pub assets: BTreeMap<String, AssetDef>,
    /// Reusable layer definitions instantiated by `use` layers.
    #[serde(default)]
    pub symbols: BTreeMap<String, LayerDef>,
    #[serde(default)]
    pub audio: Vec<AudioTrackDef>,
    /// Loudness normalization of the audio mix.
    pub loudness: Option<LoudnessDef>,
    /// Camera for `threeD` layers (default: a camera that shows the z = 0
    /// plane at 1:1 from the frame center).
    pub camera: Option<CameraDef>,
    /// Lights of `mesh` layers (default: a soft ambient plus a key light).
    pub lights: Option<Vec<LightDef>>,
    pub layers: Vec<LayerDef>,
}

/// A light for `mesh` layers. Colors are `#RRGGBB`; intensity scales it.
#[derive(Debug, Deserialize, Clone)]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
pub(crate) enum LightDef {
    Ambient {
        color: Option<String>,
        intensity: Option<f64>,
    },
    /// Parallel light travelling along `direction` (world axes).
    Directional {
        color: Option<String>,
        intensity: Option<f64>,
        direction: [f64; 3],
        #[serde(rename = "castShadow")]
        cast_shadow: Option<bool>,
    },
    /// Light at a point; `range` (pixels) fades it to 0 linearly.
    Point {
        color: Option<String>,
        intensity: Option<f64>,
        x: f64,
        y: f64,
        z: f64,
        range: Option<f64>,
    },
}

/// Geometry of a `mesh` layer, centered on the layer origin.
#[derive(Debug, Deserialize, Clone)]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
pub(crate) enum MeshShapeDef {
    Box {
        width: f64,
        height: f64,
        depth: f64,
    },
    Sphere {
        radius: f64,
        segments: Option<u32>,
    },
    Cylinder {
        radius: f64,
        height: f64,
        segments: Option<u32>,
    },
    /// Flat two-sided rectangle in the layer's x/y plane.
    Plane {
        width: f64,
        height: f64,
    },
    /// SVG path data or text outlines extruded along z.
    #[serde(rename_all = "camelCase")]
    Extrude {
        d: Option<String>,
        fill_rule: Option<FillRuleDef>,
        text: Option<String>,
        font_family: Option<String>,
        font_size: Option<f64>,
        letter_spacing: Option<f64>,
        depth: f64,
    },
}

#[derive(Debug, Deserialize, Clone)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(crate) struct MaterialDef {
    pub color: Option<String>,
    /// 0 = mirror-like highlight, 1 = matte.
    pub roughness: Option<f64>,
    /// Added light the surface gives off (not lit by lights).
    pub emissive: Option<String>,
    /// Per-face colors of a box: front, back, left, right, top, bottom.
    pub face_colors: Option<Vec<String>>,
}

/// Two-node camera (position and point of interest), all animatable.
#[derive(Debug, Deserialize, Clone)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(crate) struct CameraDef {
    pub x: Option<f64>,
    pub y: Option<f64>,
    pub z: Option<f64>,
    pub target_x: Option<f64>,
    pub target_y: Option<f64>,
    pub target_z: Option<f64>,
    /// Vertical field of view in degrees.
    pub fov: Option<f64>,
    /// Degrees about the viewing direction (clockwise on screen).
    pub roll: Option<f64>,
    #[serde(default)]
    pub animations: Vec<TrackDef>,
}

/// Target loudness for the mixed audio (one linear gain for the whole mix).
#[derive(Debug, Deserialize, Clone, Copy)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(crate) struct LoudnessDef {
    /// Integrated loudness target in LUFS.
    pub target: f64,
    /// True-peak ceiling in dBTP (default -1).
    pub true_peak: Option<f64>,
}

#[derive(Debug, Deserialize, Default, Clone, Copy)]
#[serde(rename_all = "lowercase")]
pub(crate) enum BlurQualityDef {
    #[default]
    Exact,
    Fast,
}

/// Per-instance change of one layer inside a symbol (by its id).
#[derive(Debug, Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub(crate) struct OverrideDef {
    pub color: Option<String>,
    pub opacity: Option<f64>,
    pub text: Option<String>,
    pub visible: Option<bool>,
}

/// One span of a rich text layer; unset fields inherit from the layer.
#[derive(Debug, Deserialize, Clone)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(crate) struct RunDef {
    pub text: String,
    pub color: Option<String>,
    pub opacity: Option<f64>,
    pub font_family: Option<String>,
    pub font_size: Option<f64>,
    pub font_style: Option<FontStyleDef>,
    pub letter_spacing: Option<f64>,
}

#[derive(Debug, Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(crate) enum FontStyleDef {
    Normal,
    Italic,
}

/// One audio track (P1): a local audio asset placed on the timeline.
#[derive(Debug, Deserialize, Clone)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(crate) struct AudioTrackDef {
    pub asset: String,
    pub start: Option<f64>,
    pub trim_start: Option<f64>,
    pub duration: Option<f64>,
    pub gain_db: Option<f64>,
    pub fade_in: Option<f64>,
    pub fade_out: Option<f64>,
}

#[derive(Debug, Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(crate) enum AssetType {
    Image,
    Font,
    Svg,
    Audio,
    Video,
}

#[derive(Debug, Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub(crate) struct AssetDef {
    #[serde(rename = "type")]
    pub kind: AssetType,
    pub src: String,
    /// Required for fonts: the family name text layers refer to.
    pub family: Option<String>,
}

#[derive(Debug, Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(crate) enum LayerType {
    Rect,
    Image,
    Text,
    Group,
    Ellipse,
    Path,
    Svg,
    Video,
    Particles,
    /// An instance of a symbol (compiles to a group).
    Use,
    /// Solid 3D object (3D.2).
    Mesh,
}

impl LayerType {
    pub fn name(self) -> &'static str {
        match self {
            LayerType::Rect => "rect",
            LayerType::Image => "image",
            LayerType::Text => "text",
            LayerType::Group => "group",
            LayerType::Ellipse => "ellipse",
            LayerType::Path => "path",
            LayerType::Svg => "svg",
            LayerType::Video => "video",
            LayerType::Particles => "particles",
            LayerType::Use => "use",
            LayerType::Mesh => "mesh",
        }
    }
}

/// All layer fields as optionals so that type-specific presence rules can be
/// reported with precise JSON paths.
#[derive(Debug, Deserialize, Clone)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(crate) struct LayerDef {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: LayerType,
    pub x: Option<f64>,
    pub y: Option<f64>,
    pub scale: Option<f64>,
    pub scale_x: Option<f64>,
    pub scale_y: Option<f64>,
    pub rotation: Option<f64>,
    pub rotation_y: Option<f64>,
    pub perspective: Option<f64>,
    /// 3D layer: placed in the camera's space (`z`, `rotationX`, `rotationY`).
    #[serde(rename = "threeD")]
    pub three_d: Option<bool>,
    pub z: Option<f64>,
    pub rotation_x: Option<f64>,
    /// 3D group: children share the parent's 3D space (no flattening).
    #[serde(rename = "preserve3d")]
    pub preserve_3d: Option<bool>,
    /// Draw the back of a 3D layer (mirrored); default true.
    pub backface_visible: Option<bool>,
    pub opacity: Option<f64>,
    pub anchor: Option<AnchorDef>,
    pub start: Option<f64>,
    pub end: Option<f64>,
    #[serde(default)]
    pub animations: Vec<TrackDef>,
    // rect / image
    pub width: Option<f64>,
    pub height: Option<f64>,
    // rect / ellipse / path / text
    pub color: Option<String>,
    // rect / ellipse / path
    pub fill: Option<FillDef>,
    pub stroke: Option<StrokeDef>,
    // rect
    pub corner_radius: Option<f64>,
    // path
    pub d: Option<String>,
    pub fill_rule: Option<FillRuleDef>,
    // image / svg / video
    pub asset: Option<String>,
    pub fit: Option<FitDef>,
    // video (P2.4)
    pub source_start: Option<f64>,
    #[serde(rename = "loop")]
    pub looped: Option<bool>,
    // text
    pub text: Option<String>,
    pub font_family: Option<String>,
    pub font_size: Option<f64>,
    pub fallback_families: Option<Vec<String>>,
    pub max_width: Option<f64>,
    pub line_height: Option<f64>,
    pub align: Option<AlignDef>,
    pub direction: Option<DirectionDef>,
    pub cluster_animation: Option<ClusterAnimDef>,
    pub runs: Option<Vec<RunDef>>,
    // use
    pub symbol: Option<String>,
    pub overrides: Option<BTreeMap<String, OverrideDef>>,
    pub letter_spacing: Option<f64>,
    pub font_style: Option<FontStyleDef>,
    // group
    pub children: Option<Vec<LayerDef>>,
    pub clip_path: Option<PathShapeDef>,
    pub mask: Option<MaskDef>,
    // compositing (all layers)
    pub effects: Option<Vec<EffectDef>>,
    pub blend_mode: Option<BlendDef>,
    pub motion_blur: Option<MotionBlurDef>,
    pub motion_path: Option<MotionPathDef>,
    // particles (P2.5)
    pub particles: Option<ParticlesDef>,
    // mesh (3D.2)
    pub shape: Option<MeshShapeDef>,
    pub material: Option<MaterialDef>,
}

#[derive(Debug, Deserialize, Clone)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(crate) struct ParticlesDef {
    pub count: u32,
    pub seed: Option<u32>,
    pub emitter: Option<EmitterDef>,
    pub emit_start: Option<f64>,
    pub emit_duration: Option<f64>,
    pub lifetime: Option<[f64; 2]>,
    pub speed: Option<[f64; 2]>,
    pub direction: Option<[f64; 2]>,
    pub gravity: Option<[f64; 2]>,
    pub size: Option<[f64; 2]>,
    pub spin: Option<[f64; 2]>,
    pub colors: Option<Vec<String>>,
    pub shape: Option<ParticleShapeDef>,
    pub fade_out: Option<f64>,
}

#[derive(Debug, Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub(crate) struct EmitterDef {
    pub x: Option<f64>,
    pub y: Option<f64>,
    pub width: Option<f64>,
    pub height: Option<f64>,
}

#[derive(Debug, Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(crate) enum ParticleShapeDef {
    Circle,
    Square,
}

/// `motionPath` on any layer (P2.5).
#[derive(Debug, Deserialize, Clone)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(crate) struct MotionPathDef {
    pub d: String,
    pub progress: Option<f64>,
    pub auto_orient: Option<bool>,
}

/// `motionBlur` on any layer (P2.3).
#[derive(Debug, Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub(crate) struct MotionBlurDef {
    pub samples: Option<u32>,
    pub shutter: Option<f64>,
}

#[derive(Debug, Deserialize, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AnchorDef {
    #[serde(rename = "top-left")]
    TopLeft,
    #[serde(rename = "center")]
    Center,
}

#[derive(Debug, Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(crate) enum FitDef {
    Contain,
    Cover,
    Stretch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum PropertyDef {
    X,
    Y,
    Scale,
    Rotation,
    /// Turn about the vertical axis through the anchor, with perspective.
    RotationY,
    /// 3D layers and the camera: depth (positive is away from the viewer).
    Z,
    /// 3D layers: turn about the horizontal axis (positive tilts the top away).
    RotationX,
    /// Camera point of interest and lens.
    TargetX,
    TargetY,
    TargetZ,
    Fov,
    Roll,
    /// Pattern fill offset (`fill.offset[0]` / `[1]`).
    PatternX,
    PatternY,
    Opacity,
    CornerRadius,
    StrokeWidth,
    ScaleX,
    ScaleY,
    /// `effects[i].sigma`
    EffectSigma(u8),
    /// Solid fill color (`color` / `fill.color`) or text color.
    Color,
    /// `stroke.color`
    StrokeColor,
    /// `stroke.trimStart`, `stroke.trimEnd`, `stroke.trimOffset` (P2.2).
    TrimStart,
    TrimEnd,
    TrimOffset,
    /// `stroke.dashOffset`.
    DashOffset,
    /// `motionPath.progress` (P2.5).
    MotionProgress,
    /// `stops[i].color` of a gradient fill.
    StopColor(u8),
    /// `runs[i].color` / `runs[i].opacity` of a rich text layer.
    RunColor(u8),
    RunOpacity(u8),
}

/// Rich-text runs addressable by `runs[i].…` tracks.
pub(crate) const MAX_RUNS: usize = 128;

/// Gradient stops addressable by `stops[i].color` (matches the schema's
/// `maxItems` for stops).
pub(crate) const MAX_STOPS: usize = 64;

const NAMED_PROPERTIES: [(&str, PropertyDef); 26] = [
    ("x", PropertyDef::X),
    ("y", PropertyDef::Y),
    ("scale", PropertyDef::Scale),
    ("scaleX", PropertyDef::ScaleX),
    ("scaleY", PropertyDef::ScaleY),
    ("rotation", PropertyDef::Rotation),
    ("rotationY", PropertyDef::RotationY),
    ("z", PropertyDef::Z),
    ("rotationX", PropertyDef::RotationX),
    ("targetX", PropertyDef::TargetX),
    ("targetY", PropertyDef::TargetY),
    ("targetZ", PropertyDef::TargetZ),
    ("fov", PropertyDef::Fov),
    ("roll", PropertyDef::Roll),
    ("patternX", PropertyDef::PatternX),
    ("patternY", PropertyDef::PatternY),
    ("opacity", PropertyDef::Opacity),
    ("cornerRadius", PropertyDef::CornerRadius),
    ("strokeWidth", PropertyDef::StrokeWidth),
    ("color", PropertyDef::Color),
    ("strokeColor", PropertyDef::StrokeColor),
    ("trimStart", PropertyDef::TrimStart),
    ("trimEnd", PropertyDef::TrimEnd),
    ("trimOffset", PropertyDef::TrimOffset),
    ("dashOffset", PropertyDef::DashOffset),
    ("motionProgress", PropertyDef::MotionProgress),
];

impl PropertyDef {
    /// Properties of the camera (`$.camera.animations`).
    pub fn is_camera(self) -> bool {
        matches!(
            self,
            PropertyDef::X
                | PropertyDef::Y
                | PropertyDef::Z
                | PropertyDef::TargetX
                | PropertyDef::TargetY
                | PropertyDef::TargetZ
                | PropertyDef::Fov
                | PropertyDef::Roll
        )
    }

    /// Properties that only the camera has.
    pub fn is_camera_only(self) -> bool {
        matches!(
            self,
            PropertyDef::TargetX
                | PropertyDef::TargetY
                | PropertyDef::TargetZ
                | PropertyDef::Fov
                | PropertyDef::Roll
        )
    }

    /// Color properties take `#RRGGBB[AA]` keyframe values.
    pub fn is_color(self) -> bool {
        matches!(
            self,
            PropertyDef::Color
                | PropertyDef::StrokeColor
                | PropertyDef::StopColor(_)
                | PropertyDef::RunColor(_)
        )
    }

    pub fn name(self) -> String {
        match self {
            PropertyDef::EffectSigma(i) => format!("effects[{i}].sigma"),
            PropertyDef::StopColor(i) => format!("stops[{i}].color"),
            PropertyDef::RunColor(i) => format!("runs[{i}].color"),
            PropertyDef::RunOpacity(i) => format!("runs[{i}].opacity"),
            other => NAMED_PROPERTIES
                .iter()
                .find(|(_, p)| *p == other)
                .map_or_else(String::new, |(n, _)| (*n).to_string()),
        }
    }

    fn parse(s: &str) -> Option<Self> {
        if let Some((_, p)) = NAMED_PROPERTIES.iter().find(|(n, _)| *n == s) {
            return Some(*p);
        }
        // Canonical decimal index below `max`: no signs or leading zeros.
        let index = |idx: &str, max: usize| -> Option<u8> {
            let canonical = !idx.is_empty()
                && idx.bytes().all(|b| b.is_ascii_digit())
                && (idx == "0" || !idx.starts_with('0'));
            let i: usize = idx.parse().ok().filter(|_| canonical)?;
            if i < max {
                u8::try_from(i).ok()
            } else {
                None
            }
        };
        if let Some(idx) = s
            .strip_prefix("stops[")
            .and_then(|r| r.strip_suffix("].color"))
        {
            return index(idx, MAX_STOPS).map(PropertyDef::StopColor);
        }
        if let Some(rest) = s.strip_prefix("runs[") {
            if let Some(idx) = rest.strip_suffix("].color") {
                return index(idx, MAX_RUNS).map(PropertyDef::RunColor);
            }
            if let Some(idx) = rest.strip_suffix("].opacity") {
                return index(idx, MAX_RUNS).map(PropertyDef::RunOpacity);
            }
            return None;
        }
        let idx = s.strip_prefix("effects[")?.strip_suffix("].sigma")?;
        // Canonical decimal only ("0".."7"), no signs or leading zeros.
        if idx.len() == 1 && idx.as_bytes()[0].is_ascii_digit() {
            let i: u8 = idx.parse().ok()?;
            if usize::from(i) < crate::composite::MAX_EFFECTS {
                return Some(PropertyDef::EffectSigma(i));
            }
        }
        None
    }
}

impl<'de> Deserialize<'de> for PropertyDef {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        PropertyDef::parse(&s).ok_or_else(|| {
            let names: Vec<&str> = NAMED_PROPERTIES.iter().map(|(n, _)| *n).collect();
            serde::de::Error::custom(format!(
                "unknown property `{s}`, expected one of {}, `effects[0..7].sigma` or `stops[0..63].color`",
                names.join(", ")
            ))
        })
    }
}

#[derive(Debug, Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub(crate) struct TrackDef {
    pub property: PropertyDef,
    pub keyframes: Vec<KeyframeDef>,
}

#[derive(Debug, Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub(crate) struct KeyframeDef {
    pub time: f64,
    pub value: KeyValueDef,
    pub easing: Option<EasingDef>,
}

/// Keyframe value: a number, or a `#RRGGBB[AA]` string for color properties.
#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub(crate) enum KeyValueDef {
    Number(f64),
    Color(String),
}

/// Accept JSON integers and integral floats (`320` and `320.0`), matching
/// JSON Schema's definition of `"type": "integer"`.
fn integer_u32<'de, D: serde::Deserializer<'de>>(d: D) -> Result<u32, D::Error> {
    let v = f64::deserialize(d)?;
    if v.fract() == 0.0 && (0.0..=f64::from(u32::MAX)).contains(&v) {
        Ok(v as u32)
    } else {
        Err(serde::de::Error::custom(format!(
            "expected a non-negative integer, got {v}"
        )))
    }
}

#[derive(Debug, Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(crate) enum FillRuleDef {
    Nonzero,
    Evenodd,
}

#[derive(Debug, Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub(crate) struct StopDef {
    pub offset: f64,
    pub color: String,
}

#[derive(Debug, Deserialize, Clone)]
#[serde(tag = "type", rename_all = "lowercase", deny_unknown_fields)]
pub(crate) enum FillDef {
    Solid {
        color: String,
    },
    Linear {
        from: [f64; 2],
        to: [f64; 2],
        stops: Vec<StopDef>,
    },
    Radial {
        center: [f64; 2],
        radius: RadiusDef,
        stops: Vec<StopDef>,
    },
    /// Repeating tile from an SVG or image asset, stretched to `size`.
    Pattern {
        tile: String,
        size: [f64; 2],
        offset: Option<[f64; 2]>,
    },
}

/// Radial gradient radius: a circle (`r`) or an axis-aligned ellipse
/// (`[rx, ry]`).
#[derive(Debug, Deserialize, Clone, Copy)]
#[serde(untagged)]
pub(crate) enum RadiusDef {
    Circle(f64),
    Ellipse([f64; 2]),
}

#[derive(Debug, Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(crate) enum CapDef {
    Butt,
    Round,
    Square,
}

#[derive(Debug, Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(crate) enum JoinDef {
    Miter,
    Round,
    Bevel,
}

#[derive(Debug, Deserialize, Clone)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(crate) struct StrokeDef {
    pub color: String,
    pub width: Option<f64>,
    pub cap: Option<CapDef>,
    pub join: Option<JoinDef>,
    pub miter_limit: Option<f64>,
    pub trim_start: Option<f64>,
    pub trim_end: Option<f64>,
    pub trim_offset: Option<f64>,
    pub dash: Option<Vec<f64>>,
    pub dash_offset: Option<f64>,
}

#[derive(Debug, Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) enum NamedEasing {
    Linear,
    EaseInQuad,
    EaseOutCubic,
    EaseInOutCubic,
}

#[derive(Debug, Deserialize, Clone, Copy)]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
pub(crate) enum EasingObject {
    CubicBezier {
        x1: f64,
        y1: f64,
        x2: f64,
        y2: f64,
    },
    Spring {
        mass: f64,
        stiffness: f64,
        damping: f64,
    },
}

/// `"easeOutCubic"` or `{"type": "cubicBezier" | "spring", ...}`.
#[derive(Debug, Clone, Copy)]
pub(crate) enum EasingDef {
    Named(NamedEasing),
    Object(EasingObject),
}

impl<'de> Deserialize<'de> for EasingDef {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> serde::de::Visitor<'de> for V {
            type Value = EasingDef;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("an easing name or an easing object with `type`")
            }
            fn visit_str<E: serde::de::Error>(self, v: &str) -> Result<EasingDef, E> {
                NamedEasing::deserialize(serde::de::value::StrDeserializer::<E>::new(v))
                    .map(EasingDef::Named)
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                map: A,
            ) -> Result<EasingDef, A::Error> {
                EasingObject::deserialize(serde::de::value::MapAccessDeserializer::new(map))
                    .map(EasingDef::Object)
            }
        }
        d.deserialize_any(V)
    }
}

impl EasingDef {
    /// Conversion without range checks (the compiler validates first).
    pub(crate) fn to_easing(self) -> crate::timeline::Easing {
        use crate::timeline::Easing;
        match self {
            EasingDef::Named(NamedEasing::Linear) => Easing::Linear,
            EasingDef::Named(NamedEasing::EaseInQuad) => Easing::EaseInQuad,
            EasingDef::Named(NamedEasing::EaseOutCubic) => Easing::EaseOutCubic,
            EasingDef::Named(NamedEasing::EaseInOutCubic) => Easing::EaseInOutCubic,
            EasingDef::Object(EasingObject::CubicBezier { x1, y1, x2, y2 }) => {
                Easing::CubicBezier { x1, y1, x2, y2 }
            }
            EasingDef::Object(EasingObject::Spring {
                mass,
                stiffness,
                damping,
            }) => Easing::Spring {
                mass,
                stiffness,
                damping,
            },
        }
    }
}

#[derive(Debug, Deserialize, Clone)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(crate) struct PathShapeDef {
    pub d: String,
    pub fill_rule: Option<FillRuleDef>,
}

#[derive(Debug, Deserialize, Clone)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(crate) struct MaskDef {
    pub d: String,
    pub fill_rule: Option<FillRuleDef>,
    pub opacity: Option<f64>,
}

#[derive(Debug, Deserialize, Clone)]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
pub(crate) enum EffectDef {
    Blur {
        sigma: Option<f64>,
    },
    Shadow {
        dx: Option<f64>,
        dy: Option<f64>,
        sigma: Option<f64>,
        color: String,
    },
}

#[derive(Debug, Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) enum BlendDef {
    Normal,
    Multiply,
    Screen,
    Add,
}

#[derive(Debug, Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(crate) enum AlignDef {
    Left,
    Center,
    Right,
}

#[derive(Debug, Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(crate) enum DirectionDef {
    Auto,
    Ltr,
    Rtl,
}

#[derive(Debug, Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub(crate) struct ClusterAnimDef {
    pub stagger: Option<f64>,
    pub animations: Vec<TrackDef>,
}
