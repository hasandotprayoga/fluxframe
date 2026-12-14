#!/usr/bin/env python3
"""Generate the P2 showcase: a 16 s, 1920x1080 @ 60 fps film that uses every
P2 feature together (trim paths, path following, motion blur, color and
gradient animation, video layers, seeded particles).

Writes:
  examples/p2-insert.json             4 s 640x360 clip shown inside the film
  examples/p2-showcase.json           the film
  examples/assets/audio/p2-score.wav  synthesized score (deterministic)

Render (the film's video layer needs the insert first):
  fluxframe render examples/p2-insert.json -o examples/assets/video/p2-insert.mp4
  fluxframe render examples/p2-showcase.json -o out/p2/fluxframe-p2-showcase.mp4

Sections:
  0.0- 4.2  a line draws itself; a comet rides the pen tip; sparks at the end
  4.2- 8.2  gradient sky shifts from dusk to night; progress rings fill
  8.2-12.0  video cards fly in with motion blur
 12.0-16.0  fireworks and confetti, title, fade out
"""
import io
import json
import math
import pathlib
import struct
import sys
import wave

HERE = pathlib.Path(sys.argv[0]).resolve().parent
W, H, FPS, D = 1920, 1080, 60, 16
CX, CY = W / 2, H / 2
BG = "#05060A"
WHITE, GRAY = "#F8FAFC", "#94A3B8"
VIOLET, CYAN, MAGENTA, GOLD, CORAL = "#7C5CFF", "#22D3EE", "#F472B6", "#FBBF24", "#FB7185"


def bez(x1, y1, x2, y2):
    return {"type": "cubicBezier", "x1": x1, "y1": y1, "x2": x2, "y2": y2}


EXPO_OUT = bez(0.16, 1, 0.3, 1)
EXPO_IN = bez(0.7, 0, 0.84, 0)
EXPO_INOUT = bez(0.87, 0, 0.13, 1)
SINE = "easeInOutCubic"
BACK_OUT = bez(0.34, 1.56, 0.64, 1)


def K(t, v, e=None):
    k = {"time": round(t, 4), "value": round(v, 4) if isinstance(v, (int, float)) else v}
    if e is not None:
        k["easing"] = e
    return k


def tr(prop, *kfs):
    return {"property": prop, "keyframes": list(kfs)}


def fade(t0, t1, t2=None, t3=None, ein=EXPO_OUT, eout=EXPO_IN):
    kfs = [K(t0, 0, ein), K(t1, 1)]
    if t2 is not None:
        kfs += [K(t2, 1, eout), K(t3, 0)]
    return tr("opacity", *kfs)


def text(id_, s, x, y, size, *, bold=False, color=WHITE, **kw):
    t = {"id": id_, "type": "text", "text": s, "fontFamily": "Inter Bold" if bold else "Inter",
         "fontSize": size, "color": color, "x": x, "y": y, "anchor": "center"}
    t.update(kw)
    return t


def caption(id_, s, t0, t1, color=GRAY):
    return text(id_, s, CX, 1000, 30, color=color, start=t0 - 0.1, end=t1 + 0.1,
                animations=[fade(t0, t0 + 0.6, t1 - 0.5, t1)])


def drop_static(layer):
    """A property is static or animated, never both: drop static values that
    a track overrides (color stays: it declares the paint)."""
    for t in layer.get("animations", []):
        p = t["property"]
        if p in ("color", "strokeColor") or p.startswith("stops["):
            continue
        if p in ("trimStart", "trimEnd", "trimOffset"):
            layer.get("stroke", {}).pop(p, None)
        elif p == "motionProgress":
            layer.get("motionPath", {}).pop("progress", None)
        else:
            layer.pop(p, None)
    for c in layer.get("children", []):
        drop_static(c)


# --- 1. Draw ---------------------------------------------------------------------
# One flowing stroke across the frame (absolute coordinates).
CURVE = ("M260 640 C460 300 700 300 820 540 C940 780 1180 780 1300 540 "
         "C1400 340 1560 330 1660 470")
END = (1660, 470)
DRAW0, DRAW1 = 0.35, 2.45


def scene_draw():
    t_out = 4.2
    stroke_colors = tr("strokeColor", K(0, CYAN, SINE), K(1.6, VIOLET, SINE), K(3.2, MAGENTA))
    trim_in = tr("trimEnd", K(DRAW0, 0, EXPO_INOUT), K(DRAW1, 1))
    trim_out = tr("trimStart", K(3.45, 0, EXPO_IN), K(4.05, 1))
    line = {"id": "draw-line", "type": "path", "d": CURVE, "start": 0, "end": t_out,
            "stroke": {"color": CYAN, "width": 7, "cap": "round", "join": "round"},
            "animations": [stroke_colors, trim_in, trim_out]}
    glow = {"id": "draw-glow", "type": "path", "d": CURVE, "start": 0, "end": t_out, "opacity": 0.85,
            "stroke": {"color": CYAN, "width": 22, "cap": "round", "join": "round"},
            "effects": [{"type": "blur", "sigma": 14}],
            "animations": [stroke_colors, trim_in, trim_out]}
    comet = {"id": "comet", "type": "group", "start": DRAW0, "end": DRAW1 + 0.25,
             "motionPath": {"d": CURVE, "autoOrient": True},
             "motionBlur": {"samples": 12, "shutter": 1},
             "animations": [tr("motionProgress", K(DRAW0, 0, EXPO_INOUT), K(DRAW1, 1)),
                            tr("opacity", K(DRAW1, 1, EXPO_IN), K(DRAW1 + 0.25, 0))],
             "children": [
                 {"id": "comet-halo", "type": "ellipse", "width": 90, "height": 34, "anchor": "center",
                  "color": "#FFFFFF", "opacity": 0.55, "effects": [{"type": "blur", "sigma": 12}]},
                 {"id": "comet-core", "type": "ellipse", "width": 34, "height": 12, "anchor": "center", "color": WHITE},
             ]}
    sparks = {"id": "sparks", "type": "particles", "x": END[0], "y": END[1], "start": DRAW1, "end": t_out,
              "motionBlur": {"samples": 6, "shutter": 0.75},
              "particles": {"count": 160, "seed": 11, "emitStart": DRAW1, "emitDuration": 0.12,
                            "lifetime": [0.6, 1.3], "speed": [180, 620], "direction": [0, 360],
                            "gravity": [0, 260], "size": [3, 8], "colors": [WHITE, CYAN, MAGENTA, VIOLET],
                            "fadeOut": 0.6}}
    flash = {"id": "end-flash", "type": "ellipse", "x": END[0], "y": END[1], "width": 220, "height": 220,
             "anchor": "center", "color": "#FFFFFF", "start": DRAW1, "end": DRAW1 + 0.6,
             "effects": [{"type": "blur", "sigma": 40}],
             "animations": [tr("opacity", K(DRAW1, 0.9, EXPO_OUT), K(DRAW1 + 0.6, 0)),
                            tr("scale", K(DRAW1, 0.2, EXPO_OUT), K(DRAW1 + 0.6, 1.4))]}
    return [glow, line, comet, flash, sparks, caption("cap-draw", "Trim paths  ·  Path following  ·  Particles", 0.8, 4.0)]


# --- 2. Color --------------------------------------------------------------------
def scene_color():
    t0, t1 = 4.2, 8.2
    sky = {"id": "sky", "type": "rect", "width": W, "height": H, "start": t0, "end": t1,
           "fill": {"type": "linear", "from": [0, 0], "to": [0, H],
                    "stops": [{"offset": 0, "color": "#1E1B4B"}, {"offset": 0.55, "color": "#DB2777"},
                              {"offset": 1, "color": "#F59E0B"}]},
           "animations": [
               fade(t0, t0 + 0.6, t1 - 0.4, t1),
               tr("stops[0].color", K(t0, "#3B0764", SINE), K(t1, "#020617")),
               tr("stops[1].color", K(t0, "#DB2777", SINE), K(t1, "#1E3A8A")),
               tr("stops[2].color", K(t0, "#F59E0B", SINE), K(t1, "#0F766E")),
           ]}
    sun = {"id": "sun", "type": "ellipse", "x": CX, "y": 760, "width": 420, "height": 420, "anchor": "center",
           "color": "#FDE68A", "start": t0, "end": t1, "effects": [{"type": "blur", "sigma": 30}],
           "animations": [fade(t0, t0 + 0.8, t1 - 0.5, t1), tr("y", K(t0, 900, SINE), K(t1, 1250)),
                          tr("color", K(t0, "#FDE68A", SINE), K(t1, "#93C5FD80"))]}
    title = text("color-title", "COLOR", CX, 400, 210, bold=True, start=t0, end=t1,
                 animations=[fade(t0 + 0.2, t0 + 0.9, t1 - 0.5, t1),
                             tr("color", K(t0, "#FFF7ED", SINE), K(t0 + 2, GOLD, SINE), K(t1, "#A5F3FC"))])
    rings = []
    for i, (target, c0, c1) in enumerate(((0.35, CORAL, GOLD), (0.7, GOLD, CYAN), (1.0, CYAN, VIOLET))):
        x = CX + (i - 1) * 260
        ring_t = t0 + 0.6 + 0.25 * i
        base = {"type": "ellipse", "x": x, "y": 640, "width": 150, "height": 150, "anchor": "center",
                "start": t0, "end": t1, "color": None}
        rings.append(dict(base, id=f"ring-track-{i}", stroke={"color": "#FFFFFF33", "width": 10},
                          animations=[fade(t0 + 0.3, t0 + 0.9, t1 - 0.5, t1)]))
        rings.append(dict(base, id=f"ring-{i}", stroke={"color": c0, "width": 10, "cap": "round"},
                          animations=[fade(t0 + 0.3, t0 + 0.9, t1 - 0.5, t1),
                                      tr("trimEnd", K(ring_t, 0, EXPO_OUT), K(ring_t + 1.8, target)),
                                      tr("strokeColor", K(ring_t, c0, SINE), K(ring_t + 1.8, c1))]))
        rings.append(text(f"ring-label-{i}", f"{round(target * 100)}%", x, 640, 34, bold=True, start=t0, end=t1,
                          animations=[fade(ring_t + 0.8, ring_t + 1.4, t1 - 0.5, t1)]))
    for r in rings:
        if r.get("color", 1) is None:
            r.pop("color")
    return [sky, sun, title, *rings, caption("cap-color", "Color and gradient animation", 4.6, 8.0, color=WHITE)]


# --- 3. Motion blur + video ----------------------------------------------------------
def card(id_, x, y, w, h, t_in, t_out, child, *, from_x, to_x, tilt):
    return {"id": id_, "type": "group", "start": t_in, "end": t_out + 0.6,
            "motionBlur": {"samples": 16, "shutter": 1},
            "animations": [tr("x", K(t_in, from_x, EXPO_OUT), K(t_in + 0.9, x), K(t_out, x, EXPO_IN),
                              K(t_out + 0.6, to_x)),
                           tr("rotation", K(t_in, tilt, EXPO_OUT), K(t_in + 0.9, 0), K(t_out, 0, EXPO_IN),
                              K(t_out + 0.6, -tilt))],
            "y": y,
            "children": [
                {"id": f"{id_}-shadow", "type": "rect", "x": 0, "y": 24, "width": w, "height": h, "cornerRadius": 28,
                 "color": "#00000099", "effects": [{"type": "blur", "sigma": 30}]},
                {"id": f"{id_}-clip", "type": "group", "clipPath": {"d": rrect(w, h, 28)}, "children": [child]},
                {"id": f"{id_}-edge", "type": "rect", "width": w, "height": h, "cornerRadius": 28,
                 "stroke": {"color": "#FFFFFF40", "width": 2}},
            ]}


def rrect(w, h, r):
    return (f"M{r} 0 H{w - r} Q{w} 0 {w} {r} V{h - r} Q{w} {h} {w - r} {h} H{r} Q0 {h} 0 {h - r} "
            f"V{r} Q0 0 {r} 0 Z")


def scene_video():
    t0, t1 = 8.2, 12.0
    vw, vh = 960, 540
    main = card("card-video", CX - vw / 2, 200, vw, vh, t0, t1 - 0.7,
                {"id": "insert", "type": "video", "asset": "insert", "width": vw, "height": vh,
                 "fit": "cover", "start": t0},
                from_x=-1400, to_x=2400, tilt=-8)
    side = []
    for i, (y, col, delay) in enumerate(((150, VIOLET, 0.25), (690, CYAN, 0.4))):
        x = 120 if i == 0 else W - 120 - 360
        side.append(card(f"card-{i}", x, y, 360, 220, t0 + delay, t1 - 0.9 + 0.1 * i,
                         {"id": f"card-{i}-fill", "type": "rect", "width": 360, "height": 220,
                          "fill": {"type": "linear", "from": [0, 0], "to": [360, 220],
                                   "stops": [{"offset": 0, "color": col}, {"offset": 1, "color": "#0F172A"}]}},
                         from_x=(-900 if i == 0 else 2600), to_x=(2600 if i == 0 else -900), tilt=10 - 20 * i))
    return [*side, main, caption("cap-video", "Video layers  ·  Motion blur", 8.6, 11.9)]


# --- 4. Fireworks ----------------------------------------------------------------
def scene_finale():
    t0 = 12.0
    out = []
    bursts = [(560, 330, 12.15, [CORAL, GOLD, WHITE]), (1360, 280, 12.55, [CYAN, VIOLET, WHITE]),
              (960, 420, 12.95, [MAGENTA, GOLD, CYAN])]
    for i, (x, y, t, cols) in enumerate(bursts):
        out.append({"id": f"rocket-{i}", "type": "ellipse", "width": 8, "height": 26, "anchor": "center",
                    "color": WHITE, "start": t - 0.5, "end": t, "motionBlur": {"samples": 8, "shutter": 1},
                    "motionPath": {"d": f"M{x - 40} 1120 Q{x - 10} {y + 300} {x} {y}", "autoOrient": True},
                    "rotation": 90,
                    "animations": [tr("motionProgress", K(t - 0.5, 0, EXPO_OUT), K(t, 1))]})
        out.append({"id": f"burst-{i}", "type": "particles", "x": x, "y": y, "start": t, "end": D,
                    "motionBlur": {"samples": 6, "shutter": 0.75},
                    "particles": {"count": 420, "seed": 100 + i, "emitStart": t, "emitDuration": 0.06,
                                  "lifetime": [1.2, 2.2], "speed": [120, 520], "direction": [0, 360],
                                  "gravity": [0, 150], "size": [3, 7], "colors": cols, "fadeOut": 0.7}})
    out.append({"id": "confetti", "type": "particles", "start": t0 + 1.0, "end": D,
                "particles": {"count": 700, "seed": 5, "emitStart": t0 + 1.0, "emitDuration": 2.8,
                              "emitter": {"x": -100, "y": -40, "width": W + 200},
                              "lifetime": [2.5, 3.5], "speed": [80, 260], "direction": [70, 110],
                              "gravity": [0, 90], "size": [8, 16], "spin": [-540, 540], "shape": "square",
                              "colors": [CORAL, GOLD, CYAN, VIOLET, WHITE], "fadeOut": 0.3}})
    out.append(text("final-title", "FluxFrame", CX, 560, 170, bold=True, start=13.2, end=D,
                    animations=[fade(13.3, 14.0), tr("scale", K(13.3, 0.85, BACK_OUT), K(14.1, 1)),
                                tr("color", K(13.3, GOLD, SINE), K(14.6, WHITE))]))
    out.append(text("final-sub", "P2 motion — rendered without a browser", CX, 700, 40, color=GRAY,
                    start=13.6, end=D, animations=[fade(13.8, 14.5)]))
    underline = {"id": "final-line", "type": "path", "d": f"M{CX - 330} 642 H{CX + 330}", "start": 13.6, "end": D,
                 "stroke": {"color": GOLD, "width": 4, "cap": "round"},
                 "animations": [tr("trimStart", K(13.7, 0.5, EXPO_OUT), K(14.5, 0)),
                                tr("trimEnd", K(13.7, 0.5, EXPO_OUT), K(14.5, 1))]}
    out.append(underline)
    return out


layers = [
    {"id": "bg", "type": "rect", "width": W, "height": H, "color": BG},
    *scene_color(),
    *scene_draw(),
    *scene_video(),
    *scene_finale(),
    {"id": "fade-out", "type": "rect", "width": W, "height": H, "color": "#000000", "start": 15.2,
     "animations": [tr("opacity", K(15.3, 0, EXPO_IN), K(16, 1))]},
]
for layer in layers:
    drop_static(layer)


# --- Insert clip (rendered to video, then used as a video layer) -------------------
def insert():
    iw, ih, idur = 640, 360, 4
    bars = []
    for i in range(12):
        x = 60 + i * 44
        period = 0.5 + 0.07 * (i % 5)
        kfs = []
        t, k = 0.0, 0
        while t <= idur + 1e-9:
            h = 40 + 180 * abs(math.sin(1.3 * i + k * 1.7))
            kfs.append(K(t, h, SINE))
            t += period
            k += 1
        # 1 px tall bar scaled up; rotated 180° about its top-left so it grows upwards.
        bars.append({"id": f"bar-{i}", "type": "rect", "x": x + 28, "y": 300, "width": 28, "height": 1,
                     "rotation": 180, "color": CYAN,
                     "animations": [tr("scaleY", *kfs),
                                    tr("color", K(0, CYAN, SINE), K(2, MAGENTA, SINE), K(4, GOLD))]})
    return {
        "version": 1, "width": iw, "height": ih, "fps": 30, "duration": idur, "background": "#0B1020",
        "assets": {"inter-bold": {"type": "font", "src": "assets/fonts/Inter-Bold.ttf", "family": "Inter Bold"}},
        "layers": [
            {"id": "glow", "type": "ellipse", "x": 320, "y": 260, "width": 600, "height": 200, "anchor": "center",
             "color": "#7C5CFF55", "effects": [{"type": "blur", "sigma": 40}]},
            *bars,
            {"id": "label", "type": "text", "text": "VIDEO LAYER", "fontFamily": "Inter Bold", "fontSize": 40,
             "color": WHITE, "x": 320, "y": 50, "anchor": "center"},
            {"id": "rec", "type": "ellipse", "x": 40, "y": 40, "width": 18, "height": 18, "anchor": "center",
             "color": "#EF4444", "animations": [tr("opacity", *[K(0.5 * j, j % 2, "linear") for j in range(9)])]},
        ],
    }


# --- Score: pad + whooshes + booms on the section hits ------------------------------
RATE = 48000
HITS = [2.45, 4.2, 8.2, 12.15, 12.55, 12.95]


def score():
    n = D * RATE
    L, R = [0.0] * n, [0.0] * n
    seed = 2024

    def noise():
        nonlocal seed
        seed = (1103515245 * seed + 12345) & 0x7FFFFFFF
        return seed / 0x3FFFFFFF - 1.0

    chords = [(0, (110.0, 164.8, 220.0, 277.2)), (4.2, (98.0, 146.8, 196.0, 246.9)),
              (8.2, (87.3, 130.8, 174.6, 220.0)), (12.0, (110.0, 164.8, 220.0, 329.6))]
    for ci, (t0, freqs) in enumerate(chords):
        t1 = chords[ci + 1][0] if ci + 1 < len(chords) else D
        for i in range(int(max(0, t0 - 0.4) * RATE), int(min(D, t1 + 0.4) * RATE)):
            t = i / RATE
            env = min(1.0, (t - t0 + 0.4) / 0.8, (t1 + 0.4 - t) / 0.8, t / 1.5, (D - t) / 1.2)
            if env <= 0:
                continue
            l = sum(math.sin(2 * math.pi * f * 0.998 * t + k) / (1 + k) for k, f in enumerate(freqs))
            r = sum(math.sin(2 * math.pi * f * 1.002 * t + 2 * k) / (1 + k) for k, f in enumerate(freqs))
            L[i] += 0.05 * env * l
            R[i] += 0.05 * env * r
    for h in HITS:
        a = int(h * RATE)
        ph = 0.0
        for i in range(a, min(n, a + int(1.4 * RATE))):
            t = (i - a) / RATE
            ph += 2 * math.pi * (36 + 50 * math.exp(-t * 7)) / RATE
            v = 0.7 * math.exp(-t * 3) * math.sin(ph) + 0.2 * math.exp(-t * 25) * noise()
            L[i] += v
            R[i] += v
    # whooshes: band-limited noise swells before the hits and under the cards
    for c, length, pan in ((2.45, 1.8, -0.6), (8.6, 0.7, -0.8), (8.9, 0.6, 0.8), (11.3, 0.7, 0.8)):
        a, b = int((c - length) * RATE), int(c * RATE)
        y = 0.0
        for i in range(max(0, a), min(n, b)):
            u = (i - a) / (b - a)
            y += (0.02 + 0.3 * u * u) * (noise() - y)
            v = 0.45 * math.sin(math.pi * u) ** 2 * y
            L[i] += v * (1 - pan) * 0.7
            R[i] += v * (1 + pan) * 0.7
    peak = max(max(abs(v) for v in L), max(abs(v) for v in R)) or 1.0
    g = 0.89 / peak
    buf = io.BytesIO()
    with wave.open(buf, "wb") as w:
        w.setnchannels(2)
        w.setsampwidth(2)
        w.setframerate(RATE)
        w.writeframes(b"".join(struct.pack("<hh", round(l * g * 32767), round(r * g * 32767)) for l, r in zip(L, R)))
    return buf.getvalue()


comp = {
    "version": 1, "width": W, "height": H, "fps": FPS, "duration": D, "background": BG,
    "assets": {
        "inter": {"type": "font", "src": "assets/fonts/Inter-Regular.ttf", "family": "Inter"},
        "inter-bold": {"type": "font", "src": "assets/fonts/Inter-Bold.ttf", "family": "Inter Bold"},
        "insert": {"type": "video", "src": "assets/video/p2-insert.mp4"},
        "score": {"type": "audio", "src": "assets/audio/p2-score.wav"},
    },
    "layers": layers,
    "audio": [{"asset": "score"}],
}
ins = insert()
for layer in ins["layers"]:
    drop_static(layer)
(HERE / "assets" / "video").mkdir(parents=True, exist_ok=True)
(HERE / "assets" / "audio" / "p2-score.wav").write_bytes(score())
(HERE / "p2-insert.json").write_text(json.dumps(ins, indent=1, ensure_ascii=False) + "\n")
(HERE / "p2-showcase.json").write_text(json.dumps(comp, indent=1, ensure_ascii=False) + "\n")
print("examples/p2-insert.json, examples/p2-showcase.json, examples/assets/audio/p2-score.wav")
