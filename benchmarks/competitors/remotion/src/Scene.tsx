// Generic renderer for FluxFrame benchmark scenes (fixtures A-E subset).
// Values are sampled from the same keyframes as FluxFrame: hold before the
// first and after the last keyframe; segment easing = the starting keyframe's.
import React, { useEffect, useState } from "react";
import { AbsoluteFill, Img, continueRender, delayRender, staticFile, useCurrentFrame, useVideoConfig } from "remotion";
import { SCENES } from "./scenes";

type Kf = { time: number; value: number; easing?: string };
type Track = { property: string; keyframes: Kf[] };

const EASE: Record<string, (u: number) => number> = {
  linear: (u) => u,
  easeInQuad: (u) => u * u,
  easeOutCubic: (u) => 1 - Math.pow(1 - u, 3),
  easeInOutCubic: (u) => (u < 0.5 ? 4 * u * u * u : 1 - Math.pow(-2 * u + 2, 3) / 2),
};

function sample(ks: Kf[], t: number): number {
  if (t <= ks[0].time) return ks[0].value;
  const last = ks[ks.length - 1];
  if (t >= last.time) return last.value;
  for (let i = 0; i < ks.length - 1; i++) {
    const a = ks[i], b = ks[i + 1];
    if (t < b.time) {
      const u = (t - a.time) / (b.time - a.time);
      return a.value + (b.value - a.value) * EASE[a.easing ?? "linear"](u);
    }
  }
  return last.value;
}

function prop(layer: any, name: string, t: number, dflt: number, shift = 0): number {
  const tr: Track | undefined = (layer.animations ?? []).find((a: Track) => a.property === name);
  if (tr) return sample(tr.keyframes, t - shift);
  return layer[name] ?? dflt;
}

const BLEND: Record<string, string> = { normal: "normal", multiply: "multiply", screen: "screen", add: "plus-lighter" };

function filters(effects: any[], sigma0: number | null): string {
  return effects
    .map((e, i) => {
      const s = i === 0 && sigma0 !== null ? sigma0 : e.sigma ?? 0;
      return e.type === "blur" ? `blur(${s}px)` : `drop-shadow(${e.dx}px ${e.dy}px ${2 * s}px ${e.color})`;
    })
    .join(" ");
}

function Paint({ layer }: { layer: any }) {
  const gid = `g-${layer.id}`;
  let fill = "none";
  let defs: React.ReactNode = null;
  if (layer.color) fill = layer.color;
  else if (layer.fill?.type === "solid") fill = layer.fill.color;
  else if (layer.fill?.type === "linear") {
    const f = layer.fill;
    defs = (
      <defs>
        <linearGradient id={gid} gradientUnits="userSpaceOnUse" x1={f.from[0]} y1={f.from[1]} x2={f.to[0]} y2={f.to[1]}>
          {f.stops.map((s: any, i: number) => <stop key={i} offset={s.offset} stopColor={s.color} />)}
        </linearGradient>
      </defs>
    );
    fill = `url(#${gid})`;
  }
  const s = layer.stroke;
  const stroke = s
    ? { stroke: s.color, strokeWidth: s.width ?? 1, strokeLinecap: s.cap ?? "butt", strokeLinejoin: s.join ?? "miter", strokeMiterlimit: s.miterLimit ?? 4 }
    : {};
  let shape: React.ReactNode;
  if (layer.type === "rect") {
    const r = layer.cornerRadius ?? 0;
    shape = <rect width={layer.width} height={layer.height} rx={r} ry={r} fill={fill} {...stroke} />;
  } else if (layer.type === "ellipse") {
    shape = <ellipse cx={layer.width / 2} cy={layer.height / 2} rx={layer.width / 2} ry={layer.height / 2} fill={fill} {...stroke} />;
  } else {
    shape = <path d={layer.d} fill={fill} fillRule={layer.fillRule ?? "nonzero"} {...stroke} />;
  }
  return (
    <svg width={1} height={1} style={{ overflow: "visible", position: "absolute", left: 0, top: 0 }}>
      {defs}
      {shape}
    </svg>
  );
}

function Clusters({ layer, t }: { layer: any; t: number }) {
  // One span per cluster; non-space runs sit in a nowrap word span so lines
  // break only at spaces (as in FluxFrame).
  const ca = layer.clusterAnimation;
  const c = { animations: ca.animations };
  const out: React.ReactNode[] = [];
  let word: React.ReactNode[] = [];
  const flush = () => {
    if (word.length) out.push(<span key={`w${out.length}`} style={{ whiteSpace: "nowrap" }}>{word}</span>);
    word = [];
  };
  let i = 0;
  for (const ch of layer.text as string) {
    if (ch === "\n") {
      flush();
      out.push(<br key={`br${out.length}`} />);
      continue;
    }
    const shift = i * (ca.stagger ?? 0);
    const x = prop(c, "x", t, 0, shift), y = prop(c, "y", t, 0, shift);
    const r = prop(c, "rotation", t, 0, shift), sc = prop(c, "scale", t, 1, shift);
    const span = (
      <span key={i} style={{ display: "inline-block", whiteSpace: "pre", opacity: prop(c, "opacity", t, 1, shift),
        transform: `translate(${x}px, ${y}px) rotate(${r}deg) scale(${sc})` }}>{ch}</span>
    );
    i++;
    if (ch === " ") {
      flush();
      out.push(span);
    } else {
      word.push(span);
    }
  }
  flush();
  return <>{out}</>;
}

function Layer({ layer, t, assets }: { layer: any; t: number; assets: any }) {
  const x = prop(layer, "x", t, 0), y = prop(layer, "y", t, 0);
  const r = prop(layer, "rotation", t, 0), sc = prop(layer, "scale", t, 1);
  const style: React.CSSProperties = {
    position: "absolute", left: -layer._ax, top: -layer._ay, transformOrigin: `${layer._ax}px ${layer._ay}px`,
    transform: `translate(${x}px, ${y}px) rotate(${r}deg) scale(${sc})`, opacity: prop(layer, "opacity", t, 1),
  };
  if (["rect", "ellipse", "image"].includes(layer.type)) Object.assign(style, { width: layer.width, height: layer.height });
  if (layer.type === "path") Object.assign(style, { width: 1, height: 1 });
  const effects = layer.effects ?? [];
  if (effects.length) {
    const hasTrack = (layer.animations ?? []).some((a: Track) => a.property === "effects[0].sigma");
    style.filter = filters(effects, hasTrack ? prop(layer, "effects[0].sigma", t, 0) : null);
  }
  if (layer.mask) style.clipPath = `path(${layer.mask.fillRule ?? "nonzero"}, '${layer.mask.d}')`;
  if (layer.blendMode && layer.blendMode !== "normal") style.mixBlendMode = BLEND[layer.blendMode] as any;
  if (layer.type === "group" && (layer.blendMode || effects.length || layer.mask)) style.isolation = "isolate";
  let inner: React.ReactNode = null;
  if (["rect", "ellipse", "path"].includes(layer.type)) inner = <Paint layer={layer} />;
  else if (layer.type === "image") {
    inner = <Img src={staticFile(assets[layer.asset].src)} style={{ width: "100%", height: "100%", objectFit: layer.fit ?? "contain", display: "block" }} />;
  } else if (layer.type === "text") {
    Object.assign(style, {
      fontFamily: `'FF ${layer.fontFamily}'`, fontSize: layer.fontSize, color: layer.color, whiteSpace: "pre",
      lineHeight: layer.lineHeight ? `${layer.lineHeight}px` : "normal",
    });
    if (layer.maxWidth) Object.assign(style, { width: layer.maxWidth, whiteSpace: "pre-wrap", textAlign: layer.align ?? "left" });
    if (layer.anchor === "center") (style as any).translate = "-50% -50%";
    inner = layer.clusterAnimation ? <Clusters layer={layer} t={t} /> : (layer.text as string).split("\n").flatMap((l, i) => (i ? [<br key={i} />, l] : [l]));
  }
  return (
    <div style={style}>
      {inner}
      {(layer.children ?? []).map((c: any) => <Layer key={c.id} layer={c} t={t} assets={assets} />)}
    </div>
  );
}

function useFonts(assets: Record<string, any>) {
  const [handle] = useState(() => delayRender("fonts"));
  useEffect(() => {
    const faces = Object.values(assets)
      .filter((a: any) => a.type === "font")
      .map((a: any) => new FontFace(`FF ${a.family}`, `url(${staticFile(a.src)})`));
    Promise.all(faces.map((f) => f.load()))
      .then((loaded) => { loaded.forEach((f) => document.fonts.add(f)); continueRender(handle); })
      .catch((e) => { throw e; });
  }, [assets, handle]);
}

type Overrides = { title?: string; subtitle?: string; titleColor?: string; background?: string };

// Fixture G: per-render inputProps replace the template's title/subtitle text,
// title color and background (same variables as the HyperFrames batch rows).
function applyOverrides(s: any, o: Overrides): any {
  if (!o.title && !o.subtitle && !o.titleColor && !o.background) return s;
  return {
    ...s,
    background: o.background ?? s.background,
    layers: s.layers.map((l: any) =>
      l.id === "title" ? { ...l, text: o.title ?? l.text, color: o.titleColor ?? l.color }
        : l.id === "subtitle" ? { ...l, text: o.subtitle ?? l.text } : l),
  };
}

export const Scene: React.FC<{ sceneId: string } & Overrides> = ({ sceneId, ...overrides }) => {
  const s = applyOverrides(SCENES[sceneId], overrides);
  const frame = useCurrentFrame();
  const { fps } = useVideoConfig();
  const assets = s.assets ?? {};
  useFonts(assets);
  const t = frame / fps;
  return (
    <AbsoluteFill style={{ background: s.background, overflow: "hidden" }}>
      {s.layers.map((l: any) => <Layer key={l.id} layer={l} t={t} assets={assets} />)}
    </AbsoluteFill>
  );
};
