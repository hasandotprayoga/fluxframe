//! Static raster cache (PRD architecture §5, MOTION_GRAPHICS performance).
//!
//! A node with effects (and no mask) is rendered as: content → isolated
//! filter layer in an offscreen device-space surface → blit with the node's
//! opacity and blend. The offscreen result depends only on the node's device
//! matrix, the visible device region and the sampled state of its subtree.
//! Those are hashed into a signature, and an unchanged signature reuses the
//! stored image. The cache only memoizes this path, so output is identical
//! with the cache enabled or disabled (tested), for any frame order.
//!
//! Entries: at most one per node (the latest signature), bounded by bytes.

use std::collections::HashMap;

use fluxframe_core::{ColorProp, Fill, Node, NodeKind, Prop, Stroke};
use skia_safe::{IPoint, IRect, Image, Matrix};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CacheStats {
    pub hits: u64,
    pub misses: u64,
    /// Misses that could not be stored because the byte cap was reached.
    pub not_stored: u64,
    pub bytes: u64,
    pub peak_bytes: u64,
}

struct Entry {
    sig: u64,
    image: Image,
    origin: IPoint,
    bytes: u64,
}

pub(crate) struct RasterCache {
    entries: HashMap<usize, Entry>,
    max: u64,
    pub stats: CacheStats,
}

impl RasterCache {
    pub fn new(max: u64) -> Self {
        Self {
            entries: HashMap::new(),
            max,
            stats: CacheStats::default(),
        }
    }

    pub fn get(&mut self, index: usize, sig: u64) -> Option<(Image, IPoint)> {
        match self.entries.get(&index) {
            Some(e) if e.sig == sig => {
                self.stats.hits += 1;
                Some((e.image.clone(), e.origin))
            }
            _ => {
                self.stats.misses += 1;
                None
            }
        }
    }

    pub fn insert(&mut self, index: usize, sig: u64, image: Image, origin: IPoint) {
        if let Some(old) = self.entries.remove(&index) {
            self.stats.bytes -= old.bytes;
        }
        let bytes = image.width() as u64 * image.height() as u64 * 4;
        if self.stats.bytes + bytes > self.max {
            self.stats.not_stored += 1;
            return;
        }
        self.stats.bytes += bytes;
        self.stats.peak_bytes = self.stats.peak_bytes.max(self.stats.bytes);
        self.entries.insert(
            index,
            Entry {
                sig,
                image,
                origin,
                bytes,
            },
        );
    }
}

/// FNV-1a 64 (explicit and stable; no per-process random seed).
pub(crate) struct Fnv(u64);

impl Fnv {
    pub fn new() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }
    pub fn u64(&mut self, v: u64) {
        for b in v.to_le_bytes() {
            self.0 = (self.0 ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    pub fn f64(&mut self, v: f64) {
        self.u64(v.to_bits());
    }
    pub fn finish(&self) -> u64 {
        self.0
    }
}

/// Signature of what the offscreen for `node` would contain at `(frame, t)`.
/// `m` is the device matrix or, for `local` (3D plane-space) images, only
/// the plane scale: then neither the node's own transform nor the camera is
/// part of the image.
pub(crate) fn signature(
    node: &Node,
    frame: u32,
    t: f64,
    opacity: f32,
    m: &Matrix,
    region: IRect,
    local: bool,
) -> u64 {
    let mut h = Fnv::new();
    h.u64(node.index as u64);
    // Device-space and plane-space (3D) images are different domains.
    h.u64(u64::from(local));
    h.u64(u64::from(opacity.to_bits()));
    for i in 0..9 {
        h.f64(f64::from(m[i]));
    }
    for v in [region.left, region.top, region.right, region.bottom] {
        h.u64(v as u64);
    }
    // The node's own transform is in `m`; its blend is applied at blit.
    for e in &node.effects {
        h.f64(e.sigma().sample(t));
    }
    content(node, frame, t, &mut h);
    h.finish()
}

fn prop(p: &Prop, t: f64, h: &mut Fnv) {
    h.f64(p.sample(t));
}

fn color(c: &ColorProp, t: f64, h: &mut Fnv) {
    if c.is_animated() {
        h.u64(u64::from(u32::from_le_bytes(c.sample(t).to_array())));
    }
}

fn paints(fill: Option<&Fill>, stroke: Option<&Stroke>, t: f64, h: &mut Fnv) {
    match fill {
        Some(Fill::Solid(c)) => color(c, t, h),
        Some(Fill::Linear { stops, .. } | Fill::Radial { stops, .. }) => {
            for s in stops {
                color(&s.color, t, h);
            }
        }
        Some(Fill::Pattern { offset, .. }) => {
            prop(&offset[0], t, h);
            prop(&offset[1], t, h);
        }
        None => {}
    }
    if let Some(s) = stroke {
        prop(&s.width, t, h);
        color(&s.color, t, h);
        if let Some(trim) = &s.trim {
            prop(&trim.start, t, h);
            prop(&trim.end, t, h);
            prop(&trim.offset, t, h);
        }
        if let Some(dash) = &s.dash {
            for v in &dash.intervals {
                h.f64(*v);
            }
            prop(&dash.offset, t, h);
        }
    }
}

/// Own state, effects and content of `node` at `t` (not its index).
fn state(node: &Node, frame: u32, t: f64, h: &mut Fnv) {
    let st = node.state_at(t);
    for v in [
        st.x,
        st.y,
        st.scale_x,
        st.scale_y,
        st.rotation,
        st.rotation_y,
        st.perspective,
        st.z,
        st.rotation_x,
        st.opacity,
    ] {
        h.f64(v);
    }
    for e in &node.effects {
        h.f64(e.sigma().sample(t));
    }
    content(node, frame, t, h);
}

/// Hash of everything `node` would draw at `t`, including its transform.
/// Equal hashes at two times mean identical pixels (the same completeness
/// the raster cache relies on).
/// `extra` holds further values that decide the pixels (the projected matrix
/// of a 3D layer).
pub(crate) fn sample_hash_with(node: &Node, frame: u32, t: f64, extra: &[f64]) -> u64 {
    let mut h = Fnv::new();
    state(node, frame, t, &mut h);
    for v in extra {
        h.f64(*v);
    }
    h.finish()
}

fn content(node: &Node, frame: u32, t: f64, h: &mut Fnv) {
    match &node.kind {
        // Lit by scene lights and shadows: treat every time as different.
        NodeKind::Mesh { .. } => h.f64(t),
        NodeKind::Rect {
            corner_radius,
            fill,
            stroke,
            ..
        } => {
            prop(corner_radius, t, h);
            paints(fill.as_ref(), stroke.as_ref(), t, h);
        }
        NodeKind::Ellipse { fill, stroke, .. } | NodeKind::Path { fill, stroke, .. } => {
            paints(fill.as_ref(), stroke.as_ref(), t, h);
        }
        NodeKind::Text {
            cluster,
            color: c,
            spans,
            ..
        } => {
            if cluster.is_some() {
                h.f64(t); // cluster states depend on t
            }
            color(c, t, h);
            for sp in spans {
                if let Some(sc) = &sp.color {
                    color(sc, t, h);
                }
                prop(&sp.opacity, t, h);
            }
        }
        NodeKind::Image { .. } | NodeKind::Svg { .. } => {}
        NodeKind::Particles(_) => h.f64(t), // every particle moves with t
        // Conservative: the source time, not the frame index (the cache has
        // no decoder info). Same time means the same frame.
        NodeKind::Video { .. } => {
            if let Some(s) = node.kind.video_seconds(t) {
                h.f64(s);
            }
        }
        NodeKind::Group { children, .. } => {
            for c in children {
                let visible = c.is_visible(frame);
                h.u64(u64::from(visible));
                if !visible {
                    continue;
                }
                // A motion-blurred child depends on every sample time.
                match &c.motion_blur {
                    Some(mb) => {
                        for o in &mb.offsets {
                            state(c, frame, t + o, h);
                        }
                    }
                    None => state(c, frame, t, h),
                }
            }
        }
    }
}
