//! Validation and compilation of composition JSON into an immutable scene.

use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    io::Read,
    path::{Path, PathBuf},
};

use crate::{
    assets::resolve_local_asset,
    color::{parse_color, ColorProp, ColorTrack, Rgba8},
    composite::{
        BlendMode, BlurQuality, Effect, LocalPath, Mask, MAX_EFFECTS, MAX_SHADOW_OFFSET, MAX_SIGMA,
    },
    error::{Issue, LoadError},
    limits::{FrameSize, Limits},
    mesh::{
        light_color, ExtrudeSource, Light, Material, MeshShape, DEFAULT_SEGMENTS, MAX_LIGHTS,
        MAX_LIGHT_INTENSITY, MESH_SEGMENTS,
    },
    motion::MotionPath,
    particles::{ParticleShape, ParticleSystem, Range, MAX_PARTICLES, MAX_PARTICLE_COLORS},
    path_data::{parse_path_data, PathCmd},
    schema::{
        self, AlignDef, AnchorDef, AssetType, BlendDef, CapDef, DirectionDef, EasingDef,
        EasingObject, EffectDef, FillDef, FillRuleDef, FitDef, FontStyleDef, JoinDef, KeyValueDef,
        LayerDef, LayerType, LightDef, MaterialDef, MeshShapeDef, PropertyDef, StopDef, StrokeDef,
        TrackDef, MAX_RUNS,
    },
    svg::{parse_svg, SvgDoc, SvgLimits},
    text::{
        resolve_direction, ClusterAnimation, TextAlign, TextDirection, MAX_CLUSTER_STAGGER,
        MAX_FALLBACK_FAMILIES,
    },
    timeline::{frame_count, snap_frames, Easing, Keyframe, Track},
    vector::{
        Dash, Fill, FillRule, GradientStop, PatternTile, Stroke, StrokeCap, StrokeJoin, Trim,
        MAX_DASH,
    },
};

/// Coordinates larger than this are rejected as almost certainly mistaken.
const MAX_COORD: f64 = 1.0e6;
const MAX_SCALE: f64 = 1000.0;
const MAX_FONT_SIZE: f64 = 4096.0;
const MAX_STOPS: usize = 64;
const MAX_BEZIER_Y: f64 = 100.0;
const MAX_SPRING_MASS: f64 = 1_000.0;
const MAX_SPRING_STIFFNESS: f64 = 1_000_000.0;
const MAX_SPRING_DAMPING: f64 = 100_000.0;
const MAX_STROKE_WIDTH: f64 = 10_000.0;
/// Trim offset in path lengths (wraps; the bound only rejects absurd input).
const MAX_TRIM_OFFSET: f64 = 1_000.0;
/// Index marker for a declared asset whose path failed to resolve.
const UNRESOLVED: usize = usize::MAX;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Anchor {
    TopLeft,
    Center,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FitMode {
    Contain,
    Cover,
    Stretch,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Prop {
    Static(f64),
    Animated(Track),
}

impl Prop {
    pub fn sample(&self, t: f64) -> f64 {
        match self {
            Prop::Static(v) => *v,
            Prop::Animated(track) => track.sample(t),
        }
    }

    /// Like `sample`, but an eased overshoot below 0 is clamped to 0 unless
    /// the author wrote a negative value (static or any keyframe). Keeps
    /// spring/back easings from mirroring a layer by accident.
    pub fn sample_signed(&self, t: f64) -> f64 {
        match self {
            Prop::Static(v) => *v,
            Prop::Animated(track) if track.min_value() >= 0.0 => track.sample(t).max(0.0),
            Prop::Animated(track) => track.sample(t),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum NodeKind {
    Rect {
        width: f64,
        height: f64,
        /// Clamped to half the shorter side when drawn.
        corner_radius: Prop,
        fill: Option<Fill>,
        stroke: Option<Stroke>,
    },
    Ellipse {
        width: f64,
        height: f64,
        fill: Option<Fill>,
        stroke: Option<Stroke>,
    },
    /// SVG path-data geometry in local coordinates. `top-left` anchor keeps
    /// the authored coordinates; `center` uses the tight geometry bounds.
    Path {
        commands: Vec<PathCmd>,
        fill_rule: FillRule,
        fill: Option<Fill>,
        stroke: Option<Stroke>,
    },
    /// Restricted static SVG asset fitted into `width`x`height`, clipped to that box.
    Svg {
        asset: usize,
        width: f64,
        height: f64,
        fit: FitMode,
    },
    Image {
        asset: usize,
        width: f64,
        height: f64,
        fit: FitMode,
    },
    /// Seeded closed-form particles (P2.5), drawn in index order.
    Particles(Box<ParticleSystem>),
    /// Video frames from a local file (P2.4), decoded outside the core.
    Video {
        asset: usize,
        width: f64,
        height: f64,
        fit: FitMode,
        /// Source seconds shown at `origin`.
        source_start: f64,
        /// Composition time (s) at which the source starts playing: the
        /// layer's `start`.
        origin: f64,
        /// Restart at the end of the source instead of holding the last frame.
        looped: bool,
    },
    /// Shaped paragraph (Skia textlayout). `fallbacks` are font indices tried
    /// in order after `font`; there is never a system fallback.
    Text {
        /// All span texts concatenated. May contain `\n` line breaks; no other
        /// control characters.
        text: String,
        /// Styled spans in order (`text` alone is one span). Never empty.
        spans: Vec<TextSpan>,
        fallbacks: Vec<usize>,
        /// Layer color; spans without their own color use it.
        color: ColorProp,
        /// Wrap width; the layout box is this wide when set.
        max_width: Option<f64>,
        /// Line height in pixels (default: font metrics).
        line_height: Option<f64>,
        align: TextAlign,
        /// Already resolved: never `Auto`.
        direction: TextDirection,
        cluster: Option<ClusterAnimation>,
    },
    /// Solid 3D object (3D.2), always a 3D layer, lit by the scene lights.
    Mesh {
        shape: MeshShape,
        material: Material,
    },
    /// Children are drawn back-to-front in the group's local coordinates.
    /// Group opacity composites the children as one isolated layer.
    Group {
        children: Vec<Node>,
        /// Static clip in the group's local coordinates, applied to the content.
        clip: Option<LocalPath>,
        /// Static alpha mask, applied after effects.
        mask: Option<Mask>,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Node {
    /// Pre-order index across the whole tree, `0..CompiledScene::node_count`.
    pub index: usize,
    pub id: String,
    /// JSON path of the layer, e.g. `$.layers[2]`, for error messages.
    pub json_path: String,
    pub kind: NodeKind,
    pub anchor: Anchor,
    pub x: Prop,
    pub y: Prop,
    pub scale: Prop,
    /// Per-axis factors, multiplied with `scale`.
    pub scale_x: Prop,
    pub scale_y: Prop,
    /// Clockwise degrees about the anchor point.
    pub rotation: Prop,
    /// Degrees about the vertical axis through the anchor; positive turns
    /// the right side away from the viewer.
    pub rotation_y: Prop,
    /// Viewer distance in pixels for `rotation_y` (2D projection; unused
    /// by 3D layers, which are seen through the camera).
    pub perspective: f64,
    /// 3D layer (`threeD`, or a child of a `preserve3d` group): drawn
    /// through the scene camera, depth-sorted with its 3D siblings.
    pub three_d: bool,
    /// 3D depth (positive is away from the viewer), 3D layers only.
    pub z: Prop,
    /// Degrees about the horizontal axis through the anchor (positive tilts
    /// the top away), 3D layers only.
    pub rotation_x: Prop,
    /// 3D group whose children share its parent's 3D space.
    pub preserve_3d: bool,
    /// Draw the back side of a 3D layer (mirrored).
    pub backface_visible: bool,
    pub opacity: Prop,
    /// Applied in list order to the isolated node (see `composite`).
    pub effects: Vec<Effect>,
    pub blend: BlendMode,
    /// Visible frames are `first_frame..end_frame` (end exclusive), already
    /// intersected with all ancestors.
    pub first_frame: u32,
    pub end_frame: u32,
    /// Temporal supersampling of this node (P2.3).
    pub motion_blur: Option<MotionBlur>,
    /// Position (and optionally rotation) from a path (P2.5).
    pub motion_path: Option<Box<MotionPath>>,
}

/// Motion blur: the node is drawn at `samples` times spread evenly over a
/// shutter window centered on the frame time, and the results are averaged.
#[derive(Debug, Clone, PartialEq)]
pub struct MotionBlur {
    pub samples: u32,
    /// Shutter length in frames (0.5 = a 180° shutter).
    pub shutter: f64,
    /// Sample times relative to the frame time, in seconds, ascending.
    pub offsets: Vec<f64>,
}

pub const MAX_MOTION_BLUR_SAMPLES: u32 = 32;

impl MotionBlur {
    /// Sample `i` sits at the center of slot `i` of `samples` equal slots of
    /// the window `[-shutter/2, +shutter/2]` frames.
    pub fn new(samples: u32, shutter: f64, fps: u32) -> Self {
        let n = f64::from(samples.max(1));
        let frame = 1.0 / f64::from(fps.max(1));
        let offsets = (0..samples.max(1))
            .map(|i| shutter * frame * ((f64::from(i) + 0.5) / n - 0.5))
            .collect();
        Self {
            samples,
            shutter,
            offsets,
        }
    }
}

/// Evaluated per-frame node properties.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NodeState {
    pub x: f64,
    pub y: f64,
    /// Effective per-axis scale (`scale * scaleX`, `scale * scaleY`); negative
    /// values (only if authored, see `Prop::sample_signed`) mirror the layer
    /// about its anchor.
    pub scale_x: f64,
    pub scale_y: f64,
    /// Depth scale of meshes: the uniform `scale` only.
    pub scale_z: f64,
    pub rotation: f64,
    /// Degrees about the vertical axis (see `Node::rotation_y`).
    pub rotation_y: f64,
    pub perspective: f64,
    pub three_d: bool,
    pub z: f64,
    pub rotation_x: f64,
    pub opacity: f64,
}

impl NodeState {
    /// Nothing to draw: fully transparent, collapsed on an axis, or seen
    /// exactly edge-on.
    pub fn is_invisible(&self) -> bool {
        self.opacity <= 0.0
            || self.scale_x == 0.0
            || self.scale_y == 0.0
            // Edge-on 2D projection (3D layers depend on the camera).
            || (!self.three_d && self.rotation_y.to_radians().cos().abs() < 1e-9)
    }
}

/// Default vertical field of view of the camera (degrees).
pub const DEFAULT_FOV: f64 = 40.0;
/// Accepted field of view range (degrees).
pub const FOV_RANGE: (f64, f64) = (1.0, 170.0);

/// The scene camera for 3D layers: a position looking at a target point.
/// World axes: x right, y down, z away from the viewer (pixels).
#[derive(Debug, Clone, PartialEq)]
pub struct Camera {
    pub x: Prop,
    pub y: Prop,
    /// `None` = the distance at which the z = 0 plane appears at 1:1.
    pub z: Option<Prop>,
    pub target_x: Prop,
    pub target_y: Prop,
    pub target_z: Prop,
    pub fov: Prop,
    pub roll: Prop,
}

/// Camera values at one time.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CameraState {
    pub position: [f64; 3],
    pub target: [f64; 3],
    /// Vertical field of view, degrees.
    pub fov: f64,
    pub roll: f64,
    /// Focal length in pixels: `height / 2 / tan(fov / 2)`.
    pub zoom: f64,
}

impl Camera {
    /// The default camera of a `width`x`height` scene: centered, looking
    /// along +z at the z = 0 plane, which it shows at 1:1.
    pub fn default_for(width: f64, height: f64) -> Self {
        Camera {
            x: Prop::Static(width / 2.0),
            y: Prop::Static(height / 2.0),
            z: None,
            target_x: Prop::Static(width / 2.0),
            target_y: Prop::Static(height / 2.0),
            target_z: Prop::Static(0.0),
            fov: Prop::Static(DEFAULT_FOV),
            roll: Prop::Static(0.0),
        }
    }

    pub fn state_at(&self, t: f64, height: f64) -> CameraState {
        let fov = self.fov.sample(t).clamp(FOV_RANGE.0, FOV_RANGE.1);
        let zoom = height / 2.0 / (fov.to_radians() / 2.0).tan();
        let z = self.z.as_ref().map_or(-zoom, |z| z.sample(t));
        CameraState {
            position: [self.x.sample(t), self.y.sample(t), z],
            target: [
                self.target_x.sample(t),
                self.target_y.sample(t),
                self.target_z.sample(t),
            ],
            fov,
            roll: self.roll.sample(t),
            zoom,
        }
    }
}

/// Default viewer distance for `rotationY` (pixels).
pub const DEFAULT_PERSPECTIVE: f64 = 1000.0;

impl NodeKind {
    /// Source seconds of a video layer at composition time `t` (>= 0).
    pub fn video_seconds(&self, t: f64) -> Option<f64> {
        match self {
            NodeKind::Video {
                source_start,
                origin,
                ..
            } => Some((source_start + (t - origin)).max(0.0)),
            _ => None,
        }
    }
}

impl Node {
    pub fn is_visible(&self, frame: u32) -> bool {
        (self.first_frame..self.end_frame).contains(&frame)
    }

    /// Pure function of `t`. Clamp policy for values that easings can push
    /// past their keyframe range (Bézier/spring overshoot): opacity to
    /// `[0, 1]`, scale factors to `>= 0`. Position and rotation are not clamped.
    /// A motion path adds its point to `x`/`y` and, with `autoOrient`, its
    /// tangent angle to `rotation`.
    pub fn state_at(&self, t: f64) -> NodeState {
        let s = self.scale.sample_signed(t);
        let (mut x, mut y, mut rotation) =
            (self.x.sample(t), self.y.sample(t), self.rotation.sample(t));
        if let Some(mp) = &self.motion_path {
            let p = mp.sample(t);
            x += p.x;
            y += p.y;
            if mp.auto_orient {
                rotation += p.angle;
            }
        }
        NodeState {
            x,
            y,
            scale_x: s * self.scale_x.sample_signed(t),
            scale_y: s * self.scale_y.sample_signed(t),
            scale_z: s,
            rotation,
            rotation_y: self.rotation_y.sample(t),
            perspective: self.perspective,
            three_d: self.three_d,
            z: self.z.sample(t),
            rotation_x: self.rotation_x.sample(t),
            opacity: self.opacity.sample(t).clamp(0.0, 1.0),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageAsset {
    pub id: String,
    pub path: PathBuf,
}

/// A local video file (P2.4). Probing and decoding happen outside the core
/// (FFmpeg in the encoder crate) through [`crate::VideoSource`].
#[derive(Debug, Clone, PartialEq)]
pub struct VideoAsset {
    pub id: String,
    pub path: PathBuf,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SvgAsset {
    pub id: String,
    pub path: PathBuf,
    pub doc: SvgDoc,
}

/// One audio track placed on the timeline (P1). Mixing and decoding happen in
/// the encoder (FFmpeg); the core only validates placement.
#[derive(Debug, Clone, PartialEq)]
pub struct AudioClip {
    pub asset_id: String,
    pub path: PathBuf,
    /// Composition time (s) where the clip begins.
    pub start: f64,
    /// Seconds skipped at the beginning of the source.
    pub trim_start: f64,
    /// Maximum seconds played; `None` = until the source or the composition ends.
    pub duration: Option<f64>,
    pub gain_db: f64,
    /// Linear fade-in from silence over the first seconds of the clip (0 = none).
    pub fade_in: f64,
    /// Linear fade-out to silence over the last seconds of the played clip
    /// (it ends where the clip stops playing; 0 = none).
    pub fade_out: f64,
}

/// One styled span of a text layer (rich text `runs`, or the whole `text`).
#[derive(Debug, Clone, PartialEq)]
pub struct TextSpan {
    /// Never empty.
    pub text: String,
    /// Font asset index of the primary family (layer fallbacks follow).
    pub font: usize,
    pub font_size: f64,
    /// Use an italic face of the family, else a synthetic slant.
    pub italic: bool,
    /// Extra pixels after every glyph (may be negative).
    pub letter_spacing: f64,
    /// `None` = the layer color.
    pub color: Option<ColorProp>,
    /// Multiplies the layer opacity, 0..1.
    pub opacity: Prop,
}

/// Largest pattern tile side in pixels (the tile is rasterized once per
/// layer at this size or smaller).
pub const MAX_PATTERN_TILE: f64 = 4096.0;

/// Maximum |letterSpacing| in pixels.
pub const MAX_LETTER_SPACING: f64 = 1000.0;

/// Gain range for audio tracks (dB).
pub const AUDIO_GAIN_DB: (f64, f64) = (-60.0, 24.0);

/// Accepted integrated loudness targets (LUFS).
pub const LOUDNESS_TARGET: (f64, f64) = (-70.0, -5.0);
/// Accepted true-peak ceilings (dBTP).
pub const LOUDNESS_TRUE_PEAK: (f64, f64) = (-9.0, 0.0);
/// Default true-peak ceiling (dBTP).
pub const DEFAULT_TRUE_PEAK: f64 = -1.0;

/// Loudness normalization of the audio mix: the encoder measures the mix
/// (EBU R128 integrated loudness and true peak) and applies one linear gain
/// that reaches `target` without pushing the true peak above `true_peak`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Loudness {
    /// Integrated loudness target, LUFS.
    pub target: f64,
    /// True-peak ceiling, dBTP.
    pub true_peak: f64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FontAsset {
    pub id: String,
    pub family: String,
    pub path: PathBuf,
}

/// Immutable, validated scene. Independent of any renderer or encoder.
#[derive(Debug, Clone, PartialEq)]
pub struct CompiledScene {
    pub size: FrameSize,
    pub fps: u32,
    pub duration: f64,
    pub frame_count: u32,
    /// Opaque, or fully transparent (alpha 0) for `"transparent"`.
    pub background: Rgba8,
    pub images: Vec<ImageAsset>,
    pub fonts: Vec<FontAsset>,
    pub svgs: Vec<SvgAsset>,
    /// Audio tracks in declaration order (empty = silent output).
    pub audio: Vec<AudioClip>,
    /// Normalize the audio mix to a loudness target (`None` = mix as is).
    pub loudness: Option<Loudness>,
    /// Video assets referenced by video layers (by index).
    pub videos: Vec<VideoAsset>,
    /// Top-level layers, back-to-front.
    pub nodes: Vec<Node>,
    /// Total nodes in the tree (all depths).
    pub node_count: usize,
    /// How blur and shadow effects are computed (`blurQuality`).
    pub blur_quality: BlurQuality,
    /// Camera of the 3D layers (the default camera if none is authored).
    pub camera: Camera,
    /// Lights of mesh layers (`default_lights()` if none are authored).
    pub lights: Vec<Light>,
}

impl CompiledScene {
    pub fn frame_time(&self, frame: u32) -> f64 {
        crate::timeline::frame_time(frame, self.fps)
    }

    /// Visit every node in pre-order (index order).
    pub fn visit<'s>(&'s self, f: &mut impl FnMut(&'s Node)) {
        fn walk<'s>(nodes: &'s [Node], f: &mut impl FnMut(&'s Node)) {
            for n in nodes {
                f(n);
                if let NodeKind::Group { children, .. } = &n.kind {
                    walk(children, f);
                }
            }
        }
        walk(&self.nodes, f);
    }
}

/// Read and compile a composition file. Assets resolve relative to its directory.
pub fn load_composition(path: &Path, limits: &Limits) -> Result<CompiledScene, LoadError> {
    let io_err = |source| LoadError::Io {
        path: path.to_owned(),
        source,
    };
    let file = std::fs::File::open(path).map_err(io_err)?;
    let mut json = String::new();
    file.take(limits.max_composition_bytes + 1)
        .read_to_string(&mut json)
        .map_err(io_err)?;
    if json.len() as u64 > limits.max_composition_bytes {
        return Err(LoadError::TooLarge {
            path: path.to_owned(),
            limit: limits.max_composition_bytes,
        });
    }
    let root = path
        .canonicalize()
        .map_err(io_err)?
        .parent()
        .map(Path::to_owned)
        .ok_or_else(|| io_err(std::io::Error::other("composition has no parent directory")))?;
    compile_composition(&json, &root, limits)
}

/// Compile JSON text. `root` must be a canonical directory for asset resolution.
pub fn compile_composition(
    json: &str,
    root: &Path,
    limits: &Limits,
) -> Result<CompiledScene, LoadError> {
    let value: serde_json::Value = serde_json::from_str(json).map_err(|e| LoadError::Parse {
        path: "$".into(),
        message: e.to_string(),
    })?;
    match value.get("version") {
        Some(v) if v.as_f64() == Some(1.0) => {}
        Some(v) => {
            return Err(LoadError::Invalid(vec![Issue::invalid(
                "$.version",
                format!("unsupported version {v}; supported versions: 1"),
            )]))
        }
        None => {
            return Err(LoadError::Parse {
                path: "$".into(),
                message: "missing field `version` (or root is not an object)".into(),
            })
        }
    }
    let comp: schema::Composition =
        serde_path_to_error::deserialize(value).map_err(|e| LoadError::Parse {
            path: json_path(&e.path().to_string()),
            message: e.inner().to_string(),
        })?;
    Compiler::new(limits).compile(comp, root)
}

fn json_path(serde_path: &str) -> String {
    if serde_path == "." || serde_path.is_empty() {
        "$".into()
    } else {
        format!("$.{serde_path}")
    }
}

struct Compiler<'a> {
    limits: &'a Limits,
    issues: Vec<Issue>,
    ids: HashSet<String>,
    next_index: usize,
    total_keyframes: usize,
    /// 3D layers compiled so far.
    three_d_layers: usize,
    /// Mesh layers compiled so far.
    mesh_layers: usize,
    /// Symbol definitions (`$.symbols`); cyclic ones are moved to
    /// `cyclic_symbols` (reported once, never expanded).
    symbols: BTreeMap<String, LayerDef>,
    cyclic_symbols: BTreeSet<String>,
}

/// Per-layer compilation context inherited from the parent.
#[derive(Clone, Copy)]
struct Ctx<'m> {
    fps: u32,
    duration: f64,
    frames: u32,
    /// Parent visibility `[first, end)` in frames.
    parent_range: (u32, u32),
    depth: usize,
    image_index: &'m BTreeMap<String, usize>,
    font_index: &'m BTreeMap<String, usize>,
    svg_index: &'m BTreeMap<String, usize>,
    video_index: &'m BTreeMap<String, usize>,
    /// Prepended to layer ids inside symbol instances (`"<use id>/"`).
    id_prefix: &'m str,
    /// Inside a `preserve3d` group: every layer is a 3D layer.
    in_3d_space: bool,
}

impl<'a> Compiler<'a> {
    fn new(limits: &'a Limits) -> Self {
        Self {
            limits,
            issues: Vec::new(),
            ids: HashSet::new(),
            next_index: 0,
            total_keyframes: 0,
            three_d_layers: 0,
            mesh_layers: 0,
            symbols: BTreeMap::new(),
            cyclic_symbols: BTreeSet::new(),
        }
    }

    /// Keep acyclic symbols; report reference cycles at the symbol.
    fn take_symbols(&mut self, mut symbols: BTreeMap<String, LayerDef>) {
        fn refs(l: &LayerDef, out: &mut Vec<String>) {
            if let Some(s) = &l.symbol {
                out.push(s.clone());
            }
            for c in l.children.iter().flatten() {
                refs(c, out);
            }
        }
        let graph: BTreeMap<String, Vec<String>> = symbols
            .iter()
            .map(|(name, l)| {
                let mut out = Vec::new();
                refs(l, &mut out);
                (name.clone(), out)
            })
            .collect();
        // Depth-first search with an explicit stack (no recursion on input).
        let mut cyclic = BTreeSet::new();
        for start in graph.keys() {
            let mut stack: Vec<(String, Vec<String>)> = vec![(start.clone(), vec![start.clone()])];
            let mut seen = BTreeSet::new();
            while let Some((node, trail)) = stack.pop() {
                for next in graph.get(&node).into_iter().flatten() {
                    if next == start {
                        let mut chain = trail.clone();
                        chain.push(next.clone());
                        if cyclic.insert(start.clone()) {
                            self.invalid(
                                format!("$.symbols.{start}"),
                                format!("symbol reference cycle: {}", chain.join(" -> ")),
                            );
                        }
                    } else if seen.insert(next.clone()) {
                        let mut t = trail.clone();
                        t.push(next.clone());
                        stack.push((next.clone(), t));
                    }
                }
            }
        }
        symbols.retain(|name, _| !cyclic.contains(name));
        self.symbols = symbols;
        self.cyclic_symbols = cyclic;
    }

    /// Clone symbol `name` for the `use` layer `u` at `path`: times shifted
    /// by the instance start, overrides applied. `None` if unusable
    /// (already reported).
    fn instantiate(&mut self, u: &LayerDef, path: &str) -> Option<LayerDef> {
        let name = u.symbol.as_deref()?;
        let Some(mut def) = self.symbols.get(name).cloned() else {
            if !self.cyclic_symbols.contains(name) {
                self.invalid(format!("{path}.symbol"), format!("unknown symbol {name:?}"));
            }
            return None;
        };
        shift_times(&mut def, u.start.unwrap_or(0.0));
        for (id, ov) in u.overrides.iter().flatten() {
            let op = format!("{path}.overrides.{id}");
            // "<use id>/<layer id>" reaches into a nested instance: hand the
            // override down to that `use` layer.
            if let Some((head, rest)) = id.split_once('/') {
                match find_layer(&mut def, head) {
                    Some(n) if n.kind == LayerType::Use => {
                        n.overrides
                            .get_or_insert_with(BTreeMap::new)
                            .insert(rest.to_string(), ov.clone());
                    }
                    _ => self.invalid(op, format!("no `use` layer {head:?} in symbol {name:?}")),
                }
                continue;
            }
            if ov.visible == Some(false) {
                if def.id == *id {
                    return None; // the whole instance is hidden
                }
                if !remove_layer(&mut def, id) {
                    self.invalid(op, format!("no layer {id:?} in symbol {name:?}"));
                }
                continue;
            }
            let Some(target) = find_layer(&mut def, id) else {
                self.invalid(op, format!("no layer {id:?} in symbol {name:?}"));
                continue;
            };
            let animated =
                |t: &LayerDef, p: PropertyDef| t.animations.iter().any(|a| a.property == p);
            if let Some(c) = &ov.color {
                let ty = target.kind;
                if !matches!(
                    ty,
                    LayerType::Rect | LayerType::Ellipse | LayerType::Path | LayerType::Text
                ) {
                    self.invalid(
                        format!("{op}.color"),
                        format!("{} layers have no color", ty.name()),
                    );
                } else if matches!(&target.fill, Some(f) if !matches!(f, FillDef::Solid { .. })) {
                    self.invalid(
                        format!("{op}.color"),
                        "the layer has a gradient or pattern fill",
                    );
                } else if animated(target, PropertyDef::Color) {
                    self.invalid(
                        format!("{op}.color"),
                        "the layer's color is animated in the symbol",
                    );
                } else if parse_color(c).is_none() {
                    self.invalid(
                        format!("{op}.color"),
                        format!("invalid color {c:?}; expected #RRGGBB or #RRGGBBAA"),
                    );
                } else {
                    target.fill = None;
                    target.color = Some(c.clone());
                }
            }
            if let Some(o) = ov.opacity {
                if animated(target, PropertyDef::Opacity) {
                    self.invalid(
                        format!("{op}.opacity"),
                        "the layer's opacity is animated in the symbol",
                    );
                } else if self.check_num(&format!("{op}.opacity"), o, 0.0, 1.0, false) {
                    target.opacity = Some(o);
                }
            }
            if let Some(t) = &ov.text {
                if target.kind != LayerType::Text || target.runs.is_some() {
                    self.invalid(
                        format!("{op}.text"),
                        "only plain text layers (with `text`) take a text override",
                    );
                } else {
                    target.text = Some(t.clone());
                }
            }
        }
        Some(def)
    }

    fn invalid(&mut self, path: impl Into<String>, msg: impl Into<String>) {
        self.issues.push(Issue::invalid(path, msg));
    }

    /// Check a finite number in `[min, max]`; `min_exclusive` makes the lower bound open.
    fn check_num(&mut self, path: &str, v: f64, min: f64, max: f64, min_exclusive: bool) -> bool {
        let ok = v.is_finite() && (if min_exclusive { v > min } else { v >= min }) && v <= max;
        if !ok {
            let lo = if min_exclusive { "(" } else { "[" };
            self.invalid(path, format!("value {v} out of range {lo}{min}, {max}]"));
        }
        ok
    }

    fn compile(mut self, c: schema::Composition, root: &Path) -> Result<CompiledScene, LoadError> {
        let size = match FrameSize::new(c.width, c.height) {
            Ok(s) => Some(s),
            Err(e) => {
                self.invalid("$.width", e.to_string());
                None
            }
        };
        if !(1..=120).contains(&c.fps) {
            self.invalid(
                "$.fps",
                format!("fps {} must be an integer in 1..=120", c.fps),
            );
        }
        let max_dur = self.limits.max_duration_seconds;
        let duration_ok = self.check_num("$.duration", c.duration, 0.0, max_dur, true);
        let frames = if duration_ok && (1..=120).contains(&c.fps) {
            match frame_count(c.duration, c.fps) {
                Some(n) if n >= 1 => Some(n),
                _ => {
                    self.invalid("$.duration", "duration is shorter than one frame");
                    None
                }
            }
        } else {
            None
        };
        let background = match parse_color(&c.background) {
            Some(col) if col.a == 255 => Some(col),
            // Transparent output (PNG RGBA via `frame`); MP4 has no alpha.
            None if c.background == "transparent" => Some(Rgba8 {
                r: 0,
                g: 0,
                b: 0,
                a: 0,
            }),
            Some(_) => {
                self.invalid(
                    "$.background",
                    "background must be opaque (#RRGGBB or alpha FF) or \"transparent\"",
                );
                None
            }
            None => {
                self.invalid(
                    "$.background",
                    format!(
                        "invalid color {:?}; expected #RRGGBB or #RRGGBBAA",
                        c.background
                    ),
                );
                None
            }
        };

        let Assets {
            videos,
            video_index,
            images,
            fonts,
            svgs,
            image_index,
            font_index,
            svg_index,
            audio_index,
        } = self.compile_assets(&c.assets, root);
        let audio = self.compile_audio(&c.audio, &audio_index, c.duration);
        let loudness = c
            .loudness
            .and_then(|l| self.compile_loudness(l, c.audio.is_empty()));

        let frames_n = frames.unwrap_or(0);
        let ctx = Ctx {
            fps: c.fps.clamp(1, 120),
            duration: c.duration,
            frames: frames_n,
            parent_range: (0, frames_n),
            depth: 1,
            image_index: &image_index,
            font_index: &font_index,
            svg_index: &svg_index,
            video_index: &video_index,
            id_prefix: "",
            in_3d_space: false,
        };
        self.take_symbols(c.symbols);
        let nodes = self.compile_layers(&c.layers, "$.layers", ctx);
        let camera =
            self.compile_camera(c.camera.as_ref(), f64::from(c.width), f64::from(c.height));
        if c.camera.is_some() && self.three_d_layers == 0 {
            self.invalid(
                "$.camera",
                "the camera only affects `threeD` layers, and there are none",
            );
        }
        let lights = match &c.lights {
            Some(defs) => {
                if self.mesh_layers == 0 {
                    self.invalid(
                        "$.lights",
                        "lights only affect `mesh` layers, and there are none",
                    );
                }
                self.compile_lights(defs)
            }
            None => crate::mesh::default_lights(),
        };
        if self.next_index > self.limits.max_nodes {
            self.invalid(
                "$.layers",
                format!(
                    "{} layers (including nested) exceeds limit {}",
                    self.next_index, self.limits.max_nodes
                ),
            );
        }
        if self.total_keyframes > self.limits.max_total_keyframes {
            self.invalid(
                "$.layers",
                format!(
                    "{} keyframes exceeds limit {}",
                    self.total_keyframes, self.limits.max_total_keyframes
                ),
            );
        }

        match (self.issues.is_empty(), size, frames, background) {
            (true, Some(size), Some(frame_count), Some(background)) => Ok(CompiledScene {
                size,
                fps: c.fps,
                duration: c.duration,
                frame_count,
                background,
                images,
                fonts,
                svgs,
                audio,
                loudness,
                videos,
                nodes,
                node_count: self.next_index,
                blur_quality: match c.blur_quality {
                    schema::BlurQualityDef::Exact => BlurQuality::Exact,
                    schema::BlurQualityDef::Fast => BlurQuality::Fast,
                },
                camera,
                lights,
            }),
            _ => Err(LoadError::Invalid(self.issues)),
        }
    }

    fn compile_assets(
        &mut self,
        assets: &BTreeMap<String, schema::AssetDef>,
        root: &Path,
    ) -> Assets {
        let (mut images, mut fonts, mut svgs) = (Vec::new(), Vec::new(), Vec::new());
        let mut videos = Vec::new();
        let mut video_index = BTreeMap::new();
        let mut audio_index: BTreeMap<String, Option<PathBuf>> = BTreeMap::new();
        let (mut image_index, mut font_index, mut svg_index) =
            (BTreeMap::new(), BTreeMap::new(), BTreeMap::new());
        for (id, def) in assets {
            let path = format!("$.assets.{id}");
            if id.is_empty() {
                self.invalid("$.assets", "asset id must not be empty");
                continue;
            }
            let resolved = match resolve_local_asset(root, &def.src) {
                Ok(p) => Some(p),
                Err(e) => {
                    self.issues.push(Issue::asset(
                        format!("{path}.src"),
                        format!("{e} ({:?})", def.src),
                    ));
                    None
                }
            };
            match def.kind {
                AssetType::Svg => {
                    if def.family.is_some() {
                        self.invalid(
                            format!("{path}.family"),
                            "`family` is only allowed on font assets",
                        );
                    }
                    let doc = resolved.and_then(|p| match self.load_svg(&p) {
                        Ok(doc) => Some((p, doc)),
                        Err(msg) => {
                            self.issues.push(Issue::asset(format!("{path}.src"), msg));
                            None
                        }
                    });
                    match doc {
                        Some((p, doc)) => {
                            svg_index.insert(id.clone(), svgs.len());
                            svgs.push(SvgAsset {
                                id: id.clone(),
                                path: p,
                                doc,
                            });
                        }
                        None => {
                            svg_index.insert(id.clone(), UNRESOLVED);
                        }
                    }
                }
                AssetType::Audio => {
                    if def.family.is_some() {
                        self.invalid(
                            format!("{path}.family"),
                            "`family` is only allowed on font assets",
                        );
                    }
                    // Unresolved: the asset issue is reported; tracks must not add another.
                    audio_index.insert(id.clone(), resolved);
                }
                AssetType::Video => {
                    if def.family.is_some() {
                        self.invalid(
                            format!("{path}.family"),
                            "`family` is only allowed on font assets",
                        );
                    }
                    if let Some(p) = resolved {
                        video_index.insert(id.clone(), videos.len());
                        videos.push(VideoAsset {
                            id: id.clone(),
                            path: p,
                        });
                    } else {
                        video_index.insert(id.clone(), UNRESOLVED);
                    }
                }
                AssetType::Image => {
                    if def.family.is_some() {
                        self.invalid(
                            format!("{path}.family"),
                            "`family` is only allowed on font assets",
                        );
                    }
                    if let Some(p) = resolved {
                        image_index.insert(id.clone(), images.len());
                        images.push(ImageAsset {
                            id: id.clone(),
                            path: p,
                        });
                    } else {
                        // Declared but unresolved: the asset issue is already reported;
                        // referencing layers must not add a second (non-asset) issue.
                        image_index.insert(id.clone(), UNRESOLVED);
                    }
                }
                AssetType::Font => {
                    let family = match &def.family {
                        Some(f) if !f.trim().is_empty() => f.clone(),
                        _ => {
                            self.invalid(
                                format!("{path}.family"),
                                "font assets require a non-empty `family`",
                            );
                            continue;
                        }
                    };
                    if font_index.contains_key(&family) {
                        self.invalid(
                            format!("{path}.family"),
                            format!("font family {family:?} is registered more than once"),
                        );
                        continue;
                    }
                    if let Some(p) = resolved {
                        font_index.insert(family.clone(), fonts.len());
                        fonts.push(FontAsset {
                            id: id.clone(),
                            family,
                            path: p,
                        });
                    } else {
                        // Keep the family known so text layers do not report a second error.
                        font_index.insert(family, UNRESOLVED);
                    }
                }
            }
        }
        Assets {
            videos,
            video_index,
            images,
            fonts,
            svgs,
            image_index,
            font_index,
            svg_index,
            audio_index,
        }
    }

    fn compile_lights(&mut self, defs: &[LightDef]) -> Vec<Light> {
        if defs.len() > MAX_LIGHTS {
            self.invalid("$.lights", format!("at most {MAX_LIGHTS} lights"));
        }
        let mut out = Vec::new();
        for (i, d) in defs.iter().enumerate() {
            let base = format!("$.lights[{i}]");
            let color = |c: &mut Self, col: &Option<String>, int: Option<f64>| {
                let rgb = match col {
                    Some(s) => {
                        let v = c.parse_color_at(&format!("{base}.color"), s);
                        if v.a != 255 {
                            c.invalid(format!("{base}.color"), "light colors must be opaque");
                        }
                        v
                    }
                    None => Rgba8::rgb(255, 255, 255),
                };
                let intensity = int.unwrap_or(1.0);
                c.check_num(
                    &format!("{base}.intensity"),
                    intensity,
                    0.0,
                    MAX_LIGHT_INTENSITY,
                    false,
                );
                light_color(rgb, intensity)
            };
            out.push(match d {
                LightDef::Ambient {
                    color: c,
                    intensity,
                } => Light::Ambient {
                    color: color(self, c, *intensity),
                },
                LightDef::Directional {
                    color: c,
                    intensity,
                    direction,
                    cast_shadow,
                } => {
                    let col = color(self, c, *intensity);
                    let ok = direction.iter().enumerate().all(|(k, v)| {
                        self.check_num(
                            &format!("{base}.direction[{k}]"),
                            *v,
                            -MAX_COORD,
                            MAX_COORD,
                            false,
                        )
                    });
                    let n = direction.iter().map(|v| v * v).sum::<f64>().sqrt();
                    if ok && (n.is_nan() || n <= 1e-9) {
                        self.invalid(format!("{base}.direction"), "direction must not be zero");
                    }
                    let n = if n > 1e-9 { n } else { 1.0 };
                    Light::Directional {
                        color: col,
                        direction: direction.map(|v| v / n),
                        cast_shadow: cast_shadow.unwrap_or(false),
                    }
                }
                LightDef::Point {
                    color: c,
                    intensity,
                    x,
                    y,
                    z,
                    range,
                } => {
                    let col = color(self, c, *intensity);
                    for (k, v) in [("x", x), ("y", y), ("z", z)] {
                        self.check_num(&format!("{base}.{k}"), *v, -MAX_COORD, MAX_COORD, false);
                    }
                    if let Some(r) = range {
                        self.check_num(&format!("{base}.range"), *r, 0.0, MAX_COORD, true);
                    }
                    Light::Point {
                        color: col,
                        position: [*x, *y, *z],
                        range: *range,
                    }
                }
            });
        }
        out
    }

    fn mesh_shape(
        &mut self,
        def: &MeshShapeDef,
        path: &str,
        font_index: &BTreeMap<String, usize>,
    ) -> MeshShape {
        let size = |c: &mut Self, name: &str, v: f64| {
            c.check_num(&format!("{path}.{name}"), v, 0.0, MAX_COORD, true);
            v
        };
        let segments = |c: &mut Self, v: Option<u32>| {
            let s = v.unwrap_or(DEFAULT_SEGMENTS);
            if !(MESH_SEGMENTS.0..=MESH_SEGMENTS.1).contains(&s) {
                c.invalid(
                    format!("{path}.segments"),
                    format!("must be {} to {}", MESH_SEGMENTS.0, MESH_SEGMENTS.1),
                );
            }
            s.clamp(MESH_SEGMENTS.0, MESH_SEGMENTS.1)
        };
        match def {
            MeshShapeDef::Box {
                width,
                height,
                depth,
            } => MeshShape::Box {
                width: size(self, "width", *width),
                height: size(self, "height", *height),
                depth: size(self, "depth", *depth),
            },
            MeshShapeDef::Sphere {
                radius,
                segments: n,
            } => MeshShape::Sphere {
                radius: size(self, "radius", *radius),
                segments: segments(self, *n),
            },
            MeshShapeDef::Cylinder {
                radius,
                height,
                segments: n,
            } => MeshShape::Cylinder {
                radius: size(self, "radius", *radius),
                height: size(self, "height", *height),
                segments: segments(self, *n),
            },
            MeshShapeDef::Plane { width, height } => MeshShape::Plane {
                width: size(self, "width", *width),
                height: size(self, "height", *height),
            },
            MeshShapeDef::Extrude {
                d,
                fill_rule,
                text,
                font_family,
                font_size,
                letter_spacing,
                depth,
            } => {
                let depth = size(self, "depth", *depth);
                let text_fields =
                    font_family.is_some() || font_size.is_some() || letter_spacing.is_some();
                let source = match (d, text) {
                    (Some(d), None) => {
                        if text_fields {
                            self.invalid(
                                path.to_string(),
                                "`fontFamily`, `fontSize` and `letterSpacing` are for `text` extrusion",
                            );
                        }
                        ExtrudeSource::Path(self.local_path(path, d, *fill_rule))
                    }
                    (None, Some(t)) => {
                        if fill_rule.is_some() {
                            self.invalid(
                                format!("{path}.fillRule"),
                                "`fillRule` is for `d` extrusion",
                            );
                        }
                        if t.is_empty() || t.chars().any(char::is_control) {
                            self.invalid(
                                format!("{path}.text"),
                                "must be one non-empty line without control characters",
                            );
                        }
                        let font = match font_family {
                            Some(f) => match font_index.get(f) {
                                Some(&i) => i,
                                None => {
                                    self.invalid(
                                        format!("{path}.fontFamily"),
                                        format!("unknown font family {f:?} (declare a font asset)"),
                                    );
                                    0
                                }
                            },
                            None => {
                                self.invalid(
                                    path.to_string(),
                                    "text extrusion requires `fontFamily`",
                                );
                                0
                            }
                        };
                        let size_px = match font_size {
                            Some(v) => size(self, "fontSize", *v),
                            None => {
                                self.invalid(
                                    path.to_string(),
                                    "text extrusion requires `fontSize`",
                                );
                                1.0
                            }
                        };
                        let ls = letter_spacing.unwrap_or(0.0);
                        self.check_num(
                            &format!("{path}.letterSpacing"),
                            ls,
                            -MAX_LETTER_SPACING,
                            MAX_LETTER_SPACING,
                            false,
                        );
                        ExtrudeSource::Text {
                            text: t.clone(),
                            font,
                            size: size_px,
                            letter_spacing: ls,
                        }
                    }
                    _ => {
                        self.invalid(
                            path.to_string(),
                            "extrude needs exactly one of `d` or `text`",
                        );
                        ExtrudeSource::Path(LocalPath {
                            commands: Vec::new(),
                            fill_rule: FillRule::NonZero,
                        })
                    }
                };
                MeshShape::Extrude { source, depth }
            }
        }
    }

    fn material(&mut self, def: Option<&MaterialDef>, path: &str, is_box: bool) -> Material {
        let mut m = Material::default();
        let Some(d) = def else {
            return m;
        };
        if let Some(c) = &d.color {
            m.color = self.parse_color_at(&format!("{path}.color"), c);
        }
        if let Some(r) = d.roughness {
            self.check_num(&format!("{path}.roughness"), r, 0.0, 1.0, false);
            m.roughness = r.clamp(0.0, 1.0);
        }
        if let Some(c) = &d.emissive {
            m.emissive = self.parse_color_at(&format!("{path}.emissive"), c);
        }
        if let Some(fc) = &d.face_colors {
            if !is_box {
                self.invalid(
                    format!("{path}.faceColors"),
                    "`faceColors` is for box shapes only",
                );
            } else if fc.len() != 6 {
                self.invalid(
                    format!("{path}.faceColors"),
                    "needs 6 colors: front, back, left, right, top, bottom",
                );
            } else {
                let mut out = [m.color; 6];
                for (i, c) in fc.iter().enumerate() {
                    out[i] = self.parse_color_at(&format!("{path}.faceColors[{i}]"), c);
                }
                m.face_colors = Some(out);
            }
        }
        m
    }

    fn compile_camera(
        &mut self,
        def: Option<&schema::CameraDef>,
        width: f64,
        height: f64,
    ) -> Camera {
        let mut cam = Camera::default_for(width, height);
        let Some(d) = def else {
            return cam;
        };
        let base = "$.camera";
        let (mut tracks, _) = self.compile_tracks(&d.animations, base, &|p| {
            if p.is_camera() {
                Ok(())
            } else {
                Err(
                    "is not a camera property (x, y, z, targetX, targetY, targetZ, fov, roll)"
                        .to_string(),
                )
            }
        });
        let mut prop = |c: &mut Self, p: PropertyDef, stat: Option<f64>| -> Option<Prop> {
            let field = p.name();
            match (stat, tracks.remove(&p)) {
                (Some(_), Some(_)) => {
                    c.invalid(
                        format!("{base}.{field}"),
                        format!("`{field}` has both a static value and an animation track"),
                    );
                    None
                }
                (None, Some(t)) => Some(Prop::Animated(t)),
                (Some(v), None) => c
                    .check_property_value(p, &format!("{base}.{field}"), v)
                    .then_some(Prop::Static(v)),
                (None, None) => None,
            }
        };
        let fields = [
            (PropertyDef::X, d.x),
            (PropertyDef::Y, d.y),
            (PropertyDef::Z, d.z),
            (PropertyDef::TargetX, d.target_x),
            (PropertyDef::TargetY, d.target_y),
            (PropertyDef::TargetZ, d.target_z),
            (PropertyDef::Fov, d.fov),
            (PropertyDef::Roll, d.roll),
        ];
        for (p, v) in fields {
            let Some(value) = prop(self, p, v) else {
                continue;
            };
            match p {
                PropertyDef::X => cam.x = value,
                PropertyDef::Y => cam.y = value,
                PropertyDef::Z => cam.z = Some(value),
                PropertyDef::TargetX => cam.target_x = value,
                PropertyDef::TargetY => cam.target_y = value,
                PropertyDef::TargetZ => cam.target_z = value,
                PropertyDef::Fov => cam.fov = value,
                _ => cam.roll = value,
            }
        }
        cam
    }

    fn compile_loudness(&mut self, l: schema::LoudnessDef, no_audio: bool) -> Option<Loudness> {
        let true_peak = l.true_peak.unwrap_or(DEFAULT_TRUE_PEAK);
        let mut ok = true;
        for (field, v, (lo, hi)) in [
            ("target", l.target, LOUDNESS_TARGET),
            ("truePeak", true_peak, LOUDNESS_TRUE_PEAK),
        ] {
            if !(v.is_finite() && (lo..=hi).contains(&v)) {
                self.invalid(
                    format!("$.loudness.{field}"),
                    format!("{field} must be in {lo}..={hi}"),
                );
                ok = false;
            }
        }
        if no_audio {
            self.invalid("$.loudness", "loudness requires at least one audio track");
            ok = false;
        }
        ok.then_some(Loudness {
            target: l.target,
            true_peak,
        })
    }

    fn compile_audio(
        &mut self,
        tracks: &[schema::AudioTrackDef],
        index: &BTreeMap<String, Option<PathBuf>>,
        duration: f64,
    ) -> Vec<AudioClip> {
        if tracks.len() > self.limits.max_audio_tracks {
            self.invalid(
                "$.audio",
                format!(
                    "{} audio tracks exceeds limit {}",
                    tracks.len(),
                    self.limits.max_audio_tracks
                ),
            );
            return Vec::new();
        }
        let mut out = Vec::new();
        for (i, t) in tracks.iter().enumerate() {
            let base = format!("$.audio[{i}]");
            let start = t.start.unwrap_or(0.0);
            let trim_start = t.trim_start.unwrap_or(0.0);
            let gain_db = t.gain_db.unwrap_or(0.0);
            let mut ok = true;
            if !(start.is_finite() && start >= 0.0) {
                self.invalid(format!("{base}.start"), "start must be finite and >= 0");
                ok = false;
            } else if duration.is_finite() && start >= duration {
                self.invalid(
                    format!("{base}.start"),
                    format!("start {start} is not before the composition end ({duration} s)"),
                );
                ok = false;
            }
            if !(trim_start.is_finite() && trim_start >= 0.0) {
                self.invalid(
                    format!("{base}.trimStart"),
                    "trimStart must be finite and >= 0",
                );
                ok = false;
            }
            if let Some(d) = t.duration {
                if !(d.is_finite() && d > 0.0) {
                    self.invalid(
                        format!("{base}.duration"),
                        "duration must be finite and > 0",
                    );
                    ok = false;
                }
            }
            // Longest the clip can play: its duration, cut at the composition end.
            let max_len = t.duration.unwrap_or(f64::INFINITY).min(duration - start);
            let (fade_in, fade_out) = (t.fade_in.unwrap_or(0.0), t.fade_out.unwrap_or(0.0));
            for (field, v) in [("fadeIn", fade_in), ("fadeOut", fade_out)] {
                if !(v.is_finite() && v >= 0.0) {
                    self.invalid(
                        format!("{base}.{field}"),
                        format!("{field} must be finite and >= 0"),
                    );
                    ok = false;
                }
            }
            if ok && max_len.is_finite() && fade_in + fade_out > max_len + 1e-9 {
                self.invalid(
                    format!("{base}.fadeOut"),
                    format!(
                        "fadeIn + fadeOut ({:.3} s) exceed the clip's playing time ({max_len:.3} s)",
                        fade_in + fade_out
                    ),
                );
                ok = false;
            }
            let (lo, hi) = AUDIO_GAIN_DB;
            if !(gain_db.is_finite() && (lo..=hi).contains(&gain_db)) {
                self.invalid(
                    format!("{base}.gainDb"),
                    format!("gainDb must be in {lo}..={hi}"),
                );
                ok = false;
            }
            let path = match index.get(&t.asset) {
                Some(Some(p)) => Some(p.clone()),
                Some(None) => None, // asset issue already reported
                None => {
                    self.invalid(
                        format!("{base}.asset"),
                        format!("unknown audio asset {:?}", t.asset),
                    );
                    None
                }
            };
            if let (true, Some(path)) = (ok, path) {
                out.push(AudioClip {
                    asset_id: t.asset.clone(),
                    path,
                    start,
                    trim_start,
                    duration: t.duration,
                    gain_db,
                    fade_in,
                    fade_out,
                });
            }
        }
        out
    }

    fn load_svg(&self, p: &Path) -> Result<SvgDoc, String> {
        let limit = self.limits.max_svg_bytes;
        let file = std::fs::File::open(p).map_err(|e| format!("cannot open SVG: {e}"))?;
        let mut text = String::new();
        file.take(limit + 1)
            .read_to_string(&mut text)
            .map_err(|e| format!("cannot read SVG as UTF-8: {e}"))?;
        if text.len() as u64 > limit {
            return Err(format!("SVG exceeds {limit} bytes"));
        }
        let svg_limits = SvgLimits {
            max_elements: self.limits.max_svg_elements,
            max_depth: self.limits.max_depth,
            max_path_commands: self.limits.max_path_commands,
        };
        parse_svg(&text, svg_limits).map_err(|e| e.to_string())
    }

    fn compile_layers(&mut self, layers: &[LayerDef], base: &str, ctx: Ctx) -> Vec<Node> {
        let mut nodes = Vec::with_capacity(layers.len());
        for (i, layer) in layers.iter().enumerate() {
            if let Some(node) = self.compile_one(layer, &format!("{base}[{i}]"), ctx) {
                nodes.push(node);
            }
        }
        nodes
    }

    /// Check the (prefixed) id, then compile one layer.
    fn compile_one(&mut self, layer: &LayerDef, path: &str, ctx: Ctx) -> Option<Node> {
        {
            let id = format!("{}{}", ctx.id_prefix, layer.id);
            if layer.id.is_empty() {
                self.invalid(format!("{path}.id"), "id must not be empty");
            } else if layer.id.contains('/') {
                self.invalid(
                    format!("{path}.id"),
                    "`/` is reserved for symbol instance ids (\"<use id>/<layer id>\")",
                );
            } else if !self.ids.insert(id.clone()) {
                self.invalid(format!("{path}.id"), format!("duplicate layer id {id:?}"));
            }
        }
        self.compile_layer(layer, path, ctx)
    }

    fn compile_layer(&mut self, l: &LayerDef, path: &str, ctx: Ctx) -> Option<Node> {
        let Ctx {
            fps,
            duration,
            frames,
            image_index,
            font_index,
            svg_index,
            video_index,
            ..
        } = ctx;
        let index = self.next_index;
        self.next_index += 1;
        let start_issues = self.issues.len();
        let ty = l.kind;
        self.total_keyframes += l
            .animations
            .iter()
            .chain(l.cluster_animation.iter().flat_map(|c| c.animations.iter()))
            .map(|t| t.keyframes.len())
            .sum::<usize>();
        // Type-specific field presence.
        use LayerType as T;
        // (field, present, allowed on, required on)
        let fields: [(&str, bool, &[LayerType], &[LayerType]); 33] = [
            ("shape", l.shape.is_some(), &[T::Mesh], &[T::Mesh]),
            ("material", l.material.is_some(), &[T::Mesh], &[]),
            (
                "width",
                l.width.is_some(),
                &[T::Rect, T::Image, T::Ellipse, T::Svg, T::Video],
                &[T::Rect, T::Image, T::Ellipse, T::Svg, T::Video],
            ),
            (
                "height",
                l.height.is_some(),
                &[T::Rect, T::Image, T::Ellipse, T::Svg, T::Video],
                &[T::Rect, T::Image, T::Ellipse, T::Svg, T::Video],
            ),
            (
                "color",
                l.color.is_some(),
                &[T::Rect, T::Ellipse, T::Path, T::Text],
                &[T::Text],
            ),
            (
                "fill",
                l.fill.is_some(),
                &[T::Rect, T::Ellipse, T::Path],
                &[],
            ),
            (
                "stroke",
                l.stroke.is_some(),
                &[T::Rect, T::Ellipse, T::Path],
                &[],
            ),
            ("cornerRadius", l.corner_radius.is_some(), &[T::Rect], &[]),
            ("d", l.d.is_some(), &[T::Path], &[T::Path]),
            ("fillRule", l.fill_rule.is_some(), &[T::Path], &[]),
            (
                "asset",
                l.asset.is_some(),
                &[T::Image, T::Svg, T::Video],
                &[T::Image, T::Svg, T::Video],
            ),
            ("fit", l.fit.is_some(), &[T::Image, T::Svg, T::Video], &[]),
            ("sourceStart", l.source_start.is_some(), &[T::Video], &[]),
            (
                "particles",
                l.particles.is_some(),
                &[T::Particles],
                &[T::Particles],
            ),
            ("loop", l.looped.is_some(), &[T::Video], &[]),
            ("text", l.text.is_some(), &[T::Text], &[]),
            ("runs", l.runs.is_some(), &[T::Text], &[]),
            ("letterSpacing", l.letter_spacing.is_some(), &[T::Text], &[]),
            ("fontStyle", l.font_style.is_some(), &[T::Text], &[]),
            (
                "fontFamily",
                l.font_family.is_some(),
                &[T::Text],
                &[T::Text],
            ),
            ("fontSize", l.font_size.is_some(), &[T::Text], &[T::Text]),
            (
                "fallbackFamilies",
                l.fallback_families.is_some(),
                &[T::Text],
                &[],
            ),
            ("maxWidth", l.max_width.is_some(), &[T::Text], &[]),
            ("lineHeight", l.line_height.is_some(), &[T::Text], &[]),
            ("align", l.align.is_some(), &[T::Text], &[]),
            ("direction", l.direction.is_some(), &[T::Text], &[]),
            (
                "clusterAnimation",
                l.cluster_animation.is_some(),
                &[T::Text],
                &[],
            ),
            ("children", l.children.is_some(), &[T::Group], &[T::Group]),
            ("symbol", l.symbol.is_some(), &[T::Use], &[T::Use]),
            ("overrides", l.overrides.is_some(), &[T::Use], &[]),
            ("clipPath", l.clip_path.is_some(), &[T::Group], &[]),
            ("mask", l.mask.is_some(), &[T::Group], &[]),
            (
                "anchor",
                l.anchor.is_some(),
                &[
                    T::Rect,
                    T::Image,
                    T::Text,
                    T::Ellipse,
                    T::Path,
                    T::Svg,
                    T::Video,
                ],
                &[],
            ),
        ];
        let shape = matches!(ty, T::Rect | T::Ellipse | T::Path);
        if shape && l.color.is_some() && l.fill.is_some() {
            self.invalid(
                format!("{path}.fill"),
                "`color` and `fill` are mutually exclusive (`color` is shorthand for a solid fill)",
            );
        }
        if shape && l.color.is_none() && l.fill.is_none() && l.stroke.is_none() {
            self.invalid(
                path.to_string(),
                format!(
                    "{} layers need at least one of `color`, `fill` or `stroke`",
                    ty.name()
                ),
            );
        }
        for (name, present, allowed, required_on) in fields {
            let required = required_on.contains(&ty);
            if present && !allowed.contains(&ty) {
                let why = if ty == T::Group && name == "anchor" {
                    " (groups have no intrinsic bounds; the pivot is the group origin)"
                } else {
                    ""
                };
                self.invalid(
                    format!("{path}.{name}"),
                    format!("field `{name}` is not allowed on {} layers{why}", ty.name()),
                );
            } else if !present && required {
                self.invalid(
                    path.to_string(),
                    format!("{} layers require `{name}`", ty.name()),
                );
            }
        }

        // 3D placement: `threeD` layers live at the top level or inside a
        // `preserve3d` group, whose children are all 3D.
        // Meshes are always 3D.
        let mesh = ty == T::Mesh;
        let three_d = ctx.in_3d_space || l.three_d == Some(true) || mesh;
        if ctx.in_3d_space && l.three_d == Some(false) {
            self.invalid(
                format!("{path}.threeD"),
                "children of a `preserve3d` group are always 3D layers",
            );
        } else if mesh && l.three_d == Some(false) {
            self.invalid(format!("{path}.threeD"), "mesh layers are always 3D layers");
        } else if (l.three_d == Some(true) || mesh) && ctx.depth > 1 && !ctx.in_3d_space {
            let field = if mesh { "type" } else { "threeD" };
            self.invalid(
                format!("{path}.{field}"),
                "3D layers must be top-level or inside a `preserve3d` group (a 2D group flattens its children)",
            );
        }
        if mesh {
            self.mesh_layers += 1;
            if l.backface_visible.is_some() {
                self.invalid(
                    format!("{path}.backfaceVisible"),
                    "field `backfaceVisible` is not allowed on mesh layers (solids hide their own back faces)",
                );
            }
        }
        let preserve_3d = l.preserve_3d == Some(true);
        if l.preserve_3d.is_some() {
            if !matches!(ty, T::Group | T::Use) {
                self.invalid(
                    format!("{path}.preserve3d"),
                    format!("field `preserve3d` is not allowed on {} layers", ty.name()),
                );
            } else if preserve_3d && !three_d {
                self.invalid(
                    format!("{path}.preserve3d"),
                    "`preserve3d` requires a 3D group (`threeD: true`)",
                );
            } else if preserve_3d {
                // The children are drawn one by one into the scene: nothing
                // can isolate them as a whole.
                for (field, present) in [
                    ("effects", l.effects.as_ref().is_some_and(|e| !e.is_empty())),
                    ("mask", l.mask.is_some()),
                    ("clipPath", l.clip_path.is_some()),
                    ("blendMode", l.blend_mode.is_some()),
                    ("motionBlur", l.motion_blur.is_some()),
                ] {
                    if present {
                        self.invalid(
                            format!("{path}.{field}"),
                            format!("`{field}` is not allowed on a `preserve3d` group (its children are composited individually)"),
                        );
                    }
                }
            }
        }
        if !three_d {
            for (field, present) in [
                ("z", l.z.is_some()),
                ("rotationX", l.rotation_x.is_some()),
                ("backfaceVisible", l.backface_visible.is_some()),
            ] {
                if present {
                    self.invalid(
                        format!("{path}.{field}"),
                        format!("`{field}` requires a 3D layer (`threeD: true`)"),
                    );
                }
            }
        } else {
            self.three_d_layers += 1;
            if l.perspective.is_some() {
                self.invalid(
                    format!("{path}.perspective"),
                    "3D layers are seen through the camera; `perspective` is for 2D `rotationY` only",
                );
            }
        }

        // Animation tracks.
        let n_effects = l.effects.as_ref().map_or(0, Vec::len);
        let has_stroke = l.stroke.is_some();
        let solid = matches!(ty, T::Rect | T::Ellipse | T::Path | T::Text)
            && (l.color.is_some() || matches!(l.fill, Some(FillDef::Solid { .. })));
        let n_stops = match &l.fill {
            Some(FillDef::Linear { stops, .. } | FillDef::Radial { stops, .. }) => stops.len(),
            _ => 0,
        };
        let n_runs = l.runs.as_ref().map_or(0, Vec::len);
        let (mut tracks, color_tracks) = self.compile_tracks(&l.animations, path, &|p| match p {
            PropertyDef::Color if !solid => Err(
                "requires a solid color on the layer (`color`, a solid `fill`, or text `color`)"
                    .to_string(),
            ),
            PropertyDef::StrokeColor if !has_stroke => {
                Err("requires a `stroke` on the layer".to_string())
            }
            PropertyDef::StopColor(i) if usize::from(i) >= n_stops => Err(format!(
                "refers to a missing gradient stop (the fill has {n_stops})"
            )),
            PropertyDef::RunColor(i) | PropertyDef::RunOpacity(i) if usize::from(i) >= n_runs => {
                Err(format!(
                    "refers to a missing text run (the layer has {n_runs} `runs`)"
                ))
            }
            PropertyDef::CornerRadius if ty != T::Rect => {
                Err(format!("is not applicable to {} layers", ty.name()))
            }
            PropertyDef::StrokeWidth
            | PropertyDef::TrimStart
            | PropertyDef::TrimEnd
            | PropertyDef::TrimOffset
                if !has_stroke =>
            {
                Err("requires a `stroke` on the layer".to_string())
            }
            PropertyDef::DashOffset if !l.stroke.as_ref().is_some_and(|s| s.dash.is_some()) => {
                Err("requires `stroke.dash` on the layer".to_string())
            }
            PropertyDef::PatternX | PropertyDef::PatternY
                if !matches!(l.fill, Some(FillDef::Pattern { .. })) =>
            {
                Err("requires a pattern fill on the layer".to_string())
            }
            PropertyDef::MotionProgress if l.motion_path.is_none() => {
                Err("requires a `motionPath` on the layer".to_string())
            }
            PropertyDef::EffectSigma(i) if usize::from(i) >= n_effects => Err(format!(
                "refers to a missing effect (the layer has {n_effects})"
            )),
            p if p.is_camera_only() => {
                Err("is a camera property (use `$.camera.animations`)".to_string())
            }
            PropertyDef::Z | PropertyDef::RotationX if !three_d => {
                Err("requires a 3D layer (`threeD: true`)".to_string())
            }
            _ => Ok(()),
        });
        let tracked: Vec<PropertyDef> = tracks.keys().copied().collect();
        let mut prop = |c: &mut Self, p: PropertyDef, stat: Option<f64>, default: f64| -> Prop {
            let track = tracks.remove(&p);
            match (stat, track) {
                (Some(_), Some(_)) => {
                    let field = static_field(p);
                    c.invalid(
                        format!("{path}.{field}"),
                        format!(
                            "`{}` has both a static value and an animation track",
                            p.name()
                        ),
                    );
                    Prop::Static(default)
                }
                (None, Some(t)) => Prop::Animated(t),
                (Some(v), None) => {
                    let field = static_field(p);
                    c.check_property_value(p, &format!("{path}.{field}"), v);
                    Prop::Static(v)
                }
                (None, None) => Prop::Static(default),
            }
        };
        let x = prop(self, PropertyDef::X, l.x, 0.0);
        let y = prop(self, PropertyDef::Y, l.y, 0.0);
        let scale = prop(self, PropertyDef::Scale, l.scale, 1.0);
        let scale_x = prop(self, PropertyDef::ScaleX, l.scale_x, 1.0);
        let scale_y = prop(self, PropertyDef::ScaleY, l.scale_y, 1.0);
        let rotation = prop(self, PropertyDef::Rotation, l.rotation, 0.0);
        let rotation_y = prop(self, PropertyDef::RotationY, l.rotation_y, 0.0);
        let z = prop(self, PropertyDef::Z, l.z, 0.0);
        let rotation_x = prop(self, PropertyDef::RotationX, l.rotation_x, 0.0);
        let perspective = l.perspective.unwrap_or(DEFAULT_PERSPECTIVE);
        if l.perspective.is_some() && !three_d {
            self.check_num(
                &format!("{path}.perspective"),
                perspective,
                0.0,
                MAX_COORD,
                true,
            );
            if l.rotation_y.is_none() && rotation_y == Prop::Static(0.0) {
                self.invalid(
                    format!("{path}.perspective"),
                    "perspective requires rotationY (static or a track)",
                );
            }
        }
        let opacity = prop(self, PropertyDef::Opacity, l.opacity, 1.0);
        let corner_radius = prop(self, PropertyDef::CornerRadius, l.corner_radius, 0.0);
        let stroke_width = prop(
            self,
            PropertyDef::StrokeWidth,
            l.stroke.as_ref().and_then(|s| s.width),
            1.0,
        );
        let sd = l.stroke.as_ref();
        let has_trim = sd.is_some_and(|s| {
            s.trim_start.is_some() || s.trim_end.is_some() || s.trim_offset.is_some()
        }) || tracked.iter().any(|p| {
            matches!(
                p,
                PropertyDef::TrimStart | PropertyDef::TrimEnd | PropertyDef::TrimOffset
            )
        });
        let trim = Trim {
            start: prop(
                self,
                PropertyDef::TrimStart,
                sd.and_then(|s| s.trim_start),
                0.0,
            ),
            end: prop(self, PropertyDef::TrimEnd, sd.and_then(|s| s.trim_end), 1.0),
            offset: prop(
                self,
                PropertyDef::TrimOffset,
                sd.and_then(|s| s.trim_offset),
                0.0,
            ),
        };
        let dash_offset = prop(
            self,
            PropertyDef::DashOffset,
            sd.and_then(|s| s.dash_offset),
            0.0,
        );
        let stroke_props = (stroke_width, has_trim.then_some(trim), dash_offset);
        let pattern_offset = match &l.fill {
            Some(FillDef::Pattern { offset, .. }) => [
                prop(self, PropertyDef::PatternX, offset.map(|o| o[0]), 0.0),
                prop(self, PropertyDef::PatternY, offset.map(|o| o[1]), 0.0),
            ],
            _ => [Prop::Static(0.0), Prop::Static(0.0)],
        };
        let motion_progress = prop(
            self,
            PropertyDef::MotionProgress,
            l.motion_path.as_ref().and_then(|m| m.progress),
            0.0,
        );
        // Per-run opacity of rich text (static or `runs[i].opacity` track).
        let run_opacity: Vec<Prop> = l
            .runs
            .iter()
            .flatten()
            .take(MAX_RUNS)
            .enumerate()
            .map(|(i, r)| {
                let key = PropertyDef::RunOpacity(u8::try_from(i).unwrap_or(u8::MAX));
                prop(self, key, r.opacity, 1.0)
            })
            .collect();
        // Effects, in list order.
        let mut effects = Vec::new();
        let defs = l.effects.as_deref().unwrap_or_default();
        if defs.len() > MAX_EFFECTS {
            self.invalid(
                format!("{path}.effects"),
                format!("at most {MAX_EFFECTS} effects per layer"),
            );
        }
        for (i, e) in defs.iter().enumerate().take(MAX_EFFECTS) {
            let epath = format!("{path}.effects[{i}]");
            let key = PropertyDef::EffectSigma(i as u8);
            let static_sigma = match e {
                EffectDef::Blur { sigma } | EffectDef::Shadow { sigma, .. } => *sigma,
            };
            if static_sigma.is_none() && !tracked.contains(&key) {
                self.invalid(
                    format!("{epath}.sigma"),
                    "`sigma` is required (static or animated)",
                );
            }
            let sigma = prop(self, key, static_sigma, 0.0);
            effects.push(match e {
                EffectDef::Blur { .. } => Effect::Blur { sigma },
                EffectDef::Shadow { dx, dy, color, .. } => {
                    let (dx, dy) = (dx.unwrap_or(0.0), dy.unwrap_or(0.0));
                    self.check_num(
                        &format!("{epath}.dx"),
                        dx,
                        -MAX_SHADOW_OFFSET,
                        MAX_SHADOW_OFFSET,
                        false,
                    );
                    self.check_num(
                        &format!("{epath}.dy"),
                        dy,
                        -MAX_SHADOW_OFFSET,
                        MAX_SHADOW_OFFSET,
                        false,
                    );
                    let color = self.parse_color_at(&format!("{epath}.color"), color);
                    Effect::Shadow {
                        dx,
                        dy,
                        sigma,
                        color,
                    }
                }
            });
        }
        let blend = match l.blend_mode.unwrap_or(BlendDef::Normal) {
            BlendDef::Normal => BlendMode::Normal,
            BlendDef::Multiply => BlendMode::Multiply,
            BlendDef::Screen => BlendMode::Screen,
            BlendDef::Add => BlendMode::Add,
        };

        // Visibility [start, end) in seconds -> frames.
        let start = l.start.unwrap_or(0.0);
        let end = l.end.unwrap_or(duration);
        let mut first_frame = 0;
        let mut end_frame = frames;
        if self.check_num(&format!("{path}.start"), start, 0.0, MAX_COORD, false)
            && self.check_num(&format!("{path}.end"), end, 0.0, MAX_COORD, true)
        {
            if start >= end {
                self.invalid(
                    format!("{path}.end"),
                    format!("end ({end}) must be greater than start ({start})"),
                );
            } else {
                let to_frame = |s: f64| {
                    snap_frames(s * f64::from(fps))
                        .ceil()
                        .min(f64::from(frames)) as u32
                };
                first_frame = to_frame(start);
                end_frame = to_frame(end);
            }
        }
        // Visibility intersects all ancestors.
        let (pf, pe) = ctx.parent_range;
        first_frame = first_frame.max(pf);
        end_frame = end_frame.min(pe).max(first_frame);

        // Geometry and content.
        let dim = |c: &mut Self, name: &str, v: Option<f64>| -> f64 {
            let v = v.unwrap_or(f64::NAN);
            if v.is_nan() {
                return 0.0; // missing: already reported
            }
            c.check_num(&format!("{path}.{name}"), v, 0.0, MAX_COORD, true);
            v
        };
        let color = |c: &mut Self| -> Rgba8 {
            match l.color.as_deref().map(|s| (s, parse_color(s))) {
                Some((_, Some(col))) => col,
                Some((s, None)) => {
                    c.invalid(
                        format!("{path}.color"),
                        format!("invalid color {s:?}; expected #RRGGBB or #RRGGBBAA"),
                    );
                    Rgba8::rgb(0, 0, 0)
                }
                None => Rgba8::rgb(0, 0, 0),
            }
        };
        let kind = match ty {
            LayerType::Rect => NodeKind::Rect {
                width: dim(self, "width", l.width),
                height: dim(self, "height", l.height),
                corner_radius,
                fill: self.fill(l, path, &pattern_offset, ctx),
                stroke: self.stroke(l.stroke.as_ref(), path, stroke_props),
            },
            LayerType::Ellipse => NodeKind::Ellipse {
                width: dim(self, "width", l.width),
                height: dim(self, "height", l.height),
                fill: self.fill(l, path, &pattern_offset, ctx),
                stroke: self.stroke(l.stroke.as_ref(), path, stroke_props),
            },
            LayerType::Path => {
                let commands = match l.d.as_deref() {
                    Some(d) => match parse_path_data(d, self.limits.max_path_commands) {
                        Ok(c) => c,
                        Err(e) => {
                            self.invalid(format!("{path}.d"), e.to_string());
                            Vec::new()
                        }
                    },
                    None => Vec::new(),
                };
                NodeKind::Path {
                    commands,
                    fill_rule: match l.fill_rule.unwrap_or(FillRuleDef::Nonzero) {
                        FillRuleDef::Nonzero => FillRule::NonZero,
                        FillRuleDef::Evenodd => FillRule::EvenOdd,
                    },
                    fill: self.fill(l, path, &pattern_offset, ctx),
                    stroke: self.stroke(l.stroke.as_ref(), path, stroke_props),
                }
            }
            LayerType::Svg => {
                let asset = match l.asset.as_deref() {
                    Some(a) => {
                        match svg_index.get(a) {
                            Some(&i) if i != UNRESOLVED => i,
                            Some(_) => 0, // declared but failed: asset issue already reported
                            None => {
                                let msg = if image_index.contains_key(a) {
                                    format!("asset {a:?} is an image asset; svg layers need an svg asset")
                                } else {
                                    format!("unknown svg asset {a:?}")
                                };
                                self.invalid(format!("{path}.asset"), msg);
                                0
                            }
                        }
                    }
                    None => 0,
                };
                NodeKind::Svg {
                    asset,
                    width: dim(self, "width", l.width),
                    height: dim(self, "height", l.height),
                    fit: match l.fit.unwrap_or(FitDef::Contain) {
                        FitDef::Contain => FitMode::Contain,
                        FitDef::Cover => FitMode::Cover,
                        FitDef::Stretch => FitMode::Stretch,
                    },
                }
            }
            LayerType::Image => {
                let asset = match l.asset.as_deref() {
                    Some(a) => match image_index.get(a) {
                        Some(&i) => i,
                        None => {
                            self.invalid(
                                format!("{path}.asset"),
                                format!("unknown image asset {a:?}"),
                            );
                            0
                        }
                    },
                    None => 0,
                };
                NodeKind::Image {
                    asset,
                    width: dim(self, "width", l.width),
                    height: dim(self, "height", l.height),
                    fit: match l.fit.unwrap_or(FitDef::Contain) {
                        FitDef::Contain => FitMode::Contain,
                        FitDef::Cover => FitMode::Cover,
                        FitDef::Stretch => FitMode::Stretch,
                    },
                }
            }
            LayerType::Mesh => {
                let shape = match &l.shape {
                    Some(def) => self.mesh_shape(def, &format!("{path}.shape"), font_index),
                    None => MeshShape::Plane {
                        width: 1.0,
                        height: 1.0,
                    }, // missing field already reported
                };
                let material = self.material(
                    l.material.as_ref(),
                    &format!("{path}.material"),
                    matches!(shape, MeshShape::Box { .. }),
                );
                NodeKind::Mesh { shape, material }
            }
            LayerType::Particles => match &l.particles {
                Some(def) => self.particles(def, &format!("{path}.particles")),
                None => NodeKind::Group {
                    children: Vec::new(),
                    clip: None,
                    mask: None,
                }, // missing field already reported
            },
            LayerType::Video => {
                let asset = match l.asset.as_deref() {
                    Some(a) => match video_index.get(a) {
                        Some(&i) => i,
                        None => {
                            self.invalid(
                                format!("{path}.asset"),
                                format!("unknown video asset {a:?}"),
                            );
                            0
                        }
                    },
                    None => 0,
                };
                let source_start = l.source_start.unwrap_or(0.0);
                self.check_num(
                    &format!("{path}.sourceStart"),
                    source_start,
                    0.0,
                    MAX_COORD,
                    false,
                );
                NodeKind::Video {
                    asset,
                    width: dim(self, "width", l.width),
                    height: dim(self, "height", l.height),
                    fit: match l.fit.unwrap_or(FitDef::Contain) {
                        FitDef::Contain => FitMode::Contain,
                        FitDef::Cover => FitMode::Cover,
                        FitDef::Stretch => FitMode::Stretch,
                    },
                    source_start,
                    origin: l.start.unwrap_or(0.0),
                    looped: l.looped.unwrap_or(false),
                }
            }
            LayerType::Text => {
                let runs = l.runs.as_deref().unwrap_or_default();
                let text: String = match (&l.text, &l.runs) {
                    (Some(_), Some(_)) => {
                        self.invalid(
                            format!("{path}.runs"),
                            "use either `text` or `runs`, not both",
                        );
                        String::new()
                    }
                    (None, None) => {
                        self.invalid(format!("{path}.text"), "text layers need `text` or `runs`");
                        String::new()
                    }
                    (Some(t), None) => t.clone(),
                    (None, Some(r)) => {
                        if r.is_empty() || r.len() > MAX_RUNS {
                            self.invalid(
                                format!("{path}.runs"),
                                format!("must have 1 to {MAX_RUNS} runs"),
                            );
                        }
                        for (i, run) in r.iter().enumerate() {
                            if run.text.is_empty() {
                                self.invalid(
                                    format!("{path}.runs[{i}].text"),
                                    "run text must not be empty",
                                );
                            }
                        }
                        r.iter().map(|run| run.text.as_str()).collect()
                    }
                };
                let text_field = if l.runs.is_some() { "runs" } else { "text" };
                if l.text.is_some() != l.runs.is_some() {
                    let n = text.chars().count();
                    if n == 0 && l.text.is_some() {
                        self.invalid(format!("{path}.text"), "text must not be empty");
                    } else if n > self.limits.max_text_chars {
                        self.invalid(
                            format!("{path}.{text_field}"),
                            format!(
                                "text has {n} characters; limit is {}",
                                self.limits.max_text_chars
                            ),
                        );
                    } else if let Some(ch) = text.chars().find(|c| c.is_control() && *c != '\n') {
                        self.invalid(
                            format!("{path}.{text_field}"),
                            format!("control character U+{:04X} is not supported (use \\n for line breaks)", u32::from(ch)),
                        );
                    }
                }
                let font = match l.font_family.as_deref() {
                    Some(f) => match font_index.get(f) {
                        Some(&i) => i,
                        None => {
                            self.invalid(format!("{path}.fontFamily"), format!("font family {f:?} is not registered in `assets` (no system font fallback)"));
                            0
                        }
                    },
                    None => 0,
                };
                let font_size = l.font_size.unwrap_or(f64::NAN);
                if !font_size.is_nan() {
                    self.check_num(
                        &format!("{path}.fontSize"),
                        font_size,
                        0.0,
                        MAX_FONT_SIZE,
                        true,
                    );
                }
                let mut fallbacks = Vec::new();
                let fams = l.fallback_families.as_deref().unwrap_or_default();
                if fams.len() > MAX_FALLBACK_FAMILIES {
                    self.invalid(
                        format!("{path}.fallbackFamilies"),
                        format!("at most {MAX_FALLBACK_FAMILIES} fallback families"),
                    );
                }
                for (i, f) in fams.iter().enumerate().take(MAX_FALLBACK_FAMILIES) {
                    match font_index.get(f.as_str()) {
                        Some(&fi) if Some(f.as_str()) == l.font_family.as_deref() || fallbacks.contains(&fi) => {
                            self.invalid(format!("{path}.fallbackFamilies[{i}]"), format!("font family {f:?} is listed twice"));
                        }
                        Some(&fi) => fallbacks.push(fi),
                        None => self.invalid(
                            format!("{path}.fallbackFamilies[{i}]"),
                            format!("font family {f:?} is not registered in `assets` (no system font fallback)"),
                        ),
                    }
                }
                let max_width = l.max_width;
                if let Some(w) = max_width {
                    self.check_num(&format!("{path}.maxWidth"), w, 0.0, MAX_COORD, true);
                }
                let line_height = l.line_height;
                if let Some(h) = line_height {
                    self.check_num(
                        &format!("{path}.lineHeight"),
                        h,
                        0.0,
                        MAX_FONT_SIZE * 4.0,
                        true,
                    );
                }
                let align = match l.align.unwrap_or(AlignDef::Left) {
                    AlignDef::Left => TextAlign::Left,
                    AlignDef::Center => TextAlign::Center,
                    AlignDef::Right => TextAlign::Right,
                };
                let direction = resolve_direction(
                    match l.direction.unwrap_or(DirectionDef::Auto) {
                        DirectionDef::Auto => TextDirection::Auto,
                        DirectionDef::Ltr => TextDirection::Ltr,
                        DirectionDef::Rtl => TextDirection::Rtl,
                    },
                    &text,
                );
                let cluster = l.cluster_animation.as_ref().map(|c| {
                    let cpath = format!("{path}.clusterAnimation");
                    let stagger = c.stagger.unwrap_or(0.0);
                    self.check_num(
                        &format!("{cpath}.stagger"),
                        stagger,
                        0.0,
                        MAX_CLUSTER_STAGGER,
                        false,
                    );
                    if c.animations.is_empty() {
                        self.invalid(
                            format!("{cpath}.animations"),
                            "cluster animation needs at least one track",
                        );
                    }
                    let (mut tr, _) = self.compile_tracks(&c.animations, &cpath, &|p| match p {
                        PropertyDef::X
                        | PropertyDef::Y
                        | PropertyDef::Scale
                        | PropertyDef::Rotation
                        | PropertyDef::Opacity => Ok(()),
                        _ => Err(
                            "is not supported for clusters (x, y, scale, rotation, opacity)"
                                .to_string(),
                        ),
                    });
                    let mut take = |p: PropertyDef, d: f64| {
                        tr.remove(&p).map_or(Prop::Static(d), Prop::Animated)
                    };
                    ClusterAnimation {
                        stagger,
                        x: take(PropertyDef::X, 0.0),
                        y: take(PropertyDef::Y, 0.0),
                        scale: take(PropertyDef::Scale, 1.0),
                        rotation: take(PropertyDef::Rotation, 0.0),
                        opacity: take(PropertyDef::Opacity, 1.0),
                    }
                });
                let letter_spacing = l.letter_spacing.unwrap_or(0.0);
                self.check_num(
                    &format!("{path}.letterSpacing"),
                    letter_spacing,
                    -MAX_LETTER_SPACING,
                    MAX_LETTER_SPACING,
                    false,
                );
                let italic = l.font_style == Some(FontStyleDef::Italic);
                let spans: Vec<TextSpan> = if l.runs.is_some() {
                    runs.iter()
                        .take(MAX_RUNS)
                        .enumerate()
                        .map(|(i, r)| {
                            let rp = format!("{path}.runs[{i}]");
                            let font = match r.font_family.as_deref() {
                                Some(f) => font_index.get(f).copied().unwrap_or_else(|| {
                                    self.invalid(format!("{rp}.fontFamily"), format!("font family {f:?} is not registered in `assets` (no system font fallback)"));
                                    font
                                }),
                                None => font,
                            };
                            let size = r.font_size.unwrap_or(font_size);
                            if r.font_size.is_some() {
                                self.check_num(&format!("{rp}.fontSize"), size, 0.0, MAX_FONT_SIZE, true);
                            }
                            let spacing = r.letter_spacing.unwrap_or(letter_spacing);
                            self.check_num(&format!("{rp}.letterSpacing"), spacing, -MAX_LETTER_SPACING, MAX_LETTER_SPACING, false);
                            let color = r.color.as_deref().map(|c| {
                                ColorProp::Static(self.parse_color_at(&format!("{rp}.color"), c))
                            });
                            TextSpan {
                                text: r.text.clone(),
                                font,
                                font_size: size,
                                italic: r.font_style.map_or(italic, |s| s == FontStyleDef::Italic),
                                letter_spacing: spacing,
                                color,
                                opacity: run_opacity.get(i).cloned().unwrap_or(Prop::Static(1.0)),
                            }
                        })
                        .collect()
                } else {
                    vec![TextSpan {
                        text: text.clone(),
                        font,
                        font_size,
                        italic,
                        letter_spacing,
                        color: None,
                        opacity: Prop::Static(1.0),
                    }]
                };
                NodeKind::Text {
                    text,
                    spans,
                    fallbacks,
                    color: ColorProp::Static(color(self)),
                    max_width,
                    line_height,
                    align,
                    direction,
                    cluster,
                }
            }
            LayerType::Group => {
                let children = l.children.as_deref().unwrap_or_default();
                let compiled = if ctx.depth >= self.limits.max_depth {
                    self.invalid(
                        format!("{path}.children"),
                        format!("nesting depth exceeds limit {}", self.limits.max_depth),
                    );
                    Vec::new()
                } else {
                    let child_ctx = Ctx {
                        parent_range: (first_frame, end_frame),
                        depth: ctx.depth + 1,
                        in_3d_space: preserve_3d && three_d,
                        ..ctx
                    };
                    self.compile_layers(children, &format!("{path}.children"), child_ctx)
                };
                let clip = l
                    .clip_path
                    .as_ref()
                    .map(|c| self.local_path(&format!("{path}.clipPath"), &c.d, c.fill_rule));
                let mask = l.mask.as_ref().map(|m| {
                    let mpath = format!("{path}.mask");
                    let opacity = m.opacity.unwrap_or(1.0);
                    self.check_num(&format!("{mpath}.opacity"), opacity, 0.0, 1.0, false);
                    Mask {
                        path: self.local_path(&mpath, &m.d, m.fill_rule),
                        opacity,
                    }
                });
                NodeKind::Group {
                    children: compiled,
                    clip,
                    mask,
                }
            }
            LayerType::Use => {
                // The symbol becomes the only child of a plain group. Its
                // errors point into `$.symbols`; ids gain "<use id>/".
                let name = l.symbol.clone().unwrap_or_default();
                let children = if ctx.depth >= self.limits.max_depth {
                    self.invalid(
                        format!("{path}.symbol"),
                        format!("nesting depth exceeds limit {}", self.limits.max_depth),
                    );
                    Vec::new()
                } else if self.next_index > self.limits.max_nodes {
                    Vec::new() // over the layer limit: reported once at the end
                } else {
                    match self.instantiate(l, path) {
                        Some(def) => {
                            let prefix = format!("{}{}/", ctx.id_prefix, l.id);
                            let child_ctx = Ctx {
                                parent_range: (first_frame, end_frame),
                                depth: ctx.depth + 1,
                                id_prefix: &prefix,
                                in_3d_space: preserve_3d && three_d,
                                ..ctx
                            };
                            self.compile_one(&def, &format!("$.symbols.{name}"), child_ctx)
                                .into_iter()
                                .collect()
                        }
                        None => Vec::new(),
                    }
                };
                NodeKind::Group {
                    children,
                    clip: None,
                    mask: None,
                }
            }
        };

        let mut kind = kind;
        apply_color_tracks(&mut kind, color_tracks);

        let motion_path = l.motion_path.as_ref().and_then(|m| {
            let dp = format!("{path}.motionPath.d");
            match parse_path_data(&m.d, self.limits.max_path_commands) {
                Ok(cmds) => MotionPath::new(&cmds, motion_progress, m.auto_orient.unwrap_or(false))
                    .map(Box::new),
                Err(e) => {
                    self.invalid(dp, e.to_string());
                    None
                }
            }
        });
        let motion_blur = l.motion_blur.as_ref().and_then(|mb| {
            let mp = format!("{path}.motionBlur");
            let samples = mb.samples.unwrap_or(8);
            let shutter = mb.shutter.unwrap_or(0.5);
            let mut ok = true;
            if !(2..=MAX_MOTION_BLUR_SAMPLES).contains(&samples) {
                self.invalid(
                    format!("{mp}.samples"),
                    format!("samples {samples} must be in 2..={MAX_MOTION_BLUR_SAMPLES}"),
                );
                ok = false;
            }
            ok &= self.check_num(&format!("{mp}.shutter"), shutter, 0.0, 1.0, false);
            // A zero shutter samples one instant: same as no motion blur.
            (ok && shutter > 0.0).then(|| MotionBlur::new(samples, shutter, fps))
        });

        let anchor = match l.anchor.unwrap_or(AnchorDef::TopLeft) {
            AnchorDef::TopLeft => Anchor::TopLeft,
            AnchorDef::Center => Anchor::Center,
        };
        (self.issues.len() == start_issues).then(|| Node {
            index,
            id: format!("{}{}", ctx.id_prefix, l.id),
            json_path: path.to_string(),
            kind,
            anchor,
            x,
            y,
            scale,
            scale_x,
            scale_y,
            rotation,
            rotation_y,
            perspective,
            three_d,
            z,
            rotation_x,
            preserve_3d: preserve_3d && three_d,
            backface_visible: l.backface_visible.unwrap_or(true),
            opacity,
            effects,
            blend,
            first_frame,
            end_frame,
            motion_blur,
            motion_path,
        })
    }

    /// `[min, max]` within `[lo, hi]`, `min <= max`.
    fn range(
        &mut self,
        path: &str,
        v: Option<[f64; 2]>,
        default: [f64; 2],
        lo: f64,
        hi: f64,
    ) -> Range {
        let [min, max] = v.unwrap_or(default);
        let ok = self.check_num(&format!("{path}[0]"), min, lo, hi, false)
            & self.check_num(&format!("{path}[1]"), max, lo, hi, false);
        if ok && min > max {
            self.invalid(path, format!("min {min} is greater than max {max}"));
        }
        Range { min, max }
    }

    fn particles(&mut self, d: &schema::ParticlesDef, path: &str) -> NodeKind {
        if !(1..=MAX_PARTICLES).contains(&d.count) {
            self.invalid(
                format!("{path}.count"),
                format!("count {} must be in 1..={MAX_PARTICLES}", d.count),
            );
        }
        let e = d.emitter.as_ref();
        let ep = format!("{path}.emitter");
        let coord = |c: &mut Self, name: &str, v: Option<f64>, lo: f64| {
            let v = v.unwrap_or(0.0);
            c.check_num(&format!("{ep}.{name}"), v, lo, MAX_COORD, false);
            v
        };
        let emitter = [
            coord(self, "x", e.and_then(|e| e.x), -MAX_COORD),
            coord(self, "y", e.and_then(|e| e.y), -MAX_COORD),
            coord(self, "width", e.and_then(|e| e.width), 0.0),
            coord(self, "height", e.and_then(|e| e.height), 0.0),
        ];
        let emit_start = d.emit_start.unwrap_or(0.0);
        self.check_num(
            &format!("{path}.emitStart"),
            emit_start,
            0.0,
            MAX_COORD,
            false,
        );
        let emit_duration = d.emit_duration.unwrap_or(1.0);
        self.check_num(
            &format!("{path}.emitDuration"),
            emit_duration,
            0.0,
            MAX_COORD,
            false,
        );
        let lifetime = self.range(
            &format!("{path}.lifetime"),
            d.lifetime,
            [1.0, 1.0],
            0.001,
            1000.0,
        );
        let speed = self.range(
            &format!("{path}.speed"),
            d.speed,
            [100.0, 100.0],
            0.0,
            100_000.0,
        );
        let direction = self.range(
            &format!("{path}.direction"),
            d.direction,
            [0.0, 360.0],
            -36_000.0,
            36_000.0,
        );
        let size = self.range(&format!("{path}.size"), d.size, [6.0, 6.0], 0.0, 10_000.0);
        let spin = self.range(
            &format!("{path}.spin"),
            d.spin,
            [0.0, 0.0],
            -100_000.0,
            100_000.0,
        );
        let [gx, gy] = d.gravity.unwrap_or([0.0, 0.0]);
        self.check_num(
            &format!("{path}.gravity[0]"),
            gx,
            -MAX_COORD,
            MAX_COORD,
            false,
        );
        self.check_num(
            &format!("{path}.gravity[1]"),
            gy,
            -MAX_COORD,
            MAX_COORD,
            false,
        );
        let fade_out = d.fade_out.unwrap_or(0.25);
        self.check_num(&format!("{path}.fadeOut"), fade_out, 0.0, 1.0, false);
        let mut colors = Vec::new();
        match &d.colors {
            Some(cs) if cs.is_empty() || cs.len() > MAX_PARTICLE_COLORS => self.invalid(
                format!("{path}.colors"),
                format!("1..={MAX_PARTICLE_COLORS} colors required"),
            ),
            Some(cs) => {
                for (i, c) in cs.iter().enumerate() {
                    colors.push(self.parse_color_at(&format!("{path}.colors[{i}]"), c));
                }
            }
            None => colors.push(Rgba8::rgb(255, 255, 255)),
        }
        NodeKind::Particles(Box::new(ParticleSystem {
            seed: d.seed.unwrap_or(0),
            count: d.count.clamp(1, MAX_PARTICLES),
            emitter,
            emit_start,
            emit_duration,
            lifetime,
            speed,
            direction,
            gravity: (gx, gy),
            size,
            spin,
            colors,
            shape: match d.shape.unwrap_or(schema::ParticleShapeDef::Circle) {
                schema::ParticleShapeDef::Circle => ParticleShape::Circle,
                schema::ParticleShapeDef::Square => ParticleShape::Square,
            },
            fade_out,
        }))
    }

    fn local_path(&mut self, path: &str, d: &str, rule: Option<FillRuleDef>) -> LocalPath {
        let commands = match parse_path_data(d, self.limits.max_path_commands) {
            Ok(c) => c,
            Err(e) => {
                self.invalid(format!("{path}.d"), e.to_string());
                Vec::new()
            }
        };
        LocalPath {
            commands,
            fill_rule: match rule.unwrap_or(FillRuleDef::Nonzero) {
                FillRuleDef::Nonzero => FillRule::NonZero,
                FillRuleDef::Evenodd => FillRule::EvenOdd,
            },
        }
    }

    fn parse_color_at(&mut self, path: &str, s: &str) -> Rgba8 {
        parse_color(s).unwrap_or_else(|| {
            self.invalid(
                path,
                format!("invalid color {s:?}; expected #RRGGBB or #RRGGBBAA"),
            );
            Rgba8::rgb(0, 0, 0)
        })
    }

    fn point(&mut self, path: &str, p: [f64; 2]) -> [f64; 2] {
        for (i, v) in p.iter().enumerate() {
            self.check_num(&format!("{path}[{i}]"), *v, -MAX_COORD, MAX_COORD, false);
        }
        p
    }

    fn stops(&mut self, path: &str, stops: &[StopDef]) -> Vec<GradientStop> {
        if !(2..=MAX_STOPS).contains(&stops.len()) {
            self.invalid(
                path,
                format!("gradients need 2..={MAX_STOPS} stops, got {}", stops.len()),
            );
        }
        let mut out = Vec::with_capacity(stops.len());
        for (i, st) in stops.iter().enumerate() {
            let sp = format!("{path}[{i}]");
            self.check_num(&format!("{sp}.offset"), st.offset, 0.0, 1.0, false);
            if i > 0 && st.offset < stops[i - 1].offset {
                self.invalid(
                    format!("{sp}.offset"),
                    "stop offsets must be non-decreasing",
                );
            }
            let color = self.parse_color_at(&format!("{sp}.color"), &st.color);
            out.push(GradientStop {
                offset: st.offset,
                color: ColorProp::Static(color),
            });
        }
        out
    }

    /// Fill from `color` shorthand or `fill`.
    fn fill(
        &mut self,
        l: &LayerDef,
        path: &str,
        pattern_offset: &[Prop; 2],
        ctx: Ctx,
    ) -> Option<Fill> {
        if let Some(c) = l.color.as_deref() {
            return Some(Fill::Solid(ColorProp::Static(
                self.parse_color_at(&format!("{path}.color"), c),
            )));
        }
        let fp = format!("{path}.fill");
        Some(match l.fill.as_ref()? {
            FillDef::Solid { color } => Fill::Solid(ColorProp::Static(
                self.parse_color_at(&format!("{fp}.color"), color),
            )),
            FillDef::Linear { from, to, stops } => {
                let from = self.point(&format!("{fp}.from"), *from);
                let to = self.point(&format!("{fp}.to"), *to);
                if from == to {
                    self.invalid(
                        format!("{fp}.to"),
                        "linear gradient `from` and `to` must differ",
                    );
                }
                Fill::Linear {
                    from,
                    to,
                    stops: self.stops(&format!("{fp}.stops"), stops),
                }
            }
            FillDef::Radial {
                center,
                radius,
                stops,
            } => {
                let center = self.point(&format!("{fp}.center"), *center);
                let rp = format!("{fp}.radius");
                let radius = match *radius {
                    schema::RadiusDef::Circle(r) => {
                        self.check_num(&rp, r, 0.0, MAX_COORD, true);
                        [r, r]
                    }
                    schema::RadiusDef::Ellipse([rx, ry]) => {
                        self.check_num(&format!("{rp}[0]"), rx, 0.0, MAX_COORD, true);
                        self.check_num(&format!("{rp}[1]"), ry, 0.0, MAX_COORD, true);
                        [rx, ry]
                    }
                };
                Fill::Radial {
                    center,
                    radius,
                    stops: self.stops(&format!("{fp}.stops"), stops),
                }
            }
            FillDef::Pattern { tile, size, .. } => {
                let tile = match (ctx.svg_index.get(tile), ctx.image_index.get(tile)) {
                    (Some(&i), _) => PatternTile::Svg(i),
                    (None, Some(&i)) => PatternTile::Image(i),
                    (None, None) => {
                        self.invalid(
                            format!("{fp}.tile"),
                            format!("unknown svg or image asset {tile:?}"),
                        );
                        PatternTile::Svg(0)
                    }
                };
                for (i, v) in size.iter().enumerate() {
                    self.check_num(&format!("{fp}.size[{i}]"), *v, 0.0, MAX_PATTERN_TILE, true);
                }
                Fill::Pattern {
                    tile,
                    size: *size,
                    offset: pattern_offset.clone(),
                }
            }
        })
    }

    fn stroke(
        &mut self,
        def: Option<&StrokeDef>,
        path: &str,
        (width, trim, dash_offset): (Prop, Option<Trim>, Prop),
    ) -> Option<Stroke> {
        let d = def?;
        let sp = format!("{path}.stroke");
        let dash = d.dash.as_ref().and_then(|list| {
            let dp = format!("{sp}.dash");
            if list.is_empty() || list.len() > MAX_DASH {
                self.invalid(dp, format!("must have 1 to {MAX_DASH} lengths"));
                return None;
            }
            let ok = list
                .iter()
                .enumerate()
                .all(|(i, v)| self.check_num(&format!("{dp}[{i}]"), *v, 0.0, MAX_COORD, false));
            if ok && list.iter().sum::<f64>() <= 0.0 {
                self.invalid(dp, "lengths must not all be 0".to_string());
                return None;
            }
            let mut intervals = list.clone();
            if intervals.len() % 2 == 1 {
                intervals.extend_from_slice(list);
            }
            ok.then_some(Dash {
                intervals,
                offset: dash_offset.clone(),
            })
        });
        if d.dash.is_none() && d.dash_offset.is_some() {
            self.invalid(
                format!("{sp}.dashOffset"),
                "requires `stroke.dash`".to_string(),
            );
        }
        let color = self.parse_color_at(&format!("{sp}.color"), &d.color);
        let miter_limit = d.miter_limit.unwrap_or(4.0);
        self.check_num(&format!("{sp}.miterLimit"), miter_limit, 1.0, 1000.0, false);
        Some(Stroke {
            color: ColorProp::Static(color),
            width,
            cap: match d.cap.unwrap_or(CapDef::Butt) {
                CapDef::Butt => StrokeCap::Butt,
                CapDef::Round => StrokeCap::Round,
                CapDef::Square => StrokeCap::Square,
            },
            join: match d.join.unwrap_or(JoinDef::Miter) {
                JoinDef::Miter => StrokeJoin::Miter,
                JoinDef::Round => StrokeJoin::Round,
                JoinDef::Bevel => StrokeJoin::Bevel,
            },
            miter_limit,
            trim,
            dash,
        })
    }

    /// Validate and build tracks; `applicable` rejects properties that do not
    /// apply to the target (message completes "property `p` ...").
    fn compile_tracks(
        &mut self,
        defs: &[TrackDef],
        base: &str,
        applicable: &dyn Fn(PropertyDef) -> Result<(), String>,
    ) -> (
        BTreeMap<PropertyDef, Track>,
        BTreeMap<PropertyDef, ColorTrack>,
    ) {
        let mut tracks: BTreeMap<PropertyDef, Track> = BTreeMap::new();
        let mut colors: BTreeMap<PropertyDef, ColorTrack> = BTreeMap::new();
        for (ti, t) in defs.iter().enumerate() {
            let tpath = format!("{base}.animations[{ti}]");
            if tracks.contains_key(&t.property) || colors.contains_key(&t.property) {
                self.invalid(
                    format!("{tpath}.property"),
                    format!("duplicate track for property `{}`", t.property.name()),
                );
                continue;
            }
            if let Err(why) = applicable(t.property) {
                self.invalid(
                    format!("{tpath}.property"),
                    format!("property `{}` {why}", t.property.name()),
                );
                continue;
            }
            if t.keyframes.is_empty() {
                self.invalid(
                    format!("{tpath}.keyframes"),
                    "a track needs at least one keyframe",
                );
                continue;
            }
            let mut ok = true;
            // Values by kind: numbers for numeric properties, colors for color ones.
            let mut numbers = Vec::with_capacity(t.keyframes.len());
            let mut rgba = Vec::with_capacity(t.keyframes.len());
            for (ki, k) in t.keyframes.iter().enumerate() {
                let kpath = format!("{tpath}.keyframes[{ki}]");
                let vpath = format!("{kpath}.value");
                ok &= self.check_num(&format!("{kpath}.time"), k.time, 0.0, MAX_COORD, false);
                match (&k.value, t.property.is_color()) {
                    (KeyValueDef::Number(v), false) => {
                        ok &= self.check_property_value(t.property, &vpath, *v);
                        numbers.push(*v);
                    }
                    (KeyValueDef::Color(c), true) => match parse_color(c) {
                        Some(col) => rgba.push(col),
                        None => {
                            self.invalid(
                                &vpath,
                                format!("invalid color {c:?}; expected #RRGGBB or #RRGGBBAA"),
                            );
                            ok = false;
                        }
                    },
                    (_, true) => {
                        self.invalid(
                            &vpath,
                            format!(
                                "`{}` keyframes take a color string (#RRGGBB or #RRGGBBAA)",
                                t.property.name()
                            ),
                        );
                        ok = false;
                    }
                    (_, false) => {
                        self.invalid(
                            &vpath,
                            format!("`{}` keyframes take a number", t.property.name()),
                        );
                        ok = false;
                    }
                }
                if ki > 0 && k.time <= t.keyframes[ki - 1].time {
                    self.invalid(
                        format!("{kpath}.time"),
                        "keyframe times must be strictly increasing",
                    );
                    ok = false;
                }
            }
            if !ok {
                continue;
            }
            let mut kfs = Vec::with_capacity(t.keyframes.len());
            for (ki, k) in t.keyframes.iter().enumerate() {
                let epath = format!("{tpath}.keyframes[{ki}].easing");
                let easing = self.easing(&epath, k.easing);
                if let (Some(e), Some(next)) = (easing, t.keyframes.get(ki + 1)) {
                    if let Err(msg) = e.check_segment(next.time - k.time) {
                        self.invalid(&epath, msg);
                        ok = false;
                    }
                }
                ok &= easing.is_some();
                kfs.push((k.time, easing.unwrap_or_default()));
            }
            if !ok {
                continue;
            }
            let built = if t.property.is_color() {
                let keys: Vec<(f64, Rgba8, Easing)> = kfs
                    .iter()
                    .zip(&rgba)
                    .map(|(&(time, easing), &c)| (time, c, easing))
                    .collect();
                ColorTrack::new(&keys).map(|c| {
                    colors.insert(t.property, c);
                })
            } else {
                let keys = kfs
                    .iter()
                    .zip(&numbers)
                    .map(|(&(time, easing), &value)| Keyframe {
                        time,
                        value,
                        easing,
                    })
                    .collect();
                Track::new(keys).map(|track| {
                    tracks.insert(t.property, track);
                })
            };
            if built.is_none() {
                self.invalid(format!("{tpath}.keyframes"), "invalid keyframes");
            }
        }
        (tracks, colors)
    }

    /// Convert and range-check an easing; `None` if invalid (issue recorded).
    fn easing(&mut self, path: &str, def: Option<EasingDef>) -> Option<Easing> {
        Some(match def {
            None => Easing::Linear,
            Some(named @ EasingDef::Named(_)) => named.to_easing(),
            Some(EasingDef::Object(EasingObject::CubicBezier { x1, y1, x2, y2 })) => {
                let mut ok = true;
                for (name, v) in [("x1", x1), ("x2", x2)] {
                    ok &= self.check_num(&format!("{path}.{name}"), v, 0.0, 1.0, false);
                }
                for (name, v) in [("y1", y1), ("y2", y2)] {
                    ok &= self.check_num(
                        &format!("{path}.{name}"),
                        v,
                        -MAX_BEZIER_Y,
                        MAX_BEZIER_Y,
                        false,
                    );
                }
                if !ok {
                    return None;
                }
                Easing::CubicBezier { x1, y1, x2, y2 }
            }
            Some(EasingDef::Object(EasingObject::Spring {
                mass,
                stiffness,
                damping,
            })) => {
                let mut ok = true;
                ok &= self.check_num(&format!("{path}.mass"), mass, 0.0, MAX_SPRING_MASS, true);
                ok &= self.check_num(
                    &format!("{path}.stiffness"),
                    stiffness,
                    0.0,
                    MAX_SPRING_STIFFNESS,
                    true,
                );
                ok &= self.check_num(
                    &format!("{path}.damping"),
                    damping,
                    0.0,
                    MAX_SPRING_DAMPING,
                    true,
                );
                if !ok {
                    return None;
                }
                Easing::Spring {
                    mass,
                    stiffness,
                    damping,
                }
            }
        })
    }

    fn check_property_value(&mut self, p: PropertyDef, path: &str, v: f64) -> bool {
        match p {
            PropertyDef::X | PropertyDef::Y => {
                self.check_num(path, v, -MAX_COORD, MAX_COORD, false)
            }
            PropertyDef::Scale | PropertyDef::ScaleX | PropertyDef::ScaleY => {
                self.check_num(path, v, -MAX_SCALE, MAX_SCALE, false)
            }
            PropertyDef::Opacity => self.check_num(path, v, 0.0, 1.0, false),
            PropertyDef::Rotation
            | PropertyDef::RotationY
            | PropertyDef::RotationX
            | PropertyDef::Roll => self.check_num(path, v, -MAX_COORD, MAX_COORD, false),
            PropertyDef::Z | PropertyDef::TargetX | PropertyDef::TargetY | PropertyDef::TargetZ => {
                self.check_num(path, v, -MAX_COORD, MAX_COORD, false)
            }
            PropertyDef::Fov => self.check_num(path, v, FOV_RANGE.0, FOV_RANGE.1, false),
            PropertyDef::CornerRadius => self.check_num(path, v, 0.0, MAX_COORD, false),
            PropertyDef::StrokeWidth => self.check_num(path, v, 0.0, MAX_STROKE_WIDTH, false),
            PropertyDef::TrimStart | PropertyDef::TrimEnd | PropertyDef::MotionProgress => {
                self.check_num(path, v, 0.0, 1.0, false)
            }
            PropertyDef::TrimOffset => {
                self.check_num(path, v, -MAX_TRIM_OFFSET, MAX_TRIM_OFFSET, false)
            }
            PropertyDef::DashOffset => self.check_num(path, v, -MAX_COORD, MAX_COORD, false),
            PropertyDef::RunOpacity(_) => self.check_num(path, v, 0.0, 1.0, false),
            PropertyDef::PatternX | PropertyDef::PatternY => {
                self.check_num(path, v, -MAX_COORD, MAX_COORD, false)
            }
            PropertyDef::EffectSigma(_) => self.check_num(path, v, 0.0, MAX_SIGMA, false),
            // Color values are checked by `compile_tracks`.
            PropertyDef::Color
            | PropertyDef::StrokeColor
            | PropertyDef::StopColor(_)
            | PropertyDef::RunColor(_) => true,
        }
    }
}

/// Shift every authored time in a symbol copy by `dt` seconds, so symbol
/// time 0 is the instance's `start`. Layers without `start` keep spanning
/// their parent; video and particle layers get `start = dt` so their own
/// clocks begin with the instance.
fn shift_times(l: &mut LayerDef, dt: f64) {
    if dt == 0.0 {
        return;
    }
    let mut stack = vec![l];
    while let Some(l) = stack.pop() {
        l.start = match (l.start, l.kind) {
            (Some(s), _) => Some(s + dt),
            (None, LayerType::Video | LayerType::Particles) => Some(dt),
            (None, _) => None,
        };
        l.end = l.end.map(|e| e + dt);
        let clusters = l
            .cluster_animation
            .iter_mut()
            .flat_map(|c| c.animations.iter_mut());
        for k in l
            .animations
            .iter_mut()
            .chain(clusters)
            .flat_map(|t| t.keyframes.iter_mut())
        {
            k.time += dt;
        }
        stack.extend(l.children.iter_mut().flatten());
    }
}

fn find_layer<'l>(l: &'l mut LayerDef, id: &str) -> Option<&'l mut LayerDef> {
    if l.id == id {
        return Some(l);
    }
    l.children
        .iter_mut()
        .flatten()
        .find_map(|c| find_layer(c, id))
}

fn remove_layer(l: &mut LayerDef, id: &str) -> bool {
    let Some(children) = l.children.as_mut() else {
        return false;
    };
    if let Some(i) = children.iter().position(|c| c.id == id) {
        children.remove(i);
        return true;
    }
    children.iter_mut().any(|c| remove_layer(c, id))
}

/// JSON field that holds the static value of `p` (for error paths).
fn static_field(p: PropertyDef) -> String {
    match p {
        PropertyDef::StrokeWidth => "stroke.width".to_string(),
        PropertyDef::TrimStart => "stroke.trimStart".to_string(),
        PropertyDef::TrimEnd => "stroke.trimEnd".to_string(),
        PropertyDef::TrimOffset => "stroke.trimOffset".to_string(),
        PropertyDef::DashOffset => "stroke.dashOffset".to_string(),
        PropertyDef::MotionProgress => "motionPath.progress".to_string(),
        PropertyDef::PatternX => "fill.offset[0]".to_string(),
        PropertyDef::PatternY => "fill.offset[1]".to_string(),
        // `runs[i].opacity` / `runs[i].color` are already the JSON fields.
        other => other.name(),
    }
}

/// Replace static colors with their animation tracks. Applicability was
/// checked when the tracks were compiled. The static color only declares the
/// paint; its value is never drawn, because a track clamps to its first and
/// last keyframes.
fn apply_color_tracks(kind: &mut NodeKind, mut tracks: BTreeMap<PropertyDef, ColorTrack>) {
    if tracks.is_empty() {
        return;
    }
    let (fill, stroke) = match kind {
        NodeKind::Rect { fill, stroke, .. }
        | NodeKind::Ellipse { fill, stroke, .. }
        | NodeKind::Path { fill, stroke, .. } => (fill.as_mut(), stroke.as_mut()),
        NodeKind::Text { color, spans, .. } => {
            if let Some(t) = tracks.remove(&PropertyDef::Color) {
                *color = ColorProp::Animated(t);
            }
            for (i, span) in spans.iter_mut().enumerate() {
                if let Some(t) = u8::try_from(i)
                    .ok()
                    .and_then(|i| tracks.remove(&PropertyDef::RunColor(i)))
                {
                    span.color = Some(ColorProp::Animated(t));
                }
            }
            return;
        }
        _ => return,
    };
    if let Some(s) = stroke {
        if let Some(t) = tracks.remove(&PropertyDef::StrokeColor) {
            s.color = ColorProp::Animated(t);
        }
    }
    match fill {
        Some(Fill::Solid(c)) => {
            if let Some(t) = tracks.remove(&PropertyDef::Color) {
                *c = ColorProp::Animated(t);
            }
        }
        Some(Fill::Linear { stops, .. } | Fill::Radial { stops, .. }) => {
            for (i, stop) in stops.iter_mut().enumerate() {
                if let Some(t) = u8::try_from(i)
                    .ok()
                    .and_then(|i| tracks.remove(&PropertyDef::StopColor(i)))
                {
                    stop.color = ColorProp::Animated(t);
                }
            }
        }
        Some(Fill::Pattern { .. }) | None => {}
    }
}

#[cfg(test)]
mod tests;

struct Assets {
    videos: Vec<VideoAsset>,
    video_index: BTreeMap<String, usize>,
    images: Vec<ImageAsset>,
    fonts: Vec<FontAsset>,
    svgs: Vec<SvgAsset>,
    image_index: BTreeMap<String, usize>,
    font_index: BTreeMap<String, usize>,
    svg_index: BTreeMap<String, usize>,
    /// Audio asset id -> resolved path (`None` = declared but unresolved).
    audio_index: BTreeMap<String, Option<PathBuf>>,
}
