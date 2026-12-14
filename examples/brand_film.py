#!/usr/bin/env python3
"""Generate a 20 s, 1920x1080 @ 60 fps brand film for FluxFrame:
examples/brand-film.json, a film-grain tile examples/assets/images/grain.png
and a synthesized score examples/assets/audio/brand-film-score.wav
(all deterministic, no third-party assets).

Run:    python3 -I examples/brand_film.py
Render: fluxframe render examples/brand-film.json -o out/brand/fluxframe-brand-film.mp4

Sections (120 BPM; visual hits land on the score's impacts and beats):
  0.0- 2.9  light line, panels open onto an aurora      (impact 2.3)
  2.9- 8.0  "MOTION" rises from behind a mask line
  8.2-13.2  radial burst pulsing on every beat          (impact 8.2)
 13.3-16.9  three glass cards: Vector / Type / Sound    (impact 13.3)
 17.0-20.0  logo lockup, tagline, fade out              (impact 17.0)
"""
import io
import json
import math
import pathlib
import random
import struct
import sys
import wave
import zlib

HERE = pathlib.Path(sys.argv[0]).resolve().parent
W, H, FPS, D = 1920, 1080, 60, 20
CX, CY = W / 2, H / 2
BG = "#05060A"
WHITE, LILAC, GRAY = "#F8FAFC", "#A5B4FC", "#64748B"
VIOLET, CYAN, MAGENTA, BLUE = "#7C5CFF", "#22D3EE", "#F472B6", "#3B82F6"


def bez(x1, y1, x2, y2):
    return {"type": "cubicBezier", "x1": x1, "y1": y1, "x2": x2, "y2": y2}


EXPO_OUT = bez(0.16, 1, 0.3, 1)
EXPO_IN = bez(0.7, 0, 0.84, 0)
EXPO_INOUT = bez(0.87, 0, 0.13, 1)
SINE = "easeInOutCubic"
BACK_OUT = bez(0.34, 1.56, 0.64, 1)
SPRING = {"type": "spring", "mass": 1, "stiffness": 220, "damping": 16}


def K(t, v, e=None):
    k = {"time": round(t, 4), "value": round(v, 4)}
    if e is not None:
        k["easing"] = e
    return k


def tr(prop, *kfs):
    return {"property": prop, "keyframes": list(kfs)}


def rect_path(x0, y0, x1, y1):
    return f"M{x0} {y0} H{x1} V{y1} H{x0} Z"


def radial(size_w, size_h, cx, cy, r, stops):
    return {"type": "radial", "center": [cx, cy], "radius": r,
            "stops": [{"offset": o, "color": c} for o, c in stops]}


def linear(x0, y0, x1, y1, stops):
    return {"type": "linear", "from": [x0, y0], "to": [x1, y1],
            "stops": [{"offset": o, "color": c} for o, c in stops]}


def text(id_, s, x, y, size, *, bold=False, color=WHITE, anchor="center", **kw):
    t = {"id": id_, "type": "text", "text": s, "fontFamily": "Inter Bold" if bold else "Inter",
         "fontSize": size, "color": color, "x": x, "y": y, "anchor": anchor}
    t.update(kw)
    return t


def fade(t0, t1, t2=None, t3=None, peak=1.0, ein=EXPO_OUT, eout=EXPO_IN):
    kfs = [K(t0, 0, ein), K(t1, peak)]
    if t2 is not None:
        kfs += [K(t2, peak, eout), K(t3, 0)]
    return tr("opacity", *kfs)


def masked_title(id_, s, x, y, size, t_in, t_out, *, stagger, color=WHITE, glow=None):
    """Letters rise from behind an invisible line (static clip) and leave
    upwards through it."""
    rise = size * 1.15
    clusters = {"stagger": stagger, "animations": [
        tr("y", K(t_in, rise, EXPO_OUT), K(t_in + 1.1, 0), K(t_out, 0, EXPO_IN), K(t_out + 0.7, -rise)),
    ]}
    half = size * 0.62
    children = []
    if glow:
        children.append(text(f"{id_}-glow", s, 0, 0, size, bold=True, color=glow, clusterAnimation=clusters,
                             effects=[{"type": "blur", "sigma": size * 0.16}], opacity=0.7))
    children.append(text(f"{id_}-text", s, 0, 0, size, bold=True, color=color, clusterAnimation=clusters))
    return {"id": id_, "type": "group", "x": x, "y": y, "start": t_in, "end": t_out + 0.8,
            "clipPath": {"d": rect_path(-W, -half - size * 0.25, W, half)}, "children": children}


# --- Background ---------------------------------------------------------------
def orbs():
    spec = [  # colour, start (x, y), end (x, y), size, peak opacity
        (VIOLET, (520, 300), (760, 420), 1400, 1.0),
        (CYAN, (1480, 800), (1240, 660), 1200, 0.8),
        (MAGENTA, (1540, 220), (1380, 360), 1000, 0.55),
        (BLUE, (360, 880), (560, 760), 1100, 0.7),
    ]
    out = []
    for i, (col, (x0, y0), (x1, y1), size, peak) in enumerate(spec):
        r = size / 2
        out.append({"id": f"orb{i}", "type": "ellipse", "width": size, "height": size, "anchor": "center",
                    "blendMode": "screen",
                    "fill": radial(size, size, r, r, r, [(0, col + "8C"), (0.45, col + "30"), (1, col + "00")]),
                    "animations": [
                        tr("x", K(0, x0, SINE), K(10, x1, SINE), K(20, x0)),
                        tr("y", K(0, y0, SINE), K(10 + i, y1, SINE), K(20, y0)),
                        tr("opacity", K(1.9, 0, EXPO_OUT), K(3.4, peak), K(8.0, peak, SINE), K(9.0, min(1, peak * 1.25), SINE),
                           K(13.0, min(1, peak * 1.25), SINE), K(14.0, peak), K(19.0, peak, EXPO_IN), K(20, 0)),
                    ]})
    return out


def vignette():
    return {"id": "vignette", "type": "rect", "width": W, "height": H,
            "fill": radial(W, H, CX, CY, 1250, [(0, "#00000000"), (0.45, "#00000000"), (1, "#000000C8")])}


def grain_layer():
    """Grain tile (1024x640) drawn at ~2.1x and moved to a new random offset
    every second frame (30 Hz grain at 60 fps)."""
    rnd = random.Random(11)
    xs, ys = [], []
    for f in range(D * FPS):
        if f % 2 == 0:
            gx, gy = rnd.uniform(-190, 0), rnd.uniform(-250, 0)
        xs.append({"time": f / FPS, "value": round(gx, 1)})
        ys.append({"time": f / FPS, "value": round(gy, 1)})
    return {"id": "grain", "type": "image", "asset": "grain", "width": 2150, "height": 1344, "fit": "stretch",
            "animations": [tr("x", *xs), tr("y", *ys)]}


# --- Scene 1: light line and opening panels -------------------------------------
def opening():
    line = {"id": "line", "type": "rect", "x": CX, "y": CY, "width": 1700, "height": 2, "anchor": "center",
            "color": "#E0E7FF", "start": 0, "end": 3.0,
            "animations": [tr("scaleX", K(0.25, 0, EXPO_OUT), K(1.5, 1)),
                           tr("opacity", K(0.25, 0), K(0.5, 1), K(2.0, 1, EXPO_IN), K(2.7, 0))]}
    # A circle squashed vertically, so the radial falloff reaches zero at the edge.
    glow = {"id": "line-glow", "type": "ellipse", "x": CX, "y": CY, "width": 1900, "height": 1900, "anchor": "center",
            "blendMode": "screen", "start": 0, "end": 3.0,
            "fill": radial(1900, 1900, 950, 950, 950, [(0, VIOLET + "B0"), (0.3, VIOLET + "38"), (1, VIOLET + "00")]),
            "animations": [tr("scaleX", K(0.25, 0, EXPO_OUT), K(1.5, 1)), tr("scaleY", K(1.4, 0.06, EXPO_OUT), K(2.3, 0.3)),
                           tr("opacity", K(0.25, 0), K(0.8, 1), K(2.2, 1, EXPO_IN), K(2.9, 0))]}
    top = {"id": "panel-top", "type": "rect", "x": 0, "width": W, "height": CY + 2, "color": BG, "start": 0, "end": 3.0,
           "animations": [tr("y", K(1.75, 0, EXPO_INOUT), K(2.75, -CY - 10))]}
    bottom = {"id": "panel-bottom", "type": "rect", "x": 0, "width": W, "height": CY + 2, "color": BG, "start": 0,
              "end": 3.0, "animations": [tr("y", K(1.75, CY - 2, EXPO_INOUT), K(2.75, H + 10))]}
    return [top, bottom, glow, line]


# --- Editorial chrome (corners, labels) -------------------------------------------
def chrome():
    m, L = 64, 44
    st = {"color": "#FFFFFF59", "width": 2, "cap": "square"}
    corners = [f"M{m} {m + L} V{m} H{m + L}", f"M{W - m - L} {m} H{W - m} V{m + L}",
               f"M{m} {H - m - L} V{H - m} H{m + L}", f"M{W - m - L} {H - m} H{W - m} V{H - m - L}"]
    out = [{"id": f"corner{i}", "type": "path", "d": d, "stroke": st, "start": 2.6,
            "animations": [fade(2.9 + i * 0.08, 3.6 + i * 0.08, 19.0, 19.6)]} for i, d in enumerate(corners)]
    out.append(text("spec", "1920 × 1080 · 60 fps · deterministic", W - 300, 92, 20, color=GRAY, anchor="center",
                    start=2.6, animations=[fade(3.2, 3.9, 19.0, 19.6)]))
    for i, (lbl, t0, t1) in enumerate((("01 / MOTION", 3.1, 7.9), ("02 / PRECISION", 8.4, 13.0),
                                       ("03 / CRAFT", 13.5, 16.7))):
        out.append(text(f"label{i}", lbl, 110, 80, 20, bold=True, color=LILAC, anchor="top-left",
                        start=t0, end=t1 + 0.4,
                        clusterAnimation={"stagger": 0.025, "animations": [
                            tr("opacity", K(t0, 0), K(t0 + 0.3, 1), K(t1, 1), K(t1 + 0.3, 0)),
                            tr("y", K(t0, 10, EXPO_OUT), K(t0 + 0.6, 0))]}))
    # spec label: right-aligned feel via center anchor at a fixed spot
    return out


# --- Scene 2: MOTION ----------------------------------------------------------
def scene_motion():
    out = [masked_title("motion", "MOTION", CX, 470, 250, 2.95, 7.35, stagger=0.07, glow=VIOLET)]
    out.append({"id": "rule", "type": "rect", "x": CX, "y": 612, "width": 460, "height": 3, "anchor": "center",
                "fill": linear(0, 0, 460, 0, [(0, CYAN + "00"), (0.5, CYAN), (1, VIOLET + "00")]),
                "start": 3.5, "end": 8.0,
                "animations": [tr("scaleX", K(3.7, 0, EXPO_OUT), K(4.7, 1), K(7.3, 1, EXPO_IN), K(7.9, 0))]})
    out.append(text("motion-sub", "Rendered frame by frame. No browser in the loop.", CX, 676, 40, color=LILAC,
                    start=3.8, end=8.0,
                    clusterAnimation={"stagger": 0.012, "animations": [
                        tr("opacity", K(3.9, 0), K(4.3, 1), K(7.2, 1), K(7.5, 0)),
                        tr("y", K(3.9, 18, EXPO_OUT), K(4.7, 0))]}))
    return out


# --- Scene 3: radial burst ----------------------------------------------------------
BEATS3 = [8.5 + 0.5 * k for k in range(10)]  # 8.5 .. 13.0


def scene_burst():
    t0 = 8.15
    bars = []
    n = 48
    for i in range(n):
        ang = 360 * i / n
        h = 0.8 * (70 + 70 * (0.5 + 0.5 * math.sin(i * 0.9)) + 40 * (0.5 + 0.5 * math.sin(i * 2.3 + 1)))
        start = t0 + 0.012 * i
        kfs = [K(start, 0, SPRING), K(start + 0.32, 1)]
        for b in BEATS3:
            if b > start + 0.35:
                amp = 0.25 + 0.35 * (0.5 + 0.5 * math.sin(i * 1.7 + b * 3.1))
                kfs += [K(b, 1 + amp, EXPO_OUT), K(b + 0.42, 1)]
        bars.append({"id": f"bar{i}", "type": "group", "rotation": ang, "children": [
            {"id": f"bar{i}-g", "type": "group", "y": -210, "animations": [tr("scaleY", *kfs)], "children": [
                {"id": f"bar{i}-r", "type": "rect", "x": -5, "y": -h, "width": 10, "height": h, "cornerRadius": 5,
                 "fill": linear(0, 0, 0, h, [(0, VIOLET), (1, CYAN)])}]}]})
    rings = []
    for i, (r, w, a) in enumerate(((150, 2, "66"), (400, 1.5, "40"), (470, 1, "26"))):
        rings.append({"id": f"ring{i}", "type": "ellipse", "width": 2 * r, "height": 2 * r, "anchor": "center",
                      "stroke": {"color": "#FFFFFF" + a, "width": w},
                      "animations": [tr("scale", K(t0 + i * 0.1, 0.55, EXPO_OUT), K(t0 + 1.2 + i * 0.1, 1)),
                                     tr("opacity", K(t0 + i * 0.1, 0), K(t0 + 0.4 + i * 0.1, 1))]})
    core_glow = {"id": "core-glow", "type": "ellipse", "width": 900, "height": 900, "anchor": "center",
                 "blendMode": "screen",
                 "fill": radial(900, 900, 450, 450, 450, [(0, VIOLET + "99"), (0.35, VIOLET + "2A"), (1, VIOLET + "00")]),
                 "animations": [tr("scale", K(t0, 0.3, EXPO_OUT), K(t0 + 1, 1),
                                   *[]), ]}
    # pulse the glow on the beats too
    gk = [K(t0, 0.3, EXPO_OUT), K(t0 + 0.34, 1)]
    for b in BEATS3:
        gk += [K(b, 1.12, EXPO_OUT), K(b + 0.42, 1)]
    core_glow["animations"] = [tr("scale", *gk)]
    core = {"id": "core", "type": "ellipse", "width": 200, "height": 200, "anchor": "center",
            "fill": radial(200, 200, 70, 60, 150, [(0, "#FFFFFF"), (0.45, "#C4B5FD"), (1, VIOLET)]),
            "effects": [{"type": "shadow", "dx": 0, "dy": 0, "sigma": 30, "color": VIOLET + "CC"}],
            "animations": [tr("scale", K(t0, 0, SPRING), K(t0 + 0.8, 1))]}
    spin = {"id": "burst-spin", "type": "group", "children": bars,
            "animations": [tr("rotation", K(t0, -20, EXPO_OUT), K(t0 + 1.4, 0), K(13.4, 24))]}
    burst = {"id": "burst", "type": "group", "x": CX, "y": 480, "start": t0, "end": 13.5,
             "children": [core_glow, *rings, spin, core],
             "animations": [tr("scale", K(12.75, 1, EXPO_IN), K(13.35, 1.7)),
                            tr("opacity", K(12.75, 1, EXPO_IN), K(13.35, 0))]}
    caption = text("burst-cap", "Every frame. Exactly the same, every time.", CX, 990, 44, bold=True, start=9.0,
                   end=13.2, clusterAnimation={"stagger": 0.015, "animations": [
                       tr("opacity", K(9.1, 0), K(9.5, 1), K(12.6, 1), K(12.9, 0)),
                       tr("y", K(9.1, 24, EXPO_OUT), K(9.9, 0))]})
    return [burst, caption]


# --- Scene 4: glass cards ---------------------------------------------------------
BEATS4 = [13.5 + 0.5 * k for k in range(7)]  # 13.5 .. 16.5


def icon_vector(t):
    shapes = [
        {"id": "iv-c", "type": "ellipse", "x": -38, "y": -10, "width": 110, "height": 110, "anchor": "center",
         "blendMode": "screen", "fill": linear(0, 0, 110, 110, [(0, CYAN), (1, BLUE)])},
        {"id": "iv-r", "type": "rect", "x": 34, "y": -26, "width": 96, "height": 96, "anchor": "center",
         "cornerRadius": 22, "blendMode": "screen", "fill": linear(0, 0, 96, 96, [(0, VIOLET), (1, MAGENTA)])},
        {"id": "iv-t", "type": "path", "x": 0, "y": 42, "anchor": "center", "d": "M0 0 L56 96 L-56 96 Z",
         "blendMode": "screen", "fill": linear(-56, 0, 56, 96, [(0, "#FDE68A"), (1, MAGENTA)])},
    ]
    for k, s in enumerate(shapes):
        ph = k * 0.6
        s["animations"] = [tr("rotation", K(t, -25 + 10 * k, EXPO_OUT), K(t + 1.0, 0), K(16.9, 8 * (k - 1)))]
        y0 = s["y"]
        s["animations"].append(tr("y", K(t + ph, y0, SINE), K(t + ph + 1.2, y0 - 8, SINE), K(t + ph + 2.4, y0)))
        s.pop("y")
    return shapes


def icon_type(t):
    return [
        text("it-aa", "Aa", 0, -14, 120, bold=True, color=WHITE, clusterAnimation={"stagger": 0.12, "animations": [
            tr("y", K(t, 40, EXPO_OUT), K(t + 0.9, 0)), tr("opacity", K(t, 0), K(t + 0.4, 1))]}),
        {"id": "it-cursor", "type": "rect", "x": 92, "y": -14, "width": 6, "height": 104, "anchor": "center",
         "color": CYAN, "animations": [tr("opacity", *[K(t + 0.5 * k, 1 if k % 2 == 0 else 0.15, SINE) for k in range(8)])]},
        {"id": "it-rule", "type": "rect", "x": 0, "y": 62, "width": 150, "height": 4, "anchor": "center",
         "fill": linear(0, 0, 150, 0, [(0, CYAN), (1, VIOLET)]),
         "animations": [tr("scaleX", K(t + 0.3, 0, EXPO_OUT), K(t + 1.2, 1))]},
    ]


def icon_sound(t):
    out = []
    n = 13
    for i in range(n):
        h = 30 + 90 * math.sin(math.pi * (i + 0.5) / n) * (0.6 + 0.4 * math.sin(i * 1.9))
        kfs = [K(t + 0.03 * i, 0, SPRING), K(t + 0.03 * i + 0.5, 1)]
        for b in BEATS4:
            if b > t + 0.03 * i + 0.55:
                kfs += [K(b, 1.0 + 0.5 * (0.5 + 0.5 * math.sin(i * 2.1 + b * 4)), EXPO_OUT), K(b + 0.4, 1)]
        out.append({"id": f"is-{i}", "type": "group", "x": -120 + i * 20, "y": 0, "animations": [tr("scaleY", *kfs)],
                    "children": [{"id": f"is-{i}-r", "type": "rect", "x": -4, "y": -h / 2, "width": 8, "height": h,
                                  "cornerRadius": 4, "fill": linear(0, 0, 0, h, [(0, MAGENTA), (1, VIOLET)])}]})
    return out


def scene_cards():
    t0 = 13.3
    specs = [("Vector", "Shapes, paths, gradients and masks", icon_vector),
             ("Type", "Shaped text with per-letter motion", icon_type),
             ("Sound", "Sample-exact audio, mixed in", icon_sound)]
    out = []
    for i, (title, caption, icon) in enumerate(specs):
        ti = t0 + 0.14 * i
        te = 16.35 + 0.1 * i
        card = {"id": f"card{i}", "type": "group", "x": 480 + 480 * i, "start": t0, "end": 17.2, "children": [
            {"id": f"card{i}-bg", "type": "rect", "x": -210, "y": -270, "width": 420, "height": 540, "cornerRadius": 30,
             "fill": linear(0, 0, 420, 540, [(0, "#FFFFFF24"), (1, "#FFFFFF08")]),
             "stroke": {"color": "#FFFFFF33", "width": 1.5},
             "effects": [{"type": "shadow", "dx": 0, "dy": 30, "sigma": 36, "color": "#00000099"}]},
            {"id": f"card{i}-shine", "type": "rect", "x": -209, "y": -269, "width": 418, "height": 200,
             "cornerRadius": 29, "fill": linear(0, 0, 0, 200, [(0, "#FFFFFF1A"), (1, "#FFFFFF00")])},
            {"id": f"card{i}-icon", "type": "group", "y": -95, "children": icon(ti + 0.2)},
            text(f"card{i}-title", title, 0, 85, 52, bold=True),
            text(f"card{i}-cap", caption, 0, 150, 26, color=LILAC, maxWidth=330, align="center", lineHeight=34),
        ], "animations": [
            tr("y", K(ti, 640, EXPO_OUT), K(ti + 1.0, 540), K(te, 540, EXPO_IN), K(te + 0.6, 420)),
            tr("rotation", K(ti, (i - 1) * 6, EXPO_OUT), K(ti + 1.0, 0)),
            tr("scale", K(ti, 0.9, EXPO_OUT), K(ti + 1.0, 1)),
            fade(ti, ti + 0.5, te, te + 0.5),
        ]}
        out.append(card)
    return out


# --- Scene 5: logo lockup --------------------------------------------------------
def scene_logo():
    t0 = 17.0
    mark_x, word_x = 535, 1080
    mark = {"id": "mark", "type": "group", "x": mark_x, "y": CY - 40, "start": 16.9, "children": [
        {"id": "mark-glow", "type": "ellipse", "width": 520, "height": 520, "anchor": "center", "blendMode": "screen",
         "fill": radial(520, 520, 260, 260, 260, [(0, VIOLET + "88"), (1, VIOLET + "00")])},
        {"id": "mark-a", "type": "rect", "x": -18, "y": -18, "width": 104, "height": 104, "anchor": "center",
         "cornerRadius": 26, "rotation": 45, "blendMode": "screen",
         "fill": linear(0, 0, 104, 104, [(0, CYAN), (1, BLUE)])},
        {"id": "mark-b", "type": "rect", "x": 18, "y": 18, "width": 104, "height": 104, "anchor": "center",
         "cornerRadius": 26, "rotation": 45, "blendMode": "screen",
         "fill": linear(0, 0, 104, 104, [(0, VIOLET), (1, MAGENTA)])},
    ], "animations": [tr("scale", K(t0, 0, SPRING), K(t0 + 0.9, 1)),
                      tr("rotation", K(t0, -120, EXPO_OUT), K(t0 + 1.3, 0))]}
    word = masked_title("word", "FluxFrame", word_x, CY - 40, 150, t0 + 0.25, 30, stagger=0.045, glow=VIOLET)
    word["end"] = D
    tag = text("tagline", "Motion graphics, rendered.", CX, 690, 38, color=LILAC, start=17.8,
               clusterAnimation={"stagger": 0.02, "animations": [
                   tr("opacity", K(17.9, 0), K(18.3, 1)), tr("y", K(17.9, 16, EXPO_OUT), K(18.7, 0))]})
    return [mark, word, tag]


def drop_static(layer):
    for t in layer.get("animations", []):
        layer.pop(t["property"], None)
    for c in layer.get("children", []):
        drop_static(c)


layers = [
    {"id": "bg", "type": "rect", "width": W, "height": H, "color": BG},
    *orbs(),
    vignette(),
    *scene_motion(),
    *scene_burst(),
    *scene_cards(),
    *scene_logo(),
    *chrome(),
    *opening(),
    {"id": "fade-out", "type": "rect", "width": W, "height": H, "color": "#000000", "start": 19.0,
     "animations": [tr("opacity", K(19.2, 0, EXPO_IN), K(20, 1))]},
    grain_layer(),
]
for layer in layers:
    drop_static(layer)


# --- Grain tile (8-bit grey+alpha PNG, white with random low alpha) ----------------
def grain_png(w=1024, h=640):
    rnd = random.Random(5)
    raw = bytearray()
    for _ in range(h):
        raw.append(0)
        for _ in range(w):
            raw += bytes((255, rnd.randrange(0, 16)))

    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data) & 0xFFFFFFFF)

    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 4, 0, 0, 0))
            + chunk(b"IDAT", zlib.compress(bytes(raw), 9)) + chunk(b"IEND", b""))


# --- Score (48 kHz stereo) ---------------------------------------------------------
RATE = 48_000
HITS = [2.3, 8.2, 13.3, 17.0]
CHORDS = [(0.0, (146.83, 220.0, 329.63, 369.99)), (8.2, (123.47, 185.0, 220.0, 293.66)),
          (13.3, (98.0, 146.83, 185.0, 246.94)), (17.0, (146.83, 220.0, 293.66, 369.99))]
PENTA = [587.33, 659.25, 739.99, 880.0, 987.77, 1174.66, 1318.51, 1479.98, 1760.0]


def score():
    n = D * RATE
    L = [0.0] * n
    R = [0.0] * n

    def add(i, v, pan=0.0):
        if 0 <= i < n:
            L[i] += v * (1 - pan) * 0.5 * 2 ** 0.5
            R[i] += v * (1 + pan) * 0.5 * 2 ** 0.5

    # pad: detuned sine pairs, crossfaded chords, fades at both ends
    for ci, (t0, freqs) in enumerate(CHORDS):
        t1 = CHORDS[ci + 1][0] if ci + 1 < len(CHORDS) else D
        a, b = int(max(0, t0 - 0.5) * RATE), int(min(D, t1 + 0.5) * RATE)
        for i in range(a, b):
            t = i / RATE
            env = min(1.0, (t - t0 + 0.5) / 1.0, (t1 + 0.5 - t) / 1.0, t / 2.0, (D - t) / 1.5)
            if env <= 0:
                continue
            l = r = 0.0
            for k, f in enumerate(freqs):
                g = 1 / (1 + 0.5 * k)
                l += g * math.sin(2 * math.pi * f * 0.9985 * t + k)
                r += g * math.sin(2 * math.pi * f * 1.0015 * t + 2 * k)
            sub = math.sin(2 * math.pi * freqs[0] / 2 * t)
            L[i] += 0.045 * env * (l + 0.8 * sub)
            R[i] += 0.045 * env * (r + 0.8 * sub)
    # impacts: pitch-dropping sub boom + short noise crack
    seed = 777
    for h in HITS:
        a = int(h * RATE)
        ph = 0.0
        for i in range(a, min(n, a + int(1.6 * RATE))):
            t = (i - a) / RATE
            ph += 2 * math.pi * (34 + 40 * math.exp(-t * 6)) / RATE
            seed = (1103515245 * seed + 12345) & 0x7FFFFFFF
            noise = seed / 0x3FFFFFFF - 1.0
            v = 0.75 * math.exp(-t * 2.6) * math.sin(ph) + 0.25 * math.exp(-t * 30) * noise
            add(i, v)
    # risers before the hits (noise through a rising one-pole low-pass)
    for h, length in ((2.3, 1.6), (8.2, 1.4), (17.0, 1.4)):
        a, b = int((h - length) * RATE), int(h * RATE)
        y = 0.0
        for i in range(a, b):
            u = (i - a) / (b - a)
            seed = (1103515245 * seed + 12345) & 0x7FFFFFFF
            noise = seed / 0x3FFFFFFF - 1.0
            y += (0.01 + 0.35 * u ** 2) * (noise - y)
            add(i, 0.35 * u ** 2.2 * y, pan=0.6 * math.sin(2 * math.pi * u * 2))
    # beat section: soft kicks on the beat, ticks off the beat (8.5..13.0, 13.5..16.5)
    for b in BEATS3 + BEATS4:
        a = int(b * RATE)
        ph = 0.0
        for i in range(a, min(n, a + int(0.35 * RATE))):
            t = (i - a) / RATE
            ph += 2 * math.pi * (48 + 110 * math.exp(-t * 28)) / RATE
            add(i, 0.42 * math.exp(-t * 9) * math.sin(ph))
        a = int((b + 0.25) * RATE)
        prev = 0.0
        for i in range(a, min(n, a + int(0.05 * RATE))):
            t = (i - a) / RATE
            seed = (1103515245 * seed + 12345) & 0x7FFFFFFF
            noise = seed / 0x3FFFFFFF - 1.0
            add(i, 0.08 * math.exp(-t * 90) * (noise - prev), pan=0.3)
            prev = noise
    # plucks on the letters (MOTION, FluxFrame) and the cards
    plucks = [(2.95 + 0.07 * k, PENTA[k % 6], (-0.5 + 0.2 * k)) for k in range(6)]
    plucks += [(17.25 + 0.045 * k, PENTA[(k + 2) % 9], (-0.6 + 0.15 * k)) for k in range(9)]
    plucks += [(13.3 + 0.14 * k, PENTA[k + 1] / 2, (k - 1) * 0.6) for k in range(3)]
    for t0, f, pan in plucks:
        a = int(t0 * RATE)
        for i in range(a, min(n, a + int(0.6 * RATE))):
            t = (i - a) / RATE
            v = math.exp(-t * 7) * (math.sin(2 * math.pi * f * t) + 0.3 * math.sin(4 * math.pi * f * t) * math.exp(-t * 20))
            add(i, 0.09 * v, pan)
    peak = max(max(abs(v) for v in L), max(abs(v) for v in R)) or 1.0
    g = 0.89 / peak
    frames = bytearray()
    for l, r in zip(L, R):
        frames += struct.pack("<hh", round(l * g * 32767), round(r * g * 32767))
    buf = io.BytesIO()
    with wave.open(buf, "wb") as w:
        w.setnchannels(2)
        w.setsampwidth(2)
        w.setframerate(RATE)
        w.writeframes(bytes(frames))
    return buf.getvalue()


comp = {
    "version": 1, "width": W, "height": H, "fps": FPS, "duration": D, "background": BG,
    "assets": {
        "inter": {"type": "font", "src": "assets/fonts/Inter-Regular.ttf", "family": "Inter"},
        "inter-bold": {"type": "font", "src": "assets/fonts/Inter-Bold.ttf", "family": "Inter Bold"},
        "grain": {"type": "image", "src": "assets/images/grain.png"},
        "score": {"type": "audio", "src": "assets/audio/brand-film-score.wav"},
    },
    "layers": layers,
    "audio": [{"asset": "score"}],
}
(HERE / "assets" / "images" / "grain.png").write_bytes(grain_png())
(HERE / "assets" / "audio" / "brand-film-score.wav").write_bytes(score())
(HERE / "brand-film.json").write_text(json.dumps(comp, indent=1, ensure_ascii=False) + "\n")
print("examples/brand-film.json, examples/assets/images/grain.png, examples/assets/audio/brand-film-score.wav")
