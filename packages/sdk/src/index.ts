// FluxFrame TypeScript SDK (M4): typed builders and timing helpers that
// compile to canonical composition JSON (packages/schema/composition.v1.schema.json).
//
// The SDK never renders and never samples animation. The Rust core stays
// authoritative for validation (`fluxframe validate`) and evaluation. Helpers
// follow the contract in docs/timing-helpers.md and must reproduce
// packages/schema/fixtures/helpers/cases.json exactly (IEEE-754 doubles in the
// specified order, no rounding).
//
// Written with erasable TypeScript only (no enums/namespaces/parameter
// properties), so Node >= 22.18 can run it directly with type stripping.

// ---------------------------------------------------------------- easing

export type NamedEasing = "linear" | "easeInQuad" | "easeOutCubic" | "easeInOutCubic";
export interface CubicBezier { type: "cubicBezier"; x1: number; y1: number; x2: number; y2: number }
export interface Spring { type: "spring"; mass: number; stiffness: number; damping: number }
export type Easing = NamedEasing | CubicBezier | Spring;

export const cubicBezier = (x1: number, y1: number, x2: number, y2: number): CubicBezier =>
  ({ type: "cubicBezier", x1, y1, x2, y2 });
export const spring = (mass: number, stiffness: number, damping: number): Spring =>
  ({ type: "spring", mass, stiffness, damping });

/** Time-reversed easing g(u) = 1 - f(1 - u); `null` for springs. */
export function reversedEasing(e: Easing): Easing | null {
  const T1 = 1.0 / 3.0;
  const T2 = 2.0 / 3.0;
  if (typeof e === "string") {
    switch (e) {
      case "linear": return "linear";
      case "easeInOutCubic": return "easeInOutCubic";
      case "easeInQuad": return cubicBezier(T1, T2, T2, 1.0);
      case "easeOutCubic": return cubicBezier(T1, 0.0, T2, 0.0);
    }
  }
  if (e.type === "cubicBezier") return cubicBezier(1.0 - e.x2, 1.0 - e.y2, 1.0 - e.x1, 1.0 - e.y1);
  return null;
}

// ---------------------------------------------------------------- keyframes

export interface Keyframe { time: number; value: number; easing?: Easing }

const easingOf = (k: Keyframe): Easing => k.easing ?? "linear";
const kf = (time: number, value: number, easing: Easing): Keyframe =>
  easing === "linear" ? { time, value } : { time, value, easing };

export type HelperErrorCode =
  | "empty_clip" | "clip_must_start_at_zero" | "not_increasing" | "discontinuity"
  | "not_loop_closed" | "spring_not_reversible" | "bad_count" | "bad_time"
  | "zero_duration" | "too_many_keyframes" | "duplicate_property" | "bad_color";

export class HelperError extends Error {
  readonly code: HelperErrorCode;
  constructor(code: HelperErrorCode, message: string) {
    super(message);
    this.code = code;
    this.name = "HelperError";
  }
}

/** Default expansion bound: the composition keyframe limit. */
export const MAX_KEYFRAMES = 100_000;

function checkTime(what: string, v: number): void {
  if (!(Number.isFinite(v) && v >= 0)) throw new HelperError("bad_time", `${what} must be finite and >= 0`);
}

/** Keyframes relative to the clip start (first time exactly 0). */
export class Clip {
  readonly keyframes: readonly Keyframe[];

  constructor(keyframes: readonly Keyframe[]) {
    if (keyframes.length === 0) throw new HelperError("empty_clip", "a clip needs at least one keyframe");
    if (keyframes[0].time !== 0) {
      throw new HelperError("clip_must_start_at_zero", "a clip must start at time 0 (use an offset or delay instead)");
    }
    const finite = keyframes.every((k) => Number.isFinite(k.time) && Number.isFinite(k.value));
    const increasing = keyframes.every((k, i) => i === 0 || keyframes[i - 1].time < k.time);
    if (!finite || !increasing) {
      throw new HelperError("not_increasing", "clip keyframe times must be finite and strictly increasing");
    }
    this.keyframes = keyframes.map((k) => kf(k.time, k.value, easingOf(k)));
  }

  get duration(): number {
    return this.keyframes[this.keyframes.length - 1].time;
  }

  /** Absolute keyframes starting at `offset` seconds. */
  at(offset: number): Keyframe[] {
    checkTime("offset", offset);
    return this.keyframes.map((k) => kf(k.time + offset, k.value, easingOf(k)));
  }
}

/** A clip from `from` to `to` over `duration` seconds (explicit initial value). */
export function tween(from: number, to: number, duration: number, easing: Easing = "linear"): Clip {
  return new Clip([kf(0, from, easing), { time: duration, value: to }]);
}

/** Play `clip` backwards with time-reversed easings; springs are rejected. */
export function reverse(clip: Clip): Clip {
  const ks = clip.keyframes;
  const n = ks.length;
  const d = clip.duration;
  const out: Keyframe[] = [];
  for (let j = 0; j < n; j++) {
    const src = ks[n - 1 - j];
    let easing: Easing = "linear";
    if (j + 1 < n) {
      const seg = n - 2 - j;
      const r = reversedEasing(easingOf(ks[seg]));
      if (r === null) {
        throw new HelperError("spring_not_reversible", `segment ${seg} uses a spring easing, which cannot be time-reversed`);
      }
      easing = r;
    }
    out.push(kf(d - src.time, src.value, easing));
  }
  return new Clip(out);
}

function append(out: Keyframe[], next: Clip, start: number, index: number): void {
  const ks = next.keyframes;
  if (out.length === 0) {
    for (const k of ks) out.push(kf(k.time + start, k.value, easingOf(k)));
    return;
  }
  const last = out[out.length - 1];
  if (last.value !== ks[0].value) {
    throw new HelperError("discontinuity",
      `clip ${index} starts at value ${ks[0].value} but the previous clip ends at ${last.value}; sequences must be continuous`);
  }
  let skip = 0;
  if (last.time === start) {
    out[out.length - 1] = kf(last.time, last.value, easingOf(ks[0]));
    skip = 1;
  } else {
    out[out.length - 1] = kf(last.time, last.value, "linear");
  }
  for (const k of ks.slice(skip)) out.push(kf(k.time + start, k.value, easingOf(k)));
}

function bounded(out: Keyframe[], max: number): void {
  if (out.length > max) throw new HelperError("too_many_keyframes", `expansion exceeds ${max} keyframes`);
}

/** Play clips one after another with `gap` seconds between them. */
export function sequence(clips: readonly Clip[], gap = 0, maxKeyframes = MAX_KEYFRAMES): Clip {
  checkTime("gap", gap);
  const out: Keyframe[] = [];
  let offset = 0.0;
  clips.forEach((c, i) => {
    if (i > 0) offset = offset + clips[i - 1].duration + gap;
    append(out, c, offset, i);
    bounded(out, maxKeyframes);
  });
  return new Clip(out);
}

/** Play `clip` `count` times; with `yoyo`, odd iterations play it reversed. */
export function repeat(clip: Clip, count: number, yoyo = false, maxKeyframes = MAX_KEYFRAMES): Clip {
  if (!(Number.isInteger(count) && count >= 1)) throw new HelperError("bad_count", "count must be at least 1");
  const d = clip.duration;
  if (count > 1 && d <= 0) throw new HelperError("zero_duration", "repeat needs a clip with duration > 0");
  const first = clip.keyframes[0].value;
  const last = clip.keyframes[clip.keyframes.length - 1].value;
  if (!yoyo && count > 1 && first !== last) {
    throw new HelperError("not_loop_closed",
      `repeat without yoyo needs a closed loop (first value ${first} != last value ${last})`);
  }
  const estimate = count * Math.max(clip.keyframes.length - 1, 0) + 1;
  if (estimate > maxKeyframes) throw new HelperError("too_many_keyframes", `expansion exceeds ${maxKeyframes} keyframes`);
  const back = yoyo && count > 1 ? reverse(clip) : null;
  const out: Keyframe[] = [];
  for (let k = 0; k < count; k++) {
    const c = back !== null && k % 2 === 1 ? back : clip;
    append(out, c, k * d, k);
  }
  return new Clip(out);
}

/** One absolute track per target: target `i` starts at `delay + i * each`. */
export function stagger(clip: Clip, count: number, delay = 0, each = 0): Keyframe[][] {
  if (!(Number.isInteger(count) && count >= 1)) throw new HelperError("bad_count", "count must be at least 1");
  checkTime("delay", delay);
  checkTime("each", each);
  const out: Keyframe[][] = [];
  for (let i = 0; i < count; i++) out.push(clip.at(delay + i * each));
  return out;
}

/** Combine per-property tracks; a property may appear only once. Sorted by property name. */
export function parallel(tracks: ReadonlyArray<readonly [string, Keyframe[]]>): Array<[string, Keyframe[]]> {
  const seen = new Map<string, Keyframe[]>();
  for (const [prop, kfs] of tracks) {
    if (seen.has(prop)) throw new HelperError("duplicate_property", `property \`${prop}\` is animated by more than one track`);
    seen.set(prop, kfs);
  }
  return [...seen.entries()].sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0));
}

// ---------------------------------------------------------------- composition builders

export type Property =
  | "x" | "y" | "scale" | "scaleX" | "scaleY" | "rotation" | "rotationY" | "opacity" | "cornerRadius" | "strokeWidth"
  | "trimStart" | "trimEnd" | "trimOffset" | "dashOffset" | "motionProgress" | "patternX" | "patternY"
  /** 3D layers only (`threeD: true`). */
  | "z" | "rotationX"
  | `effects[${0 | 1 | 2 | 3 | 4 | 5 | 6 | 7}].sigma`
  /** Opacity of rich-text run i (0..1; requires `runs`). */
  | `runs[${number}].opacity`;

export interface Track { property: Property; keyframes: Keyframe[] }

export const track = (property: Property, keyframes: Keyframe[] | Clip, offset = 0): Track => ({
  property,
  keyframes: keyframes instanceof Clip ? keyframes.at(offset) : keyframes,
});

/** Color properties (P2.1): `color` (solid fill or text), `strokeColor`,
 * and `stops[i].color` of a gradient fill (i in 0..63). Values are
 * `#RRGGBB` or `#RRGGBBAA`; channels interpolate in unpremultiplied sRGB. */
export type ColorProperty = "color" | "strokeColor" | `stops[${number}].color` | `runs[${number}].color`;
export interface ColorKeyframe { time: number; value: string; easing?: Easing }
export interface ColorTrack { property: ColorProperty; keyframes: ColorKeyframe[] }

const COLOR = /^#([0-9A-Fa-f]{6}|[0-9A-Fa-f]{8})$/;

export const colorTrack = (property: ColorProperty, keyframes: ColorKeyframe[]): ColorTrack => {
  for (const k of keyframes) {
    if (!COLOR.test(k.value)) throw new HelperError("bad_color", `invalid color ${JSON.stringify(k.value)}; expected #RRGGBB or #RRGGBBAA`);
  }
  return { property, keyframes };
};

export interface GradientStop { offset: number; color: string }
export type Fill =
  | { type: "solid"; color: string }
  | { type: "linear"; from: [number, number]; to: [number, number]; stops: GradientStop[] }
  /** `radius`: a circle, or [rx, ry] for an axis-aligned ellipse. */
  | { type: "radial"; center: [number, number]; radius: number | [number, number]; stops: GradientStop[] }
  /** Repeating svg/image asset tile stretched to `size`; animate the offset with patternX / patternY. */
  | { type: "pattern"; tile: string; size: [number, number]; offset?: [number, number] };
export interface Stroke {
  color: string; width?: number; cap?: "butt" | "round" | "square";
  join?: "miter" | "round" | "bevel"; miterLimit?: number;
  /** Stroke trim (P2.2), fractions of the path length; trims the stroke only. */
  trimStart?: number; trimEnd?: number; trimOffset?: number;
  /** On/off lengths in px (odd lists repeat, as in SVG); applied after trim. Animate `dashOffset` to march. */
  dash?: number[]; dashOffset?: number;
}
export type Effect =
  | { type: "blur"; sigma?: number }
  | { type: "shadow"; dx: number; dy: number; sigma?: number; color: string };
export type BlendMode = "normal" | "multiply" | "screen" | "add";

export interface Common {
  x?: number; y?: number; scale?: number; scaleX?: number; scaleY?: number; rotation?: number; opacity?: number;
  /** Degrees about the vertical axis through the anchor (2D perspective projection). */
  rotationY?: number;
  /** 2D layers: viewer distance in px for rotationY (default 1000; requires rotationY). */
  perspective?: number;
  /**
   * 3D layer, seen through the composition `camera` and drawn far to near
   * with its 3D siblings. Top level or inside a `preserve3d` group only.
   */
  threeD?: boolean;
  /** 3D layers: depth in px, positive away from the viewer. */
  z?: number;
  /** 3D layers: degrees about the horizontal axis; positive tilts the top away. */
  rotationX?: number;
  /** 3D layers: draw the mirrored back side (default true). */
  backfaceVisible?: boolean;
  start?: number; end?: number; animations?: Array<Track | ColorTrack>; effects?: Effect[]; blendMode?: BlendMode;
  /** P2.3: average of `samples` (2..32, default 8) draws over a shutter of `shutter` frames (0..1, default 0.5), centered on the frame time. */
  motionBlur?: { samples?: number; shutter?: number };
  /** P2.5: position = (x, y) + point at `progress` (0..1 of the length) on `d`; animate with track("motionProgress", …). */
  motionPath?: { d: string; progress?: number; autoOrient?: boolean };
}
export interface Paint { color?: string; fill?: Fill; stroke?: Stroke }
type Anchor = { anchor?: "top-left" | "center" };

export interface RectLayer extends Common, Paint, Anchor { id: string; type: "rect"; width: number; height: number; cornerRadius?: number }
export interface EllipseLayer extends Common, Paint, Anchor { id: string; type: "ellipse"; width: number; height: number }
export interface PathLayer extends Common, Paint, Anchor { id: string; type: "path"; d: string; fillRule?: "nonzero" | "evenodd" }
export interface ImageLayer extends Common, Anchor {
  id: string; type: "image"; asset: string; width: number; height: number; fit?: "contain" | "cover" | "stretch";
}
export interface SvgLayer extends Common, Anchor {
  id: string; type: "svg"; asset: string; width: number; height: number; fit?: "contain" | "cover" | "stretch";
}
/** P2.4: frames of a local video asset; source time = sourceStart + (t - start). */
export interface VideoLayer extends Common, Anchor {
  id: string; type: "video"; asset: string; width: number; height: number; fit?: "contain" | "cover" | "stretch";
  sourceStart?: number; loop?: boolean;
}
/** P2.5: seeded closed-form particles; ranges are [min, max]. */
export interface Particles {
  count: number; seed?: number; emitter?: { x?: number; y?: number; width?: number; height?: number };
  emitStart?: number; emitDuration?: number; lifetime?: [number, number]; speed?: [number, number];
  direction?: [number, number]; gravity?: [number, number]; size?: [number, number]; spin?: [number, number];
  colors?: string[]; shape?: "circle" | "square"; fadeOut?: number;
}
export interface ParticlesLayer extends Common { id: string; type: "particles"; particles: Particles }
export interface ClusterAnimation { stagger?: number; animations: Track[] }
/** One styled span of rich text; unset fields inherit from the layer. */
export interface TextRun {
  text: string; color?: string; opacity?: number; fontFamily?: string; fontSize?: number;
  fontStyle?: "normal" | "italic"; letterSpacing?: number;
}
interface TextBase extends Common, Anchor {
  id: string; type: "text"; fontFamily: string; fontSize: number; color: string;
  fallbackFamilies?: string[]; maxWidth?: number; lineHeight?: number;
  align?: "left" | "center" | "right"; direction?: "auto" | "ltr" | "rtl"; clusterAnimation?: ClusterAnimation;
  /** Extra pixels between glyphs (may be negative). */
  letterSpacing?: number;
  /** Registered italic face of the family, else a synthetic slant. */
  fontStyle?: "normal" | "italic";
}
/** Exactly one of `text` or `runs` (rich text, animatable via `runs[i].…`). */
export type TextLayer = TextBase & ({ text: string; runs?: never } | { runs: TextRun[]; text?: never });
export interface PathShape { d: string; fillRule?: "nonzero" | "evenodd" }
export interface GroupLayer extends Common {
  id: string; type: "group"; children: Layer[]; clipPath?: PathShape; mask?: PathShape & { opacity?: number };
  /** 3D groups: children stay in the 3D space (each depth-sorted) instead of being flattened. */
  preserve3d?: boolean;
}
/** Per-instance change of a layer inside the symbol, keyed by its id
 * ("<use id>/<layer id>" reaches into a nested instance). */
export interface SymbolOverride { color?: string; opacity?: number; text?: string; visible?: boolean }
/** Instance of `symbols[symbol]`: a group whose child is a copy of the
 * symbol. Ids inside become "<use id>/<layer id>"; symbol times are relative
 * to this layer's `start`. */
export interface UseLayer extends Common {
  id: string; type: "use"; symbol: string; overrides?: Record<string, SymbolOverride>;
  preserve3d?: boolean;
}

export type CameraProperty = "x" | "y" | "z" | "targetX" | "targetY" | "targetZ" | "fov" | "roll";
/**
 * Camera for 3D layers (world: x right, y down, z away). Defaults: centered
 * on the frame, looking at targetZ 0 with fov 40, z where z = 0 shows at 1:1.
 */
export interface Camera {
  x?: number; y?: number; z?: number; targetX?: number; targetY?: number; targetZ?: number;
  /** Vertical field of view, degrees (1..170). */
  fov?: number;
  /** Degrees; positive turns the image clockwise. */
  roll?: number;
  animations?: CameraTrack[];
}
export interface CameraTrack { property: CameraProperty; keyframes: Keyframe[] }
export const cameraTrack = (property: CameraProperty, keyframes: Keyframe[] | Clip, offset = 0): CameraTrack => ({
  property,
  keyframes: keyframes instanceof Clip ? keyframes.at(offset) : keyframes,
});
/** Geometry of a mesh, centered on the layer origin (x right, y down, z away). */
export type MeshShape =
  | { type: "box"; width: number; height: number; depth: number }
  | { type: "sphere"; radius: number; segments?: number }
  /** Axis along y. */
  | { type: "cylinder"; radius: number; height: number; segments?: number }
  /** Two-sided rectangle in the x/y plane (rotationX 90 for a floor). */
  | { type: "plane"; width: number; height: number }
  /** Extrude SVG path data along z. */
  | { type: "extrude"; d: string; fillRule?: "nonzero" | "evenodd"; depth: number }
  /** Extrude one line of text (font asset family) along z. */
  | { type: "extrude"; text: string; fontFamily: string; fontSize: number; letterSpacing?: number; depth: number };
export interface Material {
  color?: string;
  /** 0 = sharp highlight, 1 = matte (default 0.5). */
  roughness?: number;
  emissive?: string;
  /** Box only: front, back, left, right, top, bottom. */
  faceColors?: [string, string, string, string, string, string];
}
/** 3D.2: solid object, always 3D (top level or in a preserve3d group). No anchor. */
export interface MeshLayer extends Omit<Common, "perspective" | "backfaceVisible" | "threeD"> {
  id: string; type: "mesh"; shape: MeshShape; material?: Material; threeD?: true;
}
export type Light =
  | { type: "ambient"; color?: string; intensity?: number }
  /** `direction`: where the light travels (world axes). */
  | { type: "directional"; color?: string; intensity?: number; direction: [number, number, number]; castShadow?: boolean }
  /** `range`: distance at which it fades to 0 (none = no falloff). */
  | { type: "point"; color?: string; intensity?: number; x: number; y: number; z: number; range?: number };

export type Layer =
  | RectLayer | EllipseLayer | PathLayer | ImageLayer | SvgLayer | VideoLayer | TextLayer | GroupLayer | ParticlesLayer
  | UseLayer | MeshLayer;

export type Asset =
  | { type: "image"; src: string }
  | { type: "svg"; src: string }
  | { type: "font"; src: string; family: string }
  | { type: "audio"; src: string }
  | { type: "video"; src: string };

export interface AudioTrack {
  asset: string; start?: number; trimStart?: number; duration?: number; gainDb?: number;
  /** Linear fades in seconds; the fade-out ends where the clip stops playing. */
  fadeIn?: number; fadeOut?: number;
}

/**
 * Normalize the audio mix to `target` LUFS with one linear gain, never
 * pushing the true peak above `truePeak` dBTP (default -1). Needs audio.
 */
export interface Loudness { target: number; truePeak?: number }

export interface Composition {
  version: 1; width: number; height: number; fps: number; duration: number;
  /**
   * Opaque #RRGGBB, or "transparent": PNG RGBA via `fluxframe frame`, or a
   * render to .mov (ProRes 4444) or .webm (VP9). H.264 MP4 rejects it.
   */
  background?: string;
  /** Reusable layers instantiated with `use` layers. */
  symbols?: Record<string, Layer>;
  /** "exact" (default, pixel-exact) or "fast" (sigma >= 10 blurred at reduced resolution; ADR 0017). */
  blurQuality?: "exact" | "fast";
  assets?: Record<string, Asset>; audio?: AudioTrack[]; loudness?: Loudness; camera?: Camera;
  /** Lights of mesh layers (default: soft ambient + shadow-casting key light). */
  lights?: Light[]; layers: Layer[];
}

type Props<L> = L extends unknown ? Omit<L, "id" | "type"> : never;

export const rect = (id: string, p: Props<RectLayer>): RectLayer => ({ id, type: "rect", ...p });
export const ellipse = (id: string, p: Props<EllipseLayer>): EllipseLayer => ({ id, type: "ellipse", ...p });
export const path = (id: string, p: Props<PathLayer>): PathLayer => ({ id, type: "path", ...p });
export const image = (id: string, p: Props<ImageLayer>): ImageLayer => ({ id, type: "image", ...p });
export const svg = (id: string, p: Props<SvgLayer>): SvgLayer => ({ id, type: "svg", ...p });
export const video = (id: string, p: Props<VideoLayer>): VideoLayer => ({ id, type: "video", ...p });
export const particles = (id: string, p: Props<ParticlesLayer>): ParticlesLayer => ({ id, type: "particles", ...p });
export const text = (id: string, p: Props<TextLayer>): TextLayer => ({ id, type: "text", ...p });
/** Instance of a symbol (named `use` in the JSON). */
export const useSymbol = (id: string, symbol: string, p: Omit<Props<UseLayer>, "symbol"> = {}): UseLayer =>
  ({ id, type: "use", symbol, ...p });
export const group = (id: string, children: Layer[], p: Omit<Props<GroupLayer>, "children"> = {}): GroupLayer =>
  ({ id, type: "group", ...p, children });

/** Static values and tracks for the same property conflict (as in the Rust validator). */
const STATIC_PROPS: ReadonlyArray<keyof Common | "cornerRadius"> =
  ["x", "y", "scale", "scaleX", "scaleY", "rotation", "opacity", "cornerRadius"];

export class CompositionError extends Error {
  readonly path: string;
  constructor(path: string, message: string) {
    super(`${path}: ${message}`);
    this.path = path;
    this.name = "CompositionError";
  }
}

function checkLayers(layers: readonly Layer[], base: string, ids: Set<string>): void {
  layers.forEach((l, i) => {
    const p = `${base}[${i}]`;
    if (ids.has(l.id)) throw new CompositionError(`${p}.id`, `duplicate layer id "${l.id}"`);
    ids.add(l.id);
    const props = new Set<string>();
    (l.animations ?? []).forEach((t, ti) => {
      if (props.has(t.property)) {
        throw new CompositionError(`${p}.animations[${ti}].property`, `duplicate track for property \`${t.property}\``);
      }
      props.add(t.property);
    });
    for (const sp of STATIC_PROPS) {
      if (props.has(sp) && (l as unknown as Record<string, unknown>)[sp] !== undefined) {
        throw new CompositionError(`${p}.${sp}`, `\`${sp}\` has both a static value and an animation track`);
      }
    }
    if (l.type === "group") checkLayers(l.children, `${p}.children`, ids);
  });
}

/**
 * Build a composition. Performs the checks the SDK can do locally (unique
 * ids, one track per property, static-vs-track conflicts); everything else
 * is validated by the Rust core (`fluxframe validate`).
 */
export function composition(c: Omit<Composition, "version">): Composition {
  const out: Composition = { version: 1, ...c };
  checkLayers(out.layers, "$.layers", new Set());
  return out;
}

/** Canonical JSON text (2-space indentation, trailing newline). */
export const toJSON = (c: Composition): string => JSON.stringify(c, null, 2) + "\n";
