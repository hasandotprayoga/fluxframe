"""Generate benchmark compositions (fixtures A–E, BENCHMARKS.md) into examples/.

F (incremental rendering) is P2 (not generated). G (batch) = 20 variants of the
fixture B template in examples/bench-g/ (with its own copy of the assets, since
asset paths must stay inside the composition directory) plus
benchmarks/fixtures/g-rows.json (the same variants as variable rows).

They live in examples/ because assets must resolve inside the composition directory.
Usage: python3 -I benchmarks/make_fixtures.py
"""
import json, pathlib, sys

root = pathlib.Path(sys.argv[0]).resolve().parent.parent
out = root / "examples"

VARIANTS = [  # (tag, width, height, fps, duration)
    ("1080x1920-60fps-5s", 1080, 1920, 60, 5),
    ("1920x1080-60fps-5s", 1920, 1080, 60, 5),
    ("1080x1920-30fps-5s", 1080, 1920, 30, 5),
    ("1080x1920-60fps-30s", 1080, 1920, 60, 30),
]

def fixture_a(w, h, fps, d):
    s = min(w, h) / 1080
    return {
        "version": 1, "width": w, "height": h, "fps": fps, "duration": d, "background": "#101010",
        "layers": [{
            "id": "box", "type": "rect", "y": h / 2, "width": 300 * s, "height": 300 * s, "anchor": "center",
            "color": "#7C3AED",
            "animations": [
                {"property": "x", "keyframes": [{"time": 0, "value": 200 * s, "easing": "easeInOutCubic"}, {"time": d, "value": w - 200 * s}]},
                {"property": "scale", "keyframes": [{"time": 0, "value": 0.5, "easing": "easeOutCubic"}, {"time": d / 2, "value": 1.2, "easing": "easeInQuad"}, {"time": d, "value": 0.8}]},
                {"property": "opacity", "keyframes": [{"time": 0, "value": 0.3}, {"time": d, "value": 1}]},
            ],
        }],
    }

def fixture_b(w, h, fps, d):
    s = min(w, h) / 1080
    cx = w / 2
    return {
        "version": 1, "width": w, "height": h, "fps": fps, "duration": d, "background": "#101010",
        "assets": {
            "photo": {"type": "image", "src": "assets/images/product.jpg"},
            "logo": {"type": "image", "src": "assets/images/logo.png"},
            "bold": {"type": "font", "src": "assets/fonts/Inter-Bold.ttf", "family": "Inter Bold"},
            "regular": {"type": "font", "src": "assets/fonts/Inter-Regular.ttf", "family": "Inter"},
        },
        "layers": [
            {"id": "photo", "type": "image", "asset": "photo", "x": cx, "y": h * 0.38, "width": 800 * s, "height": 800 * s,
             "anchor": "center", "fit": "contain",
             "animations": [{"property": "scale", "keyframes": [{"time": 0, "value": 0.85, "easing": "easeOutCubic"}, {"time": d, "value": 1.05}]}]},
            {"id": "logo", "type": "image", "asset": "logo", "x": 120 * s, "y": 120 * s, "width": 120 * s, "height": 120 * s,
             "anchor": "center", "fit": "contain",
             "animations": [{"property": "opacity", "keyframes": [{"time": 0, "value": 0}, {"time": 1, "value": 1}]}]},
            {"id": "title", "type": "text", "text": "Hello World", "fontFamily": "Inter Bold", "fontSize": 96 * s,
             "color": "#FFFFFF", "x": cx, "anchor": "center",
             "animations": [
                 {"property": "opacity", "keyframes": [{"time": 0.5, "value": 0, "easing": "easeInOutCubic"}, {"time": 1.5, "value": 1}]},
                 {"property": "y", "keyframes": [{"time": 0.5, "value": h * 0.78, "easing": "easeOutCubic"}, {"time": 1.5, "value": h * 0.72}]}]},
            {"id": "subtitle", "type": "text", "text": "Rendered without a browser", "fontFamily": "Inter", "fontSize": 48 * s,
             "color": "#C4B5FD", "x": cx, "y": h * 0.80, "anchor": "center",
             "animations": [{"property": "opacity", "keyframes": [{"time": 1, "value": 0}, {"time": 2, "value": 1}]}]},
        ],
    }

def kf(a, b, d, e="easeInOutCubic"):
    return [{"time": 0, "value": a, "easing": e}, {"time": d, "value": b}]

def fixture_c(w, h, fps, d):
    """50 animated vector shapes with gradients and strokes (motion throughput)."""
    s = min(w, h) / 1080
    layers = []
    for i in range(50):
        col, row = i % 10, i // 10
        x0 = (col + 0.5) * w / 10
        y0 = (row + 0.5) * h / 5
        size = 70 * s
        kind = ("rect", "ellipse", "path")[i % 3]
        base = {"id": f"s{i}", "type": kind, "x": x0, "anchor": "center",
                "fill": {"type": "linear", "from": [0, 0], "to": [size, size],
                         "stops": [{"offset": 0, "color": "#7C3AED"}, {"offset": 1, "color": "#F472B6"}]},
                "stroke": {"color": "#F8FAFC", "width": 3 * s},
                "animations": [
                    {"property": "rotation", "keyframes": kf(0, 360 * (1 if i % 2 else -1), d, "linear")},
                    {"property": "y", "keyframes": kf(y0 - 40 * s, y0 + 40 * s, d)},
                    {"property": "scale", "keyframes": [{"time": 0, "value": 0.6, "easing": "easeInOutCubic"},
                                                        {"time": d / 2, "value": 1.2, "easing": "easeInOutCubic"},
                                                        {"time": d, "value": 0.6}]}]}
        if kind == "path":
            base["d"] = f"M0 {size} L{size / 2} 0 L{size} {size} Z"
        else:
            base.update({"width": size, "height": size})
            if kind == "rect":
                base["cornerRadius"] = 12 * s
        layers.append(base)
    return {"version": 1, "width": w, "height": h, "fps": fps, "duration": d, "background": "#0F172A", "layers": layers}

def fixture_d(w, h, fps, d):
    """Shaped multiline text with per-cluster stagger (typography)."""
    s = min(w, h) / 1080
    para = ("Deterministic motion graphics\nrendered natively, frame by frame,\n"
            "with shaped text and cluster stagger.")
    return {
        "version": 1, "width": w, "height": h, "fps": fps, "duration": d, "background": "#0B0B0F",
        "assets": {"bold": {"type": "font", "src": "assets/fonts/Inter-Bold.ttf", "family": "Inter Bold"},
                   "regular": {"type": "font", "src": "assets/fonts/Inter-Regular.ttf", "family": "Inter"}},
        "layers": [
            {"id": "title", "type": "text", "text": "Kinetic typography", "fontFamily": "Inter Bold", "fontSize": 110 * s,
             "color": "#F8FAFC", "x": w / 2, "y": h * 0.3, "anchor": "center",
             "clusterAnimation": {"stagger": 0.04, "animations": [
                 {"property": "y", "keyframes": [{"time": 0, "value": 80 * s, "easing": "easeOutCubic"}, {"time": 0.8, "value": 0}]},
                 {"property": "opacity", "keyframes": [{"time": 0, "value": 0}, {"time": 0.4, "value": 1}]}]}},
            {"id": "body", "type": "text", "text": para, "fontFamily": "Inter", "fontSize": 54 * s, "color": "#CBD5E1",
             "x": w / 2, "y": h * 0.6, "anchor": "center", "maxWidth": w * 0.85, "lineHeight": 72 * s, "align": "center",
             "clusterAnimation": {"stagger": 0.01, "animations": [
                 {"property": "opacity", "keyframes": [{"time": 0.5, "value": 0}, {"time": 0.8, "value": 1}]},
                 {"property": "scale", "keyframes": [{"time": 0.5, "value": 0.3, "easing": "easeOutCubic"}, {"time": 1.0, "value": 1}]}]}},
        ],
    }

def fixture_e(w, h, fps, d):
    """Nested groups, masks, blur and blend (compositing cost)."""
    s = min(w, h) / 1080
    def card(i):
        cx, cy = w * (0.25 + 0.5 * (i % 2)), h * (0.25 + 0.5 * (i // 2))
        r = 260 * s
        return {"id": f"card{i}", "type": "group", "x": cx, "y": cy, "opacity": 0.9,
                "blendMode": ("normal", "screen", "multiply", "add")[i],
                "mask": {"d": f"M{-r} {-r} H{r} V{r} H{-r} Z M{-r / 3} {-r / 3} H{r / 3} V{r / 3} H{-r / 3} Z", "fillRule": "evenodd"},
                "effects": [{"type": "shadow", "dx": 0, "dy": 12 * s, "sigma": 16 * s, "color": "#000000AA"}],
                "animations": [{"property": "rotation", "keyframes": kf(0, 90, d)}],
                "children": [
                    {"id": f"in{i}", "type": "group", "effects": [{"type": "blur"}],
                     "animations": [{"property": "effects[0].sigma", "keyframes": kf(0, 12 * s, d)}],
                     "children": [
                         {"id": f"a{i}", "type": "ellipse", "x": -r, "y": -r, "width": 1.4 * r, "height": 1.4 * r, "color": "#E11D48"},
                         {"id": f"b{i}", "type": "ellipse", "x": -0.4 * r, "y": -0.4 * r, "width": 1.4 * r, "height": 1.4 * r, "color": "#22C55E"}]}]}
    return {"version": 1, "width": w, "height": h, "fps": fps, "duration": d, "background": "#334155",
            "layers": [card(i) for i in range(4)]}

FIXTURES = (("a", fixture_a), ("b", fixture_b), ("c", fixture_c), ("d", fixture_d), ("e", fixture_e))
for tag, w, h, fps, d in VARIANTS:
    for name, fn in FIXTURES:
        if name in "cde" and d != 5:
            continue  # C–E: 5 s variants only (keeps the matrix small); A/B keep the 30 s runs
        p = out / f"bench-{name}-{tag}.json"
        p.write_text(json.dumps(fn(w, h, fps, d), indent=1) + "\n")
        print(p.relative_to(root))


# ---- Fixture G: 20 variants of the product template (B, 1080x1920, 30 fps, 5 s)
import shutil

G_NAMES = ["Aurora Lamp", "Nimbus Chair", "Quartz Watch", "Ember Kettle", "Atlas Backpack", "Lumen Desk",
           "Orbit Speaker", "Cedar Shelf", "Pulse Earbuds", "Drift Sneaker", "Halo Mirror", "Vista Camera",
           "Ripple Bottle", "Summit Jacket", "Fern Planter", "Echo Keyboard", "Nova Bike", "Prism Glasses",
           "Terra Mug", "Zen Diffuser"]
G_COLORS = ["#FFFFFF", "#FDE68A", "#A7F3D0", "#BFDBFE", "#FBCFE8"]
G_BG = ["#101010", "#0F172A", "#1C1917", "#111827", "#172554"]


def g_rows():
    return [{"name": f"v{i + 1:02d}", "title": n, "subtitle": f"Only today: {10 + i}% off",
             "titleColor": G_COLORS[i % 5], "background": G_BG[i % 5]} for i, n in enumerate(G_NAMES)]


def fixture_g(row):
    c = fixture_b(1080, 1920, 30, 5)
    c["background"] = row["background"]
    for l in c["layers"]:
        if l["id"] == "title":
            l["text"], l["color"] = row["title"], row["titleColor"]
        if l["id"] == "subtitle":
            l["text"] = row["subtitle"]
    return c


gdir = out / "bench-g"
for sub in ("images", "fonts"):
    (gdir / "assets" / sub).mkdir(parents=True, exist_ok=True)
for rel in ("assets/images/product.jpg", "assets/images/logo.png", "assets/fonts/Inter-Bold.ttf", "assets/fonts/Inter-Regular.ttf"):
    shutil.copyfile(out / rel, gdir / rel)
for row in g_rows():
    p = gdir / f"{row['name']}.json"
    p.write_text(json.dumps(fixture_g(row), indent=1) + "\n")
fx = root / "benchmarks" / "fixtures"
fx.mkdir(exist_ok=True)
(fx / "g-rows.json").write_text(json.dumps({"rows": g_rows()}, indent=1) + "\n")
print("examples/bench-g/ (20 variants), benchmarks/fixtures/g-rows.json")
