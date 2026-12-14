#!/usr/bin/env python3
"""Generate the M2B.5 showcase compositions (canonical JSON) next to this file.

Run: python3 -I examples/showcase.py
Every scene is 4 s at 30 fps and uses only assets in examples/assets
(provenance in examples/assets/README.md). The JSON files are the source the
renderer reads; this script is just a convenient way to write them.
"""
import json
import pathlib
import sys

HERE = pathlib.Path(sys.argv[0]).resolve().parent

FONTS = {
    "inter": {"type": "font", "src": "assets/fonts/Inter-Regular.ttf", "family": "Inter"},
    "inter-bold": {"type": "font", "src": "assets/fonts/Inter-Bold.ttf", "family": "Inter Bold"},
}
REG, BOLD = "Inter", "Inter Bold"


def K(t, v, e=None):
    k = {"time": round(t, 4), "value": v}
    if e is not None:
        k["easing"] = e
    return k


def track(prop, *kfs):
    return {"property": prop, "keyframes": list(kfs)}


def bezier(x1, y1, x2, y2):
    return {"type": "cubicBezier", "x1": x1, "y1": y1, "x2": x2, "y2": y2}


def spring(mass, stiffness, damping):
    return {"type": "spring", "mass": mass, "stiffness": stiffness, "damping": damping}


BACK_OUT = bezier(0.34, 1.56, 0.64, 1)
SMOOTH = bezier(0.65, 0, 0.35, 1)


def linear(frm, to, *stops):
    return {"type": "linear", "from": frm, "to": to, "stops": [{"offset": o, "color": c} for o, c in stops]}


def radial(center, radius, *stops):
    return {"type": "radial", "center": center, "radius": radius, "stops": [{"offset": o, "color": c} for o, c in stops]}


def L(id, type, **kw):
    out = {"id": id, "type": type}
    out.update({k: v for k, v in kw.items() if v is not None})
    return out


def text(id, s, family, size, color, **kw):
    return L(id, "text", text=s, fontFamily=family, fontSize=size, color=color, **kw)


def group(id, children, **kw):
    return L(id, "group", children=children, **kw)


def rrect_path(w, h, r, cx=0.0, cy=0.0):
    """Rounded rectangle centered at (cx, cy) as path data (cubic corners)."""
    k = 0.5523 * r
    x0, y0, x1, y1 = cx - w / 2, cy - h / 2, cx + w / 2, cy + h / 2
    f = lambda v: f"{v:g}"
    return " ".join([
        f"M{f(x0 + r)} {f(y0)}", f"H{f(x1 - r)}",
        f"C{f(x1 - r + k)} {f(y0)} {f(x1)} {f(y0 + r - k)} {f(x1)} {f(y0 + r)}", f"V{f(y1 - r)}",
        f"C{f(x1)} {f(y1 - r + k)} {f(x1 - r + k)} {f(y1)} {f(x1 - r)} {f(y1)}", f"H{f(x0 + r)}",
        f"C{f(x0 + r - k)} {f(y1)} {f(x0)} {f(y1 - r + k)} {f(x0)} {f(y1 - r)}", f"V{f(y0 + r)}",
        f"C{f(x0)} {f(y0 + r - k)} {f(x0 + r - k)} {f(y0)} {f(x0 + r)} {f(y0)}", "Z",
    ])


def normalize(layers, parent="", seen=None):
    """Drop static values that a track animates (a property is static or
    animated, never both) and prefix repeated ids with the parent id."""
    seen = set() if seen is None else seen
    for l in layers:
        props = {t["property"] for t in l.get("animations", [])}
        for prop in props & {"x", "y", "scale", "scaleX", "scaleY", "rotation", "opacity", "cornerRadius"}:
            l.pop(prop, None)
        if "strokeWidth" in props and "stroke" in l:
            l["stroke"].pop("width", None)
        for i, e in enumerate(l.get("effects", [])):
            if f"effects[{i}].sigma" in props:
                e.pop("sigma", None)
        if l["id"] in seen:
            l["id"] = f"{parent}-{l['id']}"
        seen.add(l["id"])
        normalize(l.get("children", []), l["id"], seen)
    return layers


def comp(w, h, bg, assets, layers):
    normalize(layers)
    return {"version": 1, "width": w, "height": h, "fps": 30, "duration": 4, "background": bg,
            "assets": assets, "layers": layers}


# 1. Brand reveal --------------------------------------------------------------
def brand_reveal():
    cx, cy = 960, 500
    return comp(1920, 1080, "#020617", {**FONTS, "logo": {"type": "image", "src": "assets/images/logo.png"}}, [
        L("bg", "rect", width=1920, height=1080, fill=radial([960, 480], 1100, (0, "#1E1B4B"), (1, "#020617"))),
        L("glow", "ellipse", x=cx, y=cy, width=640, height=640, anchor="center", color="#7C3AED",
          effects=[{"type": "blur", "sigma": 90}], blendMode="add",
          animations=[track("opacity", K(0, 0, "easeOutCubic"), K(1.2, 0.55), K(3.2, 0.4, SMOOTH), K(4, 0.6)),
                      track("scale", K(0, 0.3, "easeOutCubic"), K(1.4, 1))]),
        L("ring", "ellipse", x=cx, y=cy, width=300, height=300, anchor="center",
          stroke={"color": "#A78BFA", "width": 0},
          animations=[track("strokeWidth", K(0.2, 0, "easeOutCubic"), K(0.9, 10), K(1.6, 2)),
                      track("scale", K(0.2, 0.2, "easeOutCubic"), K(1.6, 1.25)),
                      track("opacity", K(0.2, 1), K(1.2, 1, "easeInQuad"), K(1.8, 0))]),
        L("logo", "image", asset="logo", x=cx, y=cy, width=200, height=200, anchor="center",
          animations=[track("scale", K(0.3, 0, spring(1, 170, 11)), K(1.5, 1)),
                      track("rotation", K(0.3, -90, "easeOutCubic"), K(1.3, 0))]),
        text("name", "FluxFrame", BOLD, 128, "#F8FAFC", x=cx, y=760, anchor="center",
             clusterAnimation={"stagger": 0.05, "animations": [
                 track("opacity", K(1.0, 0), K(1.35, 1)),
                 track("y", K(1.0, 60, "easeOutCubic"), K(1.6, 0)),
                 track("rotation", K(1.0, 12, "easeOutCubic"), K(1.6, 0)),
             ]}),
        # Soft light streak across the name (additive, heavily blurred, no hard edges).
        L("sweep", "rect", y=560, width=110, height=380, color="#C4B5FD", rotation=18, opacity=0.45,
          effects=[{"type": "blur", "sigma": 40}], blendMode="add", start=1.8, end=2.9,
          animations=[track("x", K(1.8, 420, SMOOTH), K(2.9, 1500))]),
        text("tagline", "Deterministic motion graphics, rendered natively", REG, 40, "#C4B5FD",
             x=cx, y=870, anchor="center",
             animations=[track("opacity", K(2.2, 0, "easeOutCubic"), K(2.8, 1)),
                         track("y", K(2.2, 900, "easeOutCubic"), K(2.9, 870))]),
    ])


# 2. Kinetic typography --------------------------------------------------------
def kinetic():
    return comp(1920, 1080, "#0B0B0F", FONTS, [
        group("all", [
            text("l1", "RENDER", BOLD, 220, "#F8FAFC", x=960, y=300, anchor="center",
                 clusterAnimation={"stagger": 0.07, "animations": [
                     track("y", K(0.0, -220, spring(1, 220, 16)), K(0.9, 0)),
                     track("rotation", K(0.0, -25, "easeOutCubic"), K(0.7, 0)),
                     track("opacity", K(0.0, 0), K(0.2, 1)),
                 ]}),
            text("l2", "EVERY FRAME", BOLD, 150, "#F472B6", x=960, y=540, anchor="center",
                 clusterAnimation={"stagger": 0.045, "animations": [
                     track("scale", K(0.8, 0, BACK_OUT), K(1.25, 1)),
                     track("opacity", K(0.8, 0), K(0.95, 1)),
                 ]}),
            group("underline", [L("u", "rect", width=980, height=12, color="#F472B6", cornerRadius=6)],
                  x=470, y=640, animations=[track("scaleX", K(1.4, 0, SMOOTH), K(2.0, 1))]),
            text("l3", "deterministic · random access · no browser", REG, 52, "#94A3B8", x=960, y=760, anchor="center",
                 clusterAnimation={"stagger": 0.012, "animations": [
                     track("opacity", K(1.7, 0), K(1.9, 1)),
                     track("y", K(1.7, 14, "easeOutCubic"), K(2.0, 0)),
                 ]}),
        ], effects=[{"type": "blur"}],
            animations=[track("opacity", K(3.3, 1, "easeInQuad"), K(3.9, 0)),
                        track("scale", K(3.3, 1, "easeInQuad"), K(3.9, 1.08)),
                        track("effects[0].sigma", K(3.3, 0, "easeInQuad"), K(3.9, 16))]),
    ])


# 3. Animated chart ------------------------------------------------------------
def chart():
    base, left, bw, gap = 860, 220, 170, 90
    data = [("Mon", 42), ("Tue", 58), ("Wed", 51), ("Thu", 77), ("Fri", 96), ("Sat", 64)]
    scale = 5.6  # px per unit
    best = max(range(len(data)), key=lambda i: data[i][1])
    layers = [
        text("title", "Frames rendered per second", BOLD, 56, "#F8FAFC", x=160, y=90,
             animations=[track("opacity", K(0, 0, "easeOutCubic"), K(0.5, 1)), track("x", K(0, 120, "easeOutCubic"), K(0.6, 160))]),
        text("subtitle", "Illustrative data", REG, 30, "#64748B", x=160, y=170,
             animations=[track("opacity", K(0.2, 0), K(0.7, 1))]),
    ]
    for gy in (700, 540, 380):
        layers.append(L(f"grid{gy}", "path", d=f"M160 {gy} H1760", stroke={"color": "#1E293B", "width": 2},
                        animations=[track("opacity", K(0.2, 0), K(0.8, 1))]))
    layers.append(L("axis", "path", d=f"M160 {base} H1760", stroke={"color": "#475569", "width": 3, "cap": "round"}))
    dots = []
    for i, (name, v) in enumerate(data):
        x = left + i * (bw + gap)
        h = v * scale
        t0 = 0.4 + i * 0.12
        hot = i == best
        bar = L(f"bar{i}", "rect", y=-h, width=bw, height=h, cornerRadius=14,
                fill=linear([0, -h], [0, 0], (0, "#F472B6" if hot else "#818CF8"), (1, "#7C3AED" if hot else "#312E81")))
        layers.append(group(f"col{i}", [bar], x=x, y=base,
                            effects=[{"type": "shadow", "dx": 0, "dy": 0, "sigma": 0, "color": "#F472B6"}] if hot else None,
                            animations=[track("scaleY", K(t0, 0, "easeOutCubic"), K(t0 + 0.9, 1))]
                            + ([track("effects[0].sigma", K(2.6, 0, "easeOutCubic"), K(3.2, 22))] if hot else [])))
        layers.append(text(f"val{i}", str(v), BOLD, 40, "#F8FAFC", x=x + bw / 2, y=base - h - 40, anchor="center",
                           animations=[track("opacity", K(t0 + 0.7, 0), K(t0 + 1.0, 1)),
                                       track("y", K(t0 + 0.7, base - h - 20, "easeOutCubic"), K(t0 + 1.1, base - h - 40))]))
        layers.append(text(f"cat{i}", name, REG, 32, "#94A3B8", x=x + bw / 2, y=base + 44, anchor="center",
                           animations=[track("opacity", K(0.3, 0), K(0.7, 1))]))
        dots.append((x + bw / 2, base - h - 90))
    d = "M" + " L".join(f"{x:g} {y:g}" for x, y in dots)
    layers.append(L("trend", "path", d=d, stroke={"color": "#FBBF24", "width": 5, "cap": "round", "join": "round"},
                    animations=[track("opacity", K(1.9, 0, "easeOutCubic"), K(2.4, 0.9))]))
    for i, (x, y) in enumerate(dots):
        layers.append(L(f"dot{i}", "ellipse", x=x, y=y, width=22, height=22, anchor="center", color="#FBBF24",
                        animations=[track("scale", K(1.9 + i * 0.06, 0, BACK_OUT), K(2.3 + i * 0.06, 1))]))
    bx = left + best * (bw + gap) + bw / 2
    layers.append(group("badge", [
        L("pill", "rect", x=0, y=0, width=170, height=60, anchor="center", cornerRadius=30, color="#F472B6"),
        text("best", "Peak", BOLD, 32, "#0F172A", anchor="center"),
    ], x=bx, y=base - data[best][1] * scale - 180,
        animations=[track("scale", K(2.8, 0, spring(1, 260, 14)), K(3.6, 1))]))
    return comp(1920, 1080, "#0F172A", FONTS, layers)


# 4. Product ad (portrait) -----------------------------------------------------
def product_ad():
    card = 760
    return comp(1080, 1920, "#0F172A",
                {**FONTS, "photo": {"type": "image", "src": "assets/images/product.jpg"},
                 "logo": {"type": "image", "src": "assets/images/logo.png"}}, [
        L("bg", "rect", width=1080, height=1920, fill=linear([0, 0], [0, 1920], (0, "#312E81"), (1, "#0F172A"))),
        L("orb1", "ellipse", x=200, y=420, width=520, height=520, anchor="center", color="#7C3AED", opacity=0.7,
          effects=[{"type": "blur", "sigma": 70}], blendMode="screen",
          animations=[track("x", K(0, 160, SMOOTH), K(4, 280))]),
        L("orb2", "ellipse", x=900, y=1350, width=600, height=600, anchor="center", color="#DB2777", opacity=0.55,
          effects=[{"type": "blur", "sigma": 80}], blendMode="screen",
          animations=[track("y", K(0, 1400, SMOOTH), K(4, 1280))]),
        L("logo", "image", asset="logo", x=110, y=120, width=96, height=96, anchor="center",
          animations=[track("opacity", K(0, 0), K(0.4, 1))]),
        text("brand", "LUMEN", BOLD, 44, "#E0E7FF", x=180, y=96,
             animations=[track("opacity", K(0.1, 0), K(0.5, 1))]),
        group("card", [
            L("photo", "image", asset="photo", width=card, height=card, anchor="center", fit="cover",
              animations=[track("scale", K(0, 1.18, "easeOutCubic"), K(4, 1.0))]),
        ], x=540, y=760, clipPath={"d": rrect_path(card, card, 56)},
            effects=[{"type": "shadow", "dx": 0, "dy": 36, "sigma": 40, "color": "#000000AA"}],
            animations=[track("scale", K(0.1, 0.82, spring(1, 140, 14)), K(1.4, 1)),
                        track("opacity", K(0.1, 0), K(0.45, 1))]),
        group("badge", [
            L("disc", "ellipse", width=230, height=230, anchor="center", color="#F472B6",
              stroke={"color": "#FFFFFF", "width": 6}),
            text("off", "-30%", BOLD, 66, "#0F172A", anchor="center"),
        ], x=860, y=430, rotation=-12,
            animations=[track("scale", K(1.1, 0, spring(1, 240, 12)), K(2.0, 1))]),
        text("headline", "Fractal Lamp", BOLD, 112, "#FFFFFF", x=540, y=1290, anchor="center",
             clusterAnimation={"stagger": 0.04, "animations": [
                 track("opacity", K(0.6, 0), K(0.9, 1)),
                 track("y", K(0.6, 50, "easeOutCubic"), K(1.1, 0)),
             ]}),
        text("sub", "Hand-rendered by math.\nShips in 24 hours.", REG, 46, "#C7D2FE", x=540, y=1450, anchor="center",
             maxWidth=880, lineHeight=64, align="center",
             animations=[track("opacity", K(1.2, 0, "easeOutCubic"), K(1.7, 1))]),
        group("cta", [
            L("btn", "rect", width=540, height=136, anchor="center", cornerRadius=68,
              fill=linear([-270, 0], [270, 0], (0, "#F472B6"), (1, "#A855F7"))),
            text("label", "Shop now", BOLD, 58, "#FFFFFF", anchor="center"),
        ], x=540, y=1690,
            effects=[{"type": "shadow", "dx": 0, "dy": 16, "sigma": 24, "color": "#A855F780"}],
            animations=[track("opacity", K(1.6, 0), K(1.9, 1)),
                        track("scale", K(1.6, 0.9, BACK_OUT), K(2.0, 1), K(2.6, 1, SMOOTH), K(2.9, 1.06, SMOOTH),
                              K(3.2, 1, SMOOTH), K(3.5, 1.06, SMOOTH), K(3.8, 1))]),
    ])


# 5. UI card transition --------------------------------------------------------
def ui_cards():
    cards = [("Renders", "128", "#6366F1"), ("Queue", "3 jobs", "#EC4899"), ("Storage", "41 GB", "#14B8A6")]
    cw, ch, cy = 440, 280, 330
    centers = [620, 1100, 1580]
    shadow = {"type": "shadow", "dx": 0, "dy": 14, "sigma": 22, "color": "#0F172A33"}
    grid = []
    for i, ((title, value, accent), cx) in enumerate(zip(cards, centers)):
        t0 = 0.2 + i * 0.12
        anims = [track("y", K(t0, cy + 70, "easeOutCubic"), K(t0 + 0.6, cy)), track("opacity", K(t0, 0), K(t0 + 0.4, 1))]
        if i == 1:  # the card that becomes the panel hides when the panel takes over
            anims[1] = track("opacity", K(t0, 0), K(t0 + 0.4, 1), K(1.55, 1), K(1.65, 0))
        grid.append(group(f"card{i}", [
            L("bg", "rect", x=-cw / 2, y=-ch / 2, width=cw, height=ch, cornerRadius=24, color="#FFFFFF"),
            L("accent", "rect", x=-cw / 2 + 32, y=-ch / 2 + 36, width=56, height=8, cornerRadius=4, color=accent),
            text("t", title, REG, 30, "#64748B", x=-cw / 2 + 32, y=-ch / 2 + 70),
            text("v", value, BOLD, 64, "#0F172A", x=-cw / 2 + 32, y=-ch / 2 + 120),
        ], x=cx, y=cy, effects=[dict(shadow)], animations=anims))
    pw, ph, pcy = 1240, 700, 600
    sx, sy = cw / pw, ch / ph
    panel = [
        L("panel", "rect", x=1100, y=pcy, width=pw, height=ph, anchor="center", color="#FFFFFF", cornerRadius=28,
          effects=[{"type": "shadow", "dx": 0, "dy": 30, "sigma": 40, "color": "#0F172A55"}],
          start=1.6,
          animations=[track("scaleX", K(1.6, sx, SMOOTH), K(2.2, 1)),
                      track("scaleY", K(1.6, sy, SMOOTH), K(2.2, 1)),
                      track("y", K(1.6, cy, SMOOTH), K(2.2, pcy))]),
        group("detail", [
            L("accent", "rect", width=72, height=10, cornerRadius=5, color="#EC4899"),
            text("h", "Render queue", BOLD, 64, "#0F172A", y=36),
            text("s", "3 jobs · 1080x1920 · 30 fps", REG, 32, "#64748B", y=124),
            L("track", "rect", y=230, width=1080, height=24, cornerRadius=12, color="#E2E8F0"),
            group("fillg", [L("fill", "rect", width=1080, height=24, cornerRadius=12,
                              fill=linear([0, 0], [1080, 0], (0, "#EC4899"), (1, "#8B5CF6")))],
                  y=230, animations=[track("scaleX", K(2.4, 0, "easeOutCubic"), K(3.6, 0.72))]),
            text("pct", "72% rendered", BOLD, 36, "#0F172A", y=280,
                 animations=[track("opacity", K(3.2, 0), K(3.6, 1))]),
            text("tl", "Notify when done", REG, 36, "#334155", y=420),
            L("pill-off", "rect", x=920, y=410, width=120, height=64, cornerRadius=32, color="#CBD5E1"),
            L("pill-on", "rect", x=920, y=410, width=120, height=64, cornerRadius=32, color="#22C55E",
              animations=[track("opacity", K(2.9, 0, "easeOutCubic"), K(3.2, 1))]),
            L("knob", "ellipse", x=952, y=442, width=52, height=52, anchor="center", color="#FFFFFF",
              effects=[{"type": "shadow", "dx": 0, "dy": 2, "sigma": 3, "color": "#0F172A55"}],
              animations=[track("x", K(2.9, 952, spring(1, 300, 22)), K(3.6, 1008))]),
        ], x=540, y=310, start=2.1,
            animations=[track("opacity", K(2.1, 0, "easeOutCubic"), K(2.5, 1)),
                        track("y", K(2.1, 330, "easeOutCubic"), K(2.6, 310))]),
    ]
    return comp(1920, 1080, "#E2E8F0", FONTS, [
        group("app", [
            L("sidebar", "rect", width=280, height=1080, color="#0F172A"),
            text("brand", "FluxFrame", BOLD, 36, "#F8FAFC", x=40, y=48),
            *[L(f"nav{i}", "rect", x=40, y=150 + i * 70, width=200, height=40, cornerRadius=10,
                color="#1E293B" if i else "#334155") for i in range(5)],
            text("title", "Dashboard", BOLD, 48, "#0F172A", x=380, y=56),
            *grid,
        ], effects=[{"type": "blur", "sigma": 0}],
            animations=[track("effects[0].sigma", K(1.6, 0, "easeOutCubic"), K(2.2, 8))]),
        L("dim", "rect", width=1920, height=1080, color="#0F172A", opacity=0,
          animations=[track("opacity", K(1.6, 0, "easeOutCubic"), K(2.2, 0.35))]),
        *panel,
    ])


SCENES = {
    "showcase-brand-reveal": brand_reveal,
    "showcase-kinetic-typography": kinetic,
    "showcase-animated-chart": chart,
    "showcase-product-ad": product_ad,
    "showcase-ui-card-transition": ui_cards,
}

for name, fn in SCENES.items():
    (HERE / f"{name}.json").write_text(json.dumps(fn(), indent=1, ensure_ascii=False) + "\n")
    print(name)
