//! FluxFrame core: composition schema v1 (P0 subset), validation, timeline
//! evaluation and safe local asset resolution.
//!
//! This crate must stay independent of Skia and FFmpeg (PRD §4).

mod assets;
mod color;
mod compile;
mod composite;
mod error;
pub mod helpers;
mod limits;
mod mesh;
mod motion;
mod particles;
mod path_data;
mod schema;
mod svg;
mod text;
mod timeline;
mod vector;
pub mod video;

pub use assets::{resolve_local_asset, AssetPathError};
pub use color::{parse_color, ColorProp, ColorTrack, Rgba8};
pub use compile::VideoAsset;
pub use compile::{
    compile_composition, load_composition, Anchor, AudioClip, Camera, CameraState, CompiledScene,
    FitMode, FontAsset, ImageAsset, Loudness, MotionBlur, Node, NodeKind, NodeState, Prop,
    SvgAsset, TextSpan, AUDIO_GAIN_DB, DEFAULT_FOV, DEFAULT_TRUE_PEAK, FOV_RANGE, LOUDNESS_TARGET,
    LOUDNESS_TRUE_PEAK, MAX_LETTER_SPACING, MAX_MOTION_BLUR_SAMPLES,
};
pub use composite::{
    BlendMode, BlurQuality, Effect, LocalPath, Mask, FAST_BLUR_MIN_SIGMA, MAX_EFFECTS,
    MAX_SHADOW_OFFSET, MAX_SIGMA,
};
pub use error::{Issue, IssueKind, LoadError};
pub use limits::{FrameSize, Limits, MAX_DIMENSION, MAX_PIXELS};
pub use mesh::{
    default_lights, light_color, linear_to_srgb, srgb_to_linear, ExtrudeSource, Light, Material,
    MeshShape, DEFAULT_SEGMENTS, MAX_LIGHTS, MAX_LIGHT_INTENSITY, MESH_SEGMENTS,
};
pub use motion::{MotionPath, PathPoint};
pub use particles::{
    Particle, ParticleShape, ParticleSystem, Range, MAX_PARTICLES, MAX_PARTICLE_COLORS,
};
pub use path_data::{parse_path_data, PathCmd, PathDataError};
pub use svg::{parse_svg, Affine, SvgDoc, SvgError, SvgGeometry, SvgLimits, SvgNode, SvgStroke};
pub use text::{
    resolve_direction, ClusterAnimation, ClusterState, TextAlign, TextDirection,
    MAX_CLUSTER_STAGGER, MAX_FALLBACK_FAMILIES,
};
pub use timeline::{frame_count, frame_time, snap_frames, Easing, Keyframe, Track};
pub use vector::{
    Dash, Fill, FillRule, GradientStop, PatternTile, Stroke, StrokeCap, StrokeJoin, Trim, MAX_DASH,
};
pub use video::{VideoError, VideoInfo, VideoSource, VideoSourceFactory};
