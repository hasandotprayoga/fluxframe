#!/usr/bin/env python3
"""Generate a 40 s vertical explainer (Indonesian): why people do not fall
into the sky. Writes examples/gravity-explainer.json and a synthesized score
examples/assets/audio/gravity-score.wav (deterministic, no third-party assets).

Run:    python3 -I examples/gravity_explainer.py
Render: fluxframe render examples/gravity-explainer.json -o out/gravity/gravitasi.mp4

Physics (R = 6378.137 km, sidereal day 86164.09 s, g = 9.80665 m/s^2):
  equator speed      = 2*pi*R / T       = 1674 km/h
  centripetal accel. = omega^2 * R      = 0.0339 m/s^2  -> g is 289x larger
  weightless speed   = sqrt(g*R)        = 28,471 km/h   -> 17.0x faster
  day at that speed  = 2*pi*R / v       = 1.41 h (about 1 h 24 min)
"""
import io
import json
import math
import pathlib
import random
import struct
import sys
import wave

HERE = pathlib.Path(sys.argv[0]).resolve().parent
W, H, FPS, D = 1080, 1920, 30, 40
R = 420  # globe radius in local pixels
CX = W / 2

AMBER, WHITE, SKY, MUTED = "#FBBF24", "#F8FAFC", "#7DD3FC", "#CBD5E1"
OUT = "easeOutCubic"
IN = "easeInQuad"
INOUT = "easeInOutCubic"
POP = {"type": "spring", "mass": 1, "stiffness": 170, "damping": 13}


def K(t, v, e=None):
    k = {"time": round(t, 4), "value": round(v, 4)}
    if e is not None:
        k["easing"] = e
    return k


def tr(prop, *kfs):
    return {"property": prop, "keyframes": list(kfs)}


def fade(t0, t1, t2=None, t3=None, peak=1.0):
    kfs = [K(t0, 0, OUT), K(t1, peak)]
    if t2 is not None:
        kfs += [K(t2, peak, IN), K(t3, 0)]
    return tr("opacity", *kfs)


def circle_path(r, cx=0.0, cy=0.0):
    k = 0.5522847498 * r
    return (f"M{cx} {cy - r} C{cx + k} {cy - r} {cx + r} {cy - k} {cx + r} {cy} "
            f"C{cx + r} {cy + k} {cx + k} {cy + r} {cx} {cy + r} "
            f"C{cx - k} {cy + r} {cx - r} {cy + k} {cx - r} {cy} "
            f"C{cx - r} {cy - k} {cx - k} {cy - r} {cx} {cy - r} Z")


def radial(w, h, cx, cy, radius, stops):
    return {"type": "radial", "center": [cx, cy], "radius": radius,
            "stops": [{"offset": o, "color": c} for o, c in stops]}


def text(id_, s, y, size, t0, t1, *, bold=True, color=WHITE, stagger=0.0, max_width=940, extra=None):
    """Centered text visible on [t0, t1): clusters rise in with a stagger, the
    whole layer fades out in the last 0.4 s."""
    layer = {"id": id_, "type": "text", "text": s, "fontFamily": "Inter Bold" if bold else "Inter",
             "fontSize": size, "color": color, "x": CX, "y": y, "anchor": "center",
             "maxWidth": max_width, "align": "center", "lineHeight": round(size * 1.22, 1),
             "start": t0, "end": t1,
             "animations": [tr("opacity", K(t1 - 0.4, 1, IN), K(t1, 0))]}
    layer["clusterAnimation"] = {"stagger": stagger, "animations": [
        tr("opacity", K(t0, 0), K(t0 + 0.35, 1)),
        tr("y", K(t0, 36, OUT), K(t0 + 0.6, 0)),
    ]}
    if extra:
        layer["animations"] += extra
    return layer


# --- Person (feet at origin, "up" is -y) --------------------------------------
def person(id_, color, stroke=6):
    st = {"color": color, "width": stroke, "cap": "round", "join": "round"}
    return [
        {"id": f"{id_}-head", "type": "ellipse", "x": 0, "y": -80, "width": 30, "height": 30,
         "anchor": "center", "color": color},
        {"id": f"{id_}-body", "type": "path", "stroke": st,
         "d": "M0 -63 L0 -30 M0 -30 L-12 0 M0 -30 L12 0 M-17 -50 L0 -57 L17 -50"},
    ]


# --- Globe ---------------------------------------------------------------------
def land_strip():
    """Periodic strip of continent blobs (period 1000 px), 14 periods wide."""
    rnd = random.Random(42)
    pattern = []
    for i in range(4):
        bx = i * 250 + rnd.uniform(-40, 40)
        by = rnd.uniform(-R * 0.75, R * 0.75)
        rx, ry = rnd.uniform(70, 150), rnd.uniform(55, 120)
        pts = []
        for j in range(9):
            a = 2 * math.pi * j / 9
            f = rnd.uniform(0.7, 1.15)
            pts.append((rx * f * math.cos(a), ry * f * math.sin(a)))
        pattern.append((bx, by, pts, ("#22C55E", "#16A34A", "#4ADE80", "#15803D")[i]))
    children = []
    for p in range(14):
        for k, (bx, by, pts, col) in enumerate(pattern):
            ox, oy = bx + p * 1000 - R, by
            d = smooth_closed([(ox + x, oy + y) for x, y in pts])
            children.append({"id": f"land-{p}-{k}", "type": "path", "d": d, "color": col})
    return children


def smooth_closed(pts):
    """Closed Catmull-Rom spline through pts as cubic Beziers."""
    n = len(pts)
    out = [f"M{pts[0][0]:.1f} {pts[0][1]:.1f}"]
    for i in range(n):
        p0, p1, p2, p3 = pts[i - 1], pts[i], pts[(i + 1) % n], pts[(i + 2) % n]
        c1 = (p1[0] + (p2[0] - p0[0]) / 6, p1[1] + (p2[1] - p0[1]) / 6)
        c2 = (p2[0] - (p3[0] - p1[0]) / 6, p2[1] - (p3[1] - p1[1]) / 6)
        out.append(f"C{c1[0]:.1f} {c1[1]:.1f} {c2[0]:.1f} {c2[1]:.1f} {p2[0]:.1f} {p2[1]:.1f}")
    return " ".join(out) + " Z"


def globe():
    d = 2 * R
    lands = {"id": "lands", "type": "group", "children": land_strip(), "animations": [
        tr("x", K(0, 0), K(27.5, -700, IN), K(31, -5200), K(34, -11200, OUT), K(36, -12400), K(40, -12800)),
    ]}
    return {"id": "globe", "type": "group", "clipPath": {"d": circle_path(R)}, "children": [
        {"id": "ocean", "type": "ellipse", "width": d, "height": d, "anchor": "center",
         "fill": radial(d, d, R * 0.7, R * 0.65, R * 1.5, [(0, "#38BDF8"), (0.55, "#1D4ED8"), (1, "#172554")])},
        lands,
        {"id": "shade", "type": "ellipse", "width": d, "height": d, "anchor": "center",
         "fill": radial(d, d, R * 0.65, R * 0.6, R * 1.6,
                        [(0, "#FFFFFF38"), (0.4, "#FFFFFF00"), (0.8, "#02061766"), (1, "#020617CC")])},
    ]}


def halo():
    d = 2 * (R + 110)
    s = R / (R + 110)
    return {"id": "halo", "type": "ellipse", "width": d, "height": d, "anchor": "center",
            "fill": radial(d, d, d / 2, d / 2, d / 2,
                           [(0, "#38BDF800"), (s - 0.02, "#38BDF800"), (s + 0.01, "#7DD3FCAA"), (1, "#38BDF800")]),
            "opacity": 0.35, "animations": [tr("opacity", K(0, 0.35), K(20.2, 0.35, OUT), K(21.2, 1), K(26.5, 1, IN), K(27.5, 0.45))]}


def air_particles():
    rnd = random.Random(7)
    out = []
    for i in range(36):
        a = 2 * math.pi * i / 36 + rnd.uniform(-0.05, 0.05)
        r = R + rnd.uniform(18, 95)
        x, y = r * math.sin(a), -r * math.cos(a)
        # bob along the radius: out a little, then pulled back in
        dx, dy = 14 * math.sin(a), -14 * math.cos(a)
        ph = rnd.uniform(0, 1.2)
        out.append({"id": f"air-{i}", "type": "ellipse", "x": round(x, 1), "y": round(y, 1),
                    "width": 9, "height": 9, "anchor": "center", "color": SKY, "start": 20, "end": 27.5,
                    "animations": [
                        fade(20.6 + ph * 0.5, 21.2 + ph * 0.5, 26.8, 27.4, peak=0.9),
                        tr("x", K(20.5 + ph, x, INOUT), K(21.7 + ph, x + dx, INOUT), K(22.9 + ph, x, INOUT),
                           K(24.1 + ph, x + dx, INOUT), K(25.3 + ph, x, INOUT), K(26.5 + ph, x + dx)),
                        tr("y", K(20.5 + ph, y, INOUT), K(21.7 + ph, y + dy, INOUT), K(22.9 + ph, y, INOUT),
                           K(24.1 + ph, y + dy, INOUT), K(25.3 + ph, y, INOUT), K(26.5 + ph, y + dy)),
                    ]})
    return out


def other_people():
    """People around the globe (scene 2): 'down' always points to the centre."""
    out = []
    for i, ang in enumerate((90, 180, 270)):
        t0 = 7.0 + i * 0.35
        out.append({"id": f"p{i}", "type": "group", "rotation": ang, "start": 6.5, "end": 12.6,
                    "animations": [fade(t0, t0 + 0.4, 11.4, 11.9)],
                    "children": [{"id": f"p{i}-g", "type": "group", "y": -R, "children": person(f"p{i}", WHITE),
                                  "animations": [tr("scale", K(t0, 0, POP), K(t0 + 1.2, 1))]}]})
    return out


def arrows():
    out = []
    for i, ang in enumerate((0, 90, 180, 270)):
        t0 = 8.2 + i * 0.2
        out.append({"id": f"arrow{i}", "type": "group", "rotation": ang, "start": 8, "end": 12.6,
                    "animations": [fade(t0, t0 + 0.4, 11.4, 11.9)],
                    "children": [{"id": f"arrow{i}-a", "type": "path",
                                  "d": f"M0 {-R * 0.82} L0 {-R * 0.3} M-22 {-R * 0.3 - 30} L0 {-R * 0.3} L22 {-R * 0.3 - 30}",
                                  "stroke": {"color": AMBER, "width": 10, "cap": "round", "join": "round"},
                                  "animations": [tr("y", K(t0, -40, INOUT), K(t0 + 0.9, 20, INOUT), K(t0 + 1.8, -20, INOUT),
                                                    K(t0 + 2.7, 20, INOUT), K(11.9, 0))]}]})
    return out


def pull_rings():
    out = []
    for i in range(4):
        t0 = 6.6 + i * 1.1
        out.append({"id": f"ring{i}", "type": "ellipse", "width": 2 * R, "height": 2 * R, "anchor": "center",
                    "stroke": {"color": AMBER, "width": 5}, "start": t0, "end": t0 + 1.6,
                    "animations": [tr("scale", K(t0, 1.7, IN), K(t0 + 1.6, 1.0)),
                                   tr("opacity", K(t0, 0), K(t0 + 0.4, 0.7), K(t0 + 1.6, 0))]})
    return out


def hero():
    """Main person on top; floats off in scene 5, lands again in scene 6."""
    return {"id": "hero", "type": "group", "y": -R, "children": person("hero", AMBER, 7), "animations": [
        tr("y", K(31.2, -R, INOUT), K(32.8, -R - 170, INOUT), K(33.6, -R - 150, INOUT), K(34.2, -R - 165, IN), K(34.9, -R)),
        tr("rotation", K(31.2, 0, INOUT), K(32.8, 18, INOUT), K(34.2, 12, IN), K(34.9, 0)),
        tr("scale", K(0.9, 0, POP), K(2.2, 1)),
    ]}


def earth():
    return {"id": "earth", "type": "group", "x": CX, "children": [
        halo(), globe(), *air_particles(), *pull_rings(), *arrows(), *other_people(), hero(),
    ], "animations": [
        tr("y", K(0, 2500, OUT), K(1.6, 1480), K(6.2, 1480, INOUT), K(7.0, 1250), K(11.8, 1250, IN),
           K(12.6, 2700), K(19.4, 2700, OUT), K(20.4, 1250), K(33.8, 1250, INOUT), K(35.0, 1480)),
        tr("scale", K(6.2, 1, INOUT), K(7.0, 0.8), K(33.8, 0.8, INOUT), K(35.0, 1)),
    ]}


# --- Scene 3: bar chart ---------------------------------------------------------
BASE = 1500
BAR_H = 860


def bars():
    small = BAR_H / 289  # same scale: 0.0339 vs 9.81 m/s^2
    out = []
    for i, (x, h, col, lbl, val) in enumerate((
            (330, BAR_H, AMBER, "Tarikan gravitasi", "9,8 m/s²"),
            (750, small, SKY, "Lemparan putaran Bumi", "0,034 m/s²"))):
        t0 = 13.0 + i * 0.7
        out.append({"id": f"bar{i}", "type": "group", "x": x, "y": BASE, "start": 12.8, "end": 20,
                    "animations": [tr("scaleY", K(t0, 0, OUT), K(t0 + 1.0, 1)), fade(t0, t0 + 0.2, 19.2, 19.8)],
                    "children": [{"id": f"bar{i}-r", "type": "rect", "x": -80, "y": -h, "width": 160,
                                  "height": max(h, 1), "color": col}]})
        out.append(dict(text(f"bar{i}-lbl", lbl, BASE + 90, 32, t0 + 0.3, 19.8, bold=False, color=MUTED,
                             max_width=420), x=x))
        out.append(dict(text(f"bar{i}-val", val, BASE + 150, 44, t0 + 0.5, 19.8, color=col, max_width=420), x=x))
    # magnifier ring around the tiny bar
    out.append({"id": "magnify", "type": "ellipse", "x": 750, "y": BASE - 2, "width": 150, "height": 150,
                "anchor": "center", "stroke": {"color": SKY, "width": 4}, "start": 14.8, "end": 20,
                "animations": [tr("scale", K(14.9, 0, POP), K(16, 1)), fade(14.9, 15.1, 19.2, 19.8)]})
    out.append(dict(text("magnify-lbl", "nyaris tak terlihat", BASE - 125, 30, 15.3, 19.8, bold=False,
                         color=SKY, max_width=380), x=750))
    out.append({"id": "baseline", "type": "rect", "x": 140, "y": BASE, "width": 800, "height": 4, "color": "#475569",
                "start": 12.8, "end": 20, "animations": [fade(12.8, 13.2, 19.2, 19.8)]})
    return out


# --- Scene 5: speed counter -----------------------------------------------------
def counter():
    steps = ["1.674", "3.900", "7.600", "12.300", "17.400", "22.000", "25.800", "28.500"]
    out = []
    for i, s in enumerate(steps):
        t0 = 28.4 + i * 0.36
        t1 = t0 + 0.36 if i < len(steps) - 1 else 33.6
        layer = {"id": f"speed{i}", "type": "text", "text": f"{s} km/jam", "fontFamily": "Inter Bold",
                 "fontSize": 92, "color": AMBER if i == len(steps) - 1 else WHITE, "x": CX, "y": 520,
                 "anchor": "center", "start": t0, "end": t1}
        if i == len(steps) - 1:
            layer["animations"] = [tr("scale", K(t0, 1.25, OUT), K(t0 + 0.5, 1)),
                                   tr("opacity", K(33.2, 1, IN), K(33.6, 0))]
        out.append(layer)
    return out


def stars():
    rnd = random.Random(3)
    out = []
    for i in range(80):
        s = rnd.uniform(2, 5)
        layer = {"id": f"star{i}", "type": "ellipse", "x": round(rnd.uniform(0, W), 1),
                 "y": round(rnd.uniform(0, H), 1), "width": s, "height": s, "anchor": "center",
                 "color": WHITE, "opacity": round(rnd.uniform(0.25, 0.8), 2)}
        if i % 4 == 0:
            ph = rnd.uniform(0, 2)
            o = layer["opacity"]
            layer["animations"] = [tr("opacity", *[K(ph + k * 2, o if k % 2 == 0 else 0.1, INOUT) for k in range(20)])]
        out.append(layer)
    return out


layers = [
    {"id": "bg", "type": "rect", "width": W, "height": H,
     "fill": {"type": "linear", "from": [0, 0], "to": [0, H],
              "stops": [{"offset": 0, "color": "#020617"}, {"offset": 0.6, "color": "#0F172A"},
                        {"offset": 1, "color": "#1E1B4B"}]}},
    *stars(),
    earth(),
    *bars(),
    *counter(),
    # Scene 1: hook
    text("s1-title", "Kenapa kita tidak jatuh ke langit?", 360, 84, 0.4, 6.0, stagger=0.035),
    text("s1-sub", "Bumi berputar ±1.674 km/jam di khatulistiwa. Kita ikut berputar bersamanya.", 600, 40,
         2.4, 6.0, bold=False, color=MUTED, stagger=0.008),
    # Scene 2: gravity
    text("s2-title", "Jawabannya: gravitasi", 300, 80, 6.4, 12.0, color=AMBER, stagger=0.03),
    text("s2-sub", "Bumi seberat hampir 6 triliun triliun kg menarik semua benda ke pusatnya.", 480, 40,
         7.4, 12.0, bold=False, color=MUTED, stagger=0.008),
    text("s2-note", "Di mana pun kamu berdiri, \"bawah\" selalu menuju pusat Bumi.", 1780, 38, 9.0, 12.0,
         bold=False, stagger=0.008),
    # Scene 3: comparison
    text("s3-title", "Putaran Bumi memang \"melempar\" kita ke luar...", 300, 60, 12.6, 20.0, stagger=0.02),
    text("s3-sub", "...tapi tarikan gravitasi ±290× lebih kuat.", 440, 60, 16.2, 20.0, color=AMBER, stagger=0.02),
    # Scene 4: the sky
    text("s4-title", "Lalu, langit itu apa?", 300, 80, 20.4, 27.4, stagger=0.03),
    text("s4-sub", "Udara. Gravitasi juga menahan udara, sehingga ia tidak kabur ke luar angkasa.", 470, 40,
         21.6, 27.4, bold=False, color=MUTED, stagger=0.008),
    text("s4-note", "Langit bukan tempat untuk jatuh. Ia ikut menempel pada Bumi.", 1770, 40, 23.4, 27.4,
         color=SKY, stagger=0.01),
    # Scene 5: what would it take
    text("s5-title", "Kapan kita bisa terlempar?", 300, 72, 27.7, 33.8, stagger=0.03),
    text("s5-sub", "Jika Bumi berputar 17× lebih cepat. Satu hari hanya ±1 jam 24 menit.", 1760, 42, 30.2, 33.8,
         color=AMBER, stagger=0.01),
    text("s5-unit", "di khatulistiwa", 620, 36, 28.4, 33.6, bold=False, color=MUTED),
    # Scene 6: outro
    text("s6-title", "Jadi, kamu tidak jatuh ke langit", 320, 66, 35.0, 39.6, stagger=0.03),
    text("s6-sub", "karena Bumi terus menarikmu. Setiap detik.", 520, 50, 36.4, 39.6, color=AMBER, stagger=0.02),
    {"id": "fade-out", "type": "rect", "width": W, "height": H, "color": "#000000", "start": 39,
     "animations": [tr("opacity", K(39, 0, IN), K(40, 1))]},
]

# --- Score -----------------------------------------------------------------------
RATE = 44_100
CHORDS = [  # (start s, frequencies) - Am, F, C, G, Am, F->C
    (0, (110.0, 220.0, 261.63, 329.63)), (6, (87.31, 174.61, 220.0, 261.63)),
    (12, (130.81, 261.63, 329.63, 392.0)), (20, (98.0, 196.0, 246.94, 293.66)),
    (27, (110.0, 220.0, 261.63, 329.63)), (34, (130.81, 261.63, 329.63, 392.0)),
]
WHOOSH = [6.0, 12.4, 20.1, 27.4, 34.6]
BLIPS = [13.0, 13.7] + [28.4 + i * 0.36 for i in range(8)]


def score():
    n = D * RATE
    out = [0.0] * n
    # pad with crossfaded chords and a slow tremolo
    for ci, (t0, freqs) in enumerate(CHORDS):
        t1 = CHORDS[ci + 1][0] if ci + 1 < len(CHORDS) else D
        a, b = int(max(0, t0 - 0.6) * RATE), int(min(D, t1 + 0.6) * RATE)
        for i in range(a, b):
            t = i / RATE
            env = min(1.0, (t - t0 + 0.6) / 1.2, (t1 + 0.6 - t) / 1.2, (D - t) / 2.5, t / 1.5 if t0 == 0 else 1.0)
            if env <= 0:
                continue
            trem = 0.85 + 0.15 * math.sin(2 * math.pi * 0.25 * t)
            s = sum(math.sin(2 * math.pi * f * t) / (1 + k * 0.6) for k, f in enumerate(freqs))
            out[i] += 0.07 * env * trem * s
    # whooshes: deterministic noise through a sweeping one-pole low-pass
    seed = 12345
    for c in WHOOSH:
        a, b = int((c - 0.7) * RATE), int((c + 0.5) * RATE)
        y = 0.0
        for i in range(a, b):
            seed = (1103515245 * seed + 12345) & 0x7FFFFFFF
            noise = seed / 0x3FFFFFFF - 1.0
            u = (i - a) / (b - a)
            alpha = 0.02 + 0.25 * math.sin(math.pi * u)
            y += alpha * (noise - y)
            out[i] += 0.5 * math.sin(math.pi * u) ** 2 * y
    # blips: short sine with rising pitch
    for k, c in enumerate(BLIPS):
        f = 660 * (1.06 ** k)
        a = int(c * RATE)
        for i in range(a, min(n, a + int(0.18 * RATE))):
            t = (i - a) / RATE
            out[i] += 0.18 * math.exp(-t * 25) * math.sin(2 * math.pi * f * t)
    # float-up sweep at 31.2 s
    a = int(31.2 * RATE)
    ph = 0.0
    for i in range(a, a + int(1.6 * RATE)):
        t = (i - a) / RATE
        ph += 2 * math.pi * (220 + 300 * t) / RATE
        out[i] += 0.12 * math.sin(math.pi * t / 1.6) * math.sin(ph)
    peak = max(abs(v) for v in out) or 1.0
    g = 0.8 / peak
    buf = io.BytesIO()
    with wave.open(buf, "wb") as w:
        w.setnchannels(1)
        w.setsampwidth(2)
        w.setframerate(RATE)
        w.writeframes(b"".join(struct.pack("<h", round(v * g * 32767)) for v in out))
    return buf.getvalue()


def drop_static(layer):
    """A property is either static or animated: keep the track."""
    for t in layer.get("animations", []):
        layer.pop(t["property"], None)
    for c in layer.get("children", []):
        drop_static(c)


for layer in layers:
    drop_static(layer)

comp = {
    "version": 1, "width": W, "height": H, "fps": FPS, "duration": D, "background": "#020617",
    "assets": {
        "inter": {"type": "font", "src": "assets/fonts/Inter-Regular.ttf", "family": "Inter"},
        "inter-bold": {"type": "font", "src": "assets/fonts/Inter-Bold.ttf", "family": "Inter Bold"},
        "score": {"type": "audio", "src": "assets/audio/gravity-score.wav"},
    },
    "layers": layers,
    "audio": [{"asset": "score"}],
}
(HERE / "assets" / "audio" / "gravity-score.wav").write_bytes(score())
(HERE / "gravity-explainer.json").write_text(json.dumps(comp, indent=1, ensure_ascii=False) + "\n")
print("examples/gravity-explainer.json, examples/assets/audio/gravity-score.wav")
