#!/usr/bin/env python3
"""Generate examples/compare-10s.json: a 10 s, 1080x1920 @ 30 fps scene used to
render the same video with FluxFrame, Remotion and HyperFrames
(benchmarks/competitors/gen.py translates it). Only features all three
support through the translator: rect/ellipse/path/image/text, groups with
mask, blur/shadow, blend modes, gradients, strokes, cluster stagger, and the
named easings.

Run: python3 -I examples/compare_sample.py
"""
import json
import math
import pathlib
import sys

HERE = pathlib.Path(sys.argv[0]).resolve().parent
W, H, FPS, D = 1080, 1920, 30, 10


def K(t, v, e=None):
    k = {"time": round(t, 4), "value": round(v, 4)}
    if e:
        k["easing"] = e
    return k


def tr(prop, *kfs):
    return {"property": prop, "keyframes": list(kfs)}


def grad(a, b, w, h):
    return {"type": "linear", "from": [0, 0], "to": [w, h],
            "stops": [{"offset": 0, "color": a}, {"offset": 1, "color": b}]}


layers = [
    # Background wash
    {"id": "bg", "type": "rect", "width": W, "height": H, "fill": grad("#0B1020", "#1E1B4B", 0, H)},
    # Animated glow (blur sigma animates; additive)
    {"id": "glow", "type": "ellipse", "x": W / 2, "width": 820, "height": 820, "anchor": "center",
     "fill": grad("#7C3AED", "#EC4899", 820, 820), "blendMode": "add", "effects": [{"type": "blur"}],
     "animations": [
         tr("y", K(0, 520, "easeInOutCubic"), K(5, 980, "easeInOutCubic"), K(10, 560)),
         tr("opacity", K(0, 0, "easeOutCubic"), K(1.5, 0.75), K(8.5, 0.75, "easeInQuad"), K(10, 0.35)),
         tr("effects[0].sigma", K(0, 30, "easeInOutCubic"), K(5, 90, "easeInOutCubic"), K(10, 45)),
     ]},
]

# Floating shapes: 12 shapes on a ring that slowly rotates/bobs.
for i in range(12):
    a = 2 * math.pi * i / 12
    cx, cy = W / 2 + 400 * math.cos(a), 980 + 560 * math.sin(a)
    kind = ("rect", "ellipse", "path")[i % 3]
    size = 70
    shape = {"id": f"s{i}", "type": kind, "x": round(cx, 2), "anchor": "center",
             "fill": grad("#22D3EE", "#A78BFA", size, size), "stroke": {"color": "#F8FAFC", "width": 3},
             "animations": [
                 tr("y", K(0, cy - 30, "easeInOutCubic"), K(2.5 + (i % 4) * 0.5, cy + 30, "easeInOutCubic"), K(10, cy - 30)),
                 tr("rotation", K(0, 0), K(10, 360 if i % 2 else -360)),
                 tr("scale", K(0, 0, "easeOutCubic"), K(0.6 + i * 0.08, 1), K(9.2, 1, "easeInQuad"), K(10, 0)),
             ]}
    if kind == "path":
        shape["d"] = f"M0 {size} L{size / 2} 0 L{size} {size} Z"
    else:
        shape.update({"width": size, "height": size})
        if kind == "rect":
            shape["cornerRadius"] = 14
    layers.append(shape)

# Product card: masked group with drop shadow; scales in, tilts, exits.
card_r = 300
layers.append({
    "id": "card", "type": "group", "x": W / 2,
    "mask": {"d": f"M{-card_r} {-card_r} H{card_r} V{card_r} H{-card_r} Z"},
    "effects": [{"type": "shadow", "dx": 0, "dy": 24, "sigma": 28, "color": "#000000B0"}],
    "animations": [
        tr("y", K(1.5, 1300, "easeOutCubic"), K(3, 980), K(7.5, 980, "easeInQuad"), K(8.6, 1500)),
        tr("scale", K(1.5, 0.6, "easeOutCubic"), K(3, 1), K(7.5, 1, "easeInQuad"), K(8.6, 0.7)),
        tr("rotation", K(1.5, -8, "easeInOutCubic"), K(5, 6, "easeInOutCubic"), K(7.5, 0)),
        tr("opacity", K(1.5, 0, "easeOutCubic"), K(2.3, 1), K(7.9, 1), K(8.6, 0)),
    ],
    "children": [
        {"id": "card-bg", "type": "rect", "x": -card_r, "y": -card_r, "width": 2 * card_r, "height": 2 * card_r,
         "fill": grad("#F8FAFC", "#CBD5E1", 0, 2 * card_r)},
        {"id": "photo", "type": "image", "asset": "photo", "y": -40, "width": 480, "height": 480, "anchor": "center",
         "fit": "contain"},
        {"id": "price", "type": "text", "text": "$49", "fontFamily": "Inter Bold", "fontSize": 64, "color": "#7C3AED",
         "y": 236, "anchor": "center"},
    ],
})

# Headline with per-cluster stagger, subtitle, outro.
layers += [
    {"id": "title", "type": "text", "text": "Motion, three ways", "fontFamily": "Inter Bold", "fontSize": 92,
     "color": "#F8FAFC", "x": W / 2, "y": 300, "anchor": "center",
     "clusterAnimation": {"stagger": 0.05, "animations": [
         tr("y", K(0.2, 70, "easeOutCubic"), K(1.0, 0)),
         tr("opacity", K(0.2, 0), K(0.6, 1)),
         tr("scale", K(0.2, 0.4, "easeOutCubic"), K(1.0, 1)),
     ]}},
    {"id": "subtitle", "type": "text", "text": "Same JSON. Same keyframes. Three renderers.", "fontFamily": "Inter",
     "fontSize": 40, "color": "#C4B5FD", "x": W / 2, "y": 410, "anchor": "center",
     "animations": [tr("opacity", K(1.2, 0, "easeOutCubic"), K(2.0, 1), K(8.8, 1), K(9.4, 0))]},
    {"id": "logo", "type": "image", "asset": "logo", "x": W / 2, "y": 1680, "width": 120, "height": 120,
     "anchor": "center",
     "animations": [tr("rotation", K(0, 0), K(10, 720)),
                    tr("opacity", K(0, 0), K(1, 1), K(9, 1), K(10, 0))]},
    {"id": "outro", "type": "text", "text": "Which one is which?", "fontFamily": "Inter Bold", "fontSize": 72,
     "color": "#FDE68A", "x": W / 2, "y": 980, "anchor": "center",
     "clusterAnimation": {"stagger": 0.04, "animations": [
         tr("opacity", K(8.4, 0), K(8.8, 1)),
         tr("y", K(8.4, 40, "easeOutCubic"), K(9.0, 0)),
     ]}},
]

comp = {
    "version": 1, "width": W, "height": H, "fps": FPS, "duration": D, "background": "#0B1020",
    "assets": {
        "photo": {"type": "image", "src": "assets/images/product.jpg"},
        "logo": {"type": "image", "src": "assets/images/logo.png"},
        "inter": {"type": "font", "src": "assets/fonts/Inter-Regular.ttf", "family": "Inter"},
        "inter-bold": {"type": "font", "src": "assets/fonts/Inter-Bold.ttf", "family": "Inter Bold"},
    },
    "layers": layers,
}
(HERE / "compare-10s.json").write_text(json.dumps(comp, indent=1) + "\n")
print("examples/compare-10s.json")
