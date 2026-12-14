// SDK tests: the shared helper contract, the canonical helper fixture, local
// checks, and acceptance of SDK output by the Rust validator.
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, mkdtempSync, writeFileSync, existsSync, rmSync, copyFileSync } from "node:fs";
import { execFileSync } from "node:child_process";
import { tmpdir } from "node:os";
import { join, dirname } from "node:path";
import { fileURLToPath } from "node:url";

import {
  Clip, HelperError, reverse, sequence, repeat, stagger, parallel, tween, track, colorTrack,
  composition, ellipse, rect, text, group, particles, toJSON, cubicBezier, CompositionError, useSymbol, cameraTrack,
  type Keyframe,
} from "../src/index.ts";

const here = dirname(fileURLToPath(import.meta.url));
const root = join(here, "..", "..", "..");
const fixtures = join(root, "packages", "schema", "fixtures");

/** Absent easing and "linear" are the same keyframe. */
const norm = (ks: Keyframe[]) => ks.map((k) => ({ time: k.time, value: k.value, easing: k.easing ?? "linear" }));

interface Case {
  name: string; op: string; error?: string;
  clip?: Keyframe[]; clips?: Keyframe[][]; tracks?: [string, Keyframe[]][];
  gap?: number; count?: number; yoyo?: boolean; max?: number; delay?: number; each?: number;
  expect?: unknown;
}

function run(c: Case): unknown {
  switch (c.op) {
    case "sequence": return norm([...sequence(c.clips!.map((k) => new Clip(k)), c.gap ?? 0).keyframes]);
    case "reverse": return norm([...reverse(new Clip(c.clip!)).keyframes]);
    case "repeat": return norm([...repeat(new Clip(c.clip!), c.count!, c.yoyo ?? false, c.max ?? 100_000).keyframes]);
    case "stagger": return stagger(new Clip(c.clip!), c.count!, c.delay ?? 0, c.each ?? 0).map(norm);
    case "parallel": return parallel(c.tracks!).map(([p, ks]) => [p, norm(ks)]);
    default: throw new Error(`unknown op ${c.op}`);
  }
}

function expected(c: Case): unknown {
  switch (c.op) {
    case "stagger": return (c.expect as Keyframe[][]).map(norm);
    case "parallel": return (c.expect as [string, Keyframe[]][]).map(([p, ks]) => [p, norm(ks)]);
    default: return norm(c.expect as Keyframe[]);
  }
}

const cases: Case[] = JSON.parse(readFileSync(join(fixtures, "helpers", "cases.json"), "utf8")).cases;

test("helper contract: every shared case (bit-exact numbers, error codes)", () => {
  assert.equal(cases.length, 22);
  for (const c of cases) {
    if (c.error) {
      assert.throws(() => run(c), (e: unknown) => e instanceof HelperError && e.code === c.error, c.name);
    } else {
      // deepStrictEqual compares numbers with Object.is: 0.8999999999999999 != 0.9.
      assert.deepStrictEqual(run(c), expected(c), c.name);
    }
  }
});

test("canonical fixture helpers-yoyo-stagger.json is SDK output", () => {
  const want = JSON.parse(readFileSync(join(fixtures, "valid", "helpers-yoyo-stagger.json"), "utf8"));
  const bounce = new Clip([{ time: 0, value: 100, easing: "easeOutCubic" }, { time: 0.3, value: 20 }]);
  const tracks = stagger(repeat(bounce, 3, true), 3, 0, 0.1);
  const colors = ["#F59E0B", "#22C55E", "#38BDF8"];
  const c = composition({
    width: 160, height: 120, fps: 30, duration: 1, background: "#101029",
    layers: tracks.map((ks, i) => ellipse(`dot${i}`, {
      width: 20, height: 20, color: colors[i], x: 20 + 45 * i, anchor: "center",
      animations: [track("y", ks)],
    })),
  });
  const got = JSON.parse(toJSON(c));
  const normLayers = (ls: any[]) => ls.map((l) => ({ ...l, animations: l.animations.map((t: any) => ({ ...t, keyframes: norm(t.keyframes) })) }));
  assert.deepStrictEqual({ ...got, layers: normLayers(got.layers) }, { ...want, layers: normLayers(want.layers) });
  // Reversed easeOutCubic is exactly cubicBezier(1/3, 0, 2/3, 0).
  assert.deepStrictEqual(got.layers[0].animations[0].keyframes[1].easing, cubicBezier(1 / 3, 0, 2 / 3, 0));
});

test("local checks reject what the validator would reject", () => {
  assert.throws(() => composition({ width: 10, height: 10, fps: 30, duration: 1,
    layers: [rect("a", { width: 1, height: 1, color: "#fff" }), group("g", [rect("a", { width: 1, height: 1, color: "#fff" })])] }),
    (e: unknown) => e instanceof CompositionError && e.path === "$.layers[1].children[0].id");
  assert.throws(() => composition({ width: 10, height: 10, fps: 30, duration: 1,
    layers: [rect("a", { width: 1, height: 1, color: "#fff", x: 3, animations: [track("x", tween(0, 1, 1))] })] }),
    (e: unknown) => e instanceof CompositionError && e.path === "$.layers[0].x");
  assert.throws(() => parallel([["x", []], ["x", []]]), (e: unknown) => e instanceof HelperError && e.code === "duplicate_property");
});

test("colorTrack checks color strings and composes into a layer", () => {
  assert.throws(() => colorTrack("color", [{ time: 0, value: "red" }]), (e: unknown) => e instanceof HelperError && e.code === "bad_color");
  const t = colorTrack("stops[1].color", [{ time: 0, value: "#22C55E" }, { time: 1, value: "#E11D4880", easing: "easeInOutCubic" }]);
  const c = composition({ width: 10, height: 10, fps: 30, duration: 1, layers: [rect("a", { width: 4, height: 4,
    fill: { type: "linear", from: [0, 0], to: [4, 0], stops: [{ offset: 0, color: "#000000" }, { offset: 1, color: "#FFFFFF" }] },
    animations: [t] })] });
  assert.deepEqual((c.layers[0] as { animations: unknown[] }).animations[0], t);
});

test("trim tracks are numeric tracks", () => {
  const c = composition({ width: 10, height: 10, fps: 30, duration: 1, layers: [rect("a", { width: 4, height: 4,
    stroke: { color: "#FFFFFF", width: 1, trimStart: 0.1 }, animations: [track("trimEnd", tween(0.2, 1, 1))] })] });
  assert.equal((c.layers[0] as { animations: Array<{ property: string }> }).animations[0].property, "trimEnd");
});

const cli = join(root, "target", process.env.FLUXFRAME_PROFILE ?? "release", "fluxframe");

test("SDK output is accepted by the Rust validator", { skip: !existsSync(cli) && `binary not built: ${cli}` }, () => {
  const dir = mkdtempSync(join(tmpdir(), "fluxframe-sdk-"));
  try {
    const intro = tween(0, 1, 0.4, "easeOutCubic");
    const c = composition({
      width: 320, height: 180, fps: 30, duration: 2, background: "#0F172A",
      assets: { inter: { type: "font", src: "Inter-Regular.ttf", family: "Inter" } },
      layers: [
        group("card", [
          rect("bg", { width: 200, height: 100, cornerRadius: 16, fill: { type: "linear", from: [0, 0], to: [200, 0],
            stops: [{ offset: 0, color: "#7C3AED" }, { offset: 1, color: "#F472B6" }] } }),
          text("title", { text: "Hello SDK", fontFamily: "Inter", fontSize: 28, color: "#FFFFFF", x: 100, y: 50, anchor: "center",
            clusterAnimation: { stagger: 0.05, animations: [track("opacity", intro)] } }),
        ], { x: 60, effects: [{ type: "shadow", dx: 0, dy: 8, sigma: 12, color: "#00000088" }],
            animations: [track("opacity", intro), track("y", sequence([tween(60, 40, 0.5, cubicBezier(0.34, 1.56, 0.64, 1))]))] }),
      ],
    });
    writeFileSync(join(dir, "comp.json"), toJSON(c));
    writeFileSync(join(dir, "Inter-Regular.ttf"), readFileSync(join(fixtures, "valid", "assets", "Inter-Regular.ttf")));
    const out = execFileSync(cli, ["validate", join(dir, "comp.json")], { encoding: "utf8" });
    assert.match(out, /^valid: 320x180 @ 30 fps/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("P2.5 builders: motion path and particles validate in Rust", { skip: !existsSync(cli) && `binary not built: ${cli}` }, () => {
  const c = composition({ width: 64, height: 64, fps: 30, duration: 1, background: "#000000", blurQuality: "fast", layers: [
    rect("a", { width: 4, height: 4, color: "#FFFFFF", motionPath: { d: "M0 0 L60 60", autoOrient: true },
      animations: [track("motionProgress", tween(0, 1, 1))] }),
    particles("p", { particles: { count: 50, seed: 1, lifetime: [0.2, 0.5], colors: ["#FF0000"] } }),
  ] });
  const dir = mkdtempSync(join(tmpdir(), "ff-sdk-p25-"));
  try {
    const file = join(dir, "c.json");
    writeFileSync(file, toJSON(c));
    execFileSync(cli, ["validate", file]);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("rich text runs validate in Rust", { skip: !existsSync(cli) && `binary not built: ${cli}` }, () => {
  const dir = mkdtempSync(join(tmpdir(), "ff-sdk-runs-"));
  try {
    const font = join(dirname(fileURLToPath(import.meta.url)), "../../schema/fixtures/valid/assets/Inter-Regular.ttf");
    writeFileSync(join(dir, "Inter.ttf"), readFileSync(font));
    const c = composition({ width: 64, height: 64, fps: 30, duration: 1, background: "#000000",
      assets: { inter: { type: "font", src: "Inter.ttf", family: "Inter" } },
      layers: [
        text("k", { fontFamily: "Inter", fontSize: 12, color: "#FFFFFF", letterSpacing: 1,
          runs: [{ text: "a " }, { text: "b", fontStyle: "italic", color: "#FFB547" }],
          animations: [track("runs[1].opacity", tween(0, 1, 1)),
            colorTrack("runs[0].color", [{ time: 0, value: "#FFFFFF" }, { time: 1, value: "#000000" }])] }),
        text("s", { text: "slant", fontFamily: "Inter", fontSize: 12, color: "#FFFFFF", fontStyle: "italic" }),
      ] });
    const file = join(dir, "c.json");
    writeFileSync(file, toJSON(c));
    execFileSync(cli, ["validate", file]);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("symbols, patterns, rotationY and transparent background validate in Rust", { skip: !existsSync(cli) && `binary not built: ${cli}` }, () => {
  const dir = mkdtempSync(join(tmpdir(), "ff-sdk-c-"));
  try {
    writeFileSync(join(dir, "t.svg"), '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 4 4"><rect width="2" height="2" fill="#FFFFFF"/></svg>');
    const c = composition({ width: 64, height: 64, fps: 30, duration: 1, background: "transparent",
      assets: { t: { type: "svg", src: "t.svg" } },
      symbols: { fig: group("g", [rect("body", { width: 8, height: 8, color: "#FFFFFF" })]) },
      layers: [
        useSymbol("a", "fig", { x: 10, rotationY: 30, perspective: 400, overrides: { body: { color: "#FF0000" } } }),
        useSymbol("b", "fig", { x: 30, start: 0.5, animations: [track("rotationY", tween(0, 180, 0.5))] }),
        rect("p", { width: 20, height: 20, fill: { type: "pattern", tile: "t", size: [4, 4] },
          animations: [track("patternX", tween(0, 4, 1))] }),
      ] });
    const file = join(dir, "c.json");
    writeFileSync(file, toJSON(c));
    execFileSync(cli, ["validate", file]);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("loudness validates in Rust and requires audio", { skip: !existsSync(cli) && `binary not built: ${cli}` }, () => {
  const dir = mkdtempSync(join(tmpdir(), "ff-sdk-l-"));
  try {
    copyFileSync(join(fixtures, "valid", "assets", "tone.wav"), join(dir, "tone.wav"));
    const base = { width: 64, height: 64, fps: 30, duration: 1, background: "#000000", layers: [] };
    const ok = composition({ ...base, assets: { tone: { type: "audio", src: "tone.wav" } },
      audio: [{ asset: "tone" }], loudness: { target: -14, truePeak: -1.5 } });
    writeFileSync(join(dir, "ok.json"), toJSON(ok));
    execFileSync(cli, ["validate", join(dir, "ok.json")]);
    writeFileSync(join(dir, "bad.json"), toJSON(composition({ ...base, loudness: { target: -14 } })));
    assert.throws(() => execFileSync(cli, ["validate", join(dir, "bad.json")], { stdio: "pipe" }), /loudness/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("3D layers and camera validate in Rust", { skip: !existsSync(cli) && `binary not built: ${cli}` }, () => {
  const dir = mkdtempSync(join(tmpdir(), "ff-sdk-3d-"));
  try {
    const face = (id: string, color: string, p: object) => rect(id, { width: 40, height: 40, anchor: "center", color, ...p });
    const c = composition({ width: 160, height: 120, fps: 30, duration: 1, background: "#000000",
      camera: { y: 30, targetX: 80, targetY: 60, animations: [cameraTrack("x", tween(40, 120, 1)), cameraTrack("fov", tween(50, 40, 1))] },
      layers: [
        rect("floor", { threeD: true, anchor: "center", x: 80, y: 90, rotationX: 90, width: 400, height: 400, color: "#334155" }),
        { ...group("cube", [face("front", "#F97316", { z: -20 }), face("back", "#FACC15", { z: 20, rotationY: 180 })]),
          threeD: true, preserve3d: true, x: 80, y: 60, animations: [track("rotationY", tween(0, 90, 1))] },
        rect("card", { threeD: true, width: 20, height: 30, color: "#E11D48", backfaceVisible: false,
          animations: [track("z", tween(40, 0, 1))] }),
      ] });
    const file = join(dir, "c.json");
    writeFileSync(file, toJSON(c));
    execFileSync(cli, ["validate", file]);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("meshes and lights validate in Rust", { skip: !existsSync(cli) && `binary not built: ${cli}` }, () => {
  const dir = mkdtempSync(join(tmpdir(), "ff-sdk-mesh-"));
  try {
    const c = composition({ width: 160, height: 120, fps: 30, duration: 1, background: "#000000",
      lights: [{ type: "ambient", intensity: 0.3 }, { type: "directional", direction: [0.4, 1, 0.5], castShadow: true }],
      layers: [
        { id: "floor", type: "mesh", x: 80, y: 100, rotationX: 90, shape: { type: "plane", width: 400, height: 400 } },
        { id: "box", type: "mesh", x: 80, y: 80, shape: { type: "box", width: 30, height: 30, depth: 30 },
          material: { roughness: 0.3, faceColors: ["#F97316", "#FACC15", "#38BDF8", "#A855F7", "#4ADE80", "#F43F5E"] },
          animations: [track("rotationY", tween(0, 90, 1))] },
        { id: "ring", type: "mesh", x: 80, y: 30, shape: { type: "extrude", d: "M0 0 H40 V20 H0 Z M10 5 H30 V15 H10 Z", fillRule: "evenodd", depth: 6 } },
      ] });
    const file = join(dir, "c.json");
    writeFileSync(file, toJSON(c));
    execFileSync(cli, ["validate", file]);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});
