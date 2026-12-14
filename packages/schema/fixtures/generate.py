"""Generate the composition fixture suite and manifest.json.

Source of truth for packages/schema/fixtures/{valid,invalid,semantic}/*.json.
Usage: python3 -I packages/schema/fixtures/generate.py

Categories:
  valid/     schema accepts, Rust accepts; also rendered as golden snapshots.
  invalid/   schema rejects, Rust rejects (expected kind and JSON path recorded).
  semantic/  schema accepts, Rust rejects: rules JSON Schema cannot express.
Rust kinds: "parse" (malformed/typed), "invalid" (content), "asset" (only asset issues).
"""
import copy, json, pathlib, sys

HERE = pathlib.Path(sys.argv[0]).resolve().parent

ASSETS = {
    "red": {"type": "image", "src": "assets/red_40x20.png"},
    "photo": {"type": "image", "src": "assets/photo_64.jpg"},
    "logo": {"type": "image", "src": "assets/logo_32.png"},
    "inter": {"type": "font", "src": "assets/Inter-Regular.ttf", "family": "Inter"},
    "badge": {"type": "svg", "src": "assets/badge.svg"},
}

TYPO_ASSETS = {
    "inter": ASSETS["inter"],
    "noto": {"type": "font", "src": "assets/NotoSans-Regular.ttf", "family": "Noto Sans"},
    "arabic": {"type": "font", "src": "assets/NotoSansArabic-Regular.ttf", "family": "Noto Sans Arabic"},
    "hebrew": {"type": "font", "src": "assets/NotoSansHebrew-Regular.ttf", "family": "Noto Sans Hebrew"},
}


def text(id, s, family="Noto Sans", size=16, color="#F8FAFC", **kw):
    return layer({"id": id, "type": "text", "text": s, "fontFamily": family, "fontSize": size, "color": color}, kw)


NS = 'xmlns="http://www.w3.org/2000/svg"'

# SVG sources (written by main()). valid/assets/badge.svg exercises the whole
# restricted subset; semantic/assets/*.svg must each be rejected by the loader.
SVG_VALID = {
    "tile.svg": f'<svg {NS} viewBox="0 0 10 10"><rect x="0" y="0" width="10" height="10" fill="#1E293B"/><path d="M0 10 L10 0" stroke="#F59E0B" stroke-width="1.5"/><circle cx="2.5" cy="2.5" r="1.2" fill="#E2E8F0"/></svg>\n',
    "arc.svg": f'<svg {NS} viewBox="0 0 20 20"><path d="M2 10 A8 8 0 1 1 18 10 A8 4 0 0 1 2 10 Z" fill="#F59E0B"/></svg>\n',
    "badge.svg": f"""<?xml version="1.0" encoding="UTF-8"?>
<!-- FluxFrame fixture: restricted SVG subset -->
<svg {NS} version="1.1" width="80" height="40" viewBox="0 0 80 40">
  <title>badge</title>
  <rect x="1" y="1" width="78" height="38" rx="8" fill="#1E293B" stroke="#F8FAFC" stroke-width="2"/>
  <g transform="translate(20 20) rotate(45)" fill="#F59E0B">
    <rect x="-8" y="-8" width="16" height="16"/>
  </g>
  <circle cx="44" cy="20" r="9" fill="#22C55E" fill-opacity="0.75"/>
  <ellipse cx="64" cy="20" rx="10" ry="6" fill="none" stroke="#38BDF8" stroke-width="3"/>
  <path d="M34 34 h40 v-4 h-40 z M38 33 h4 v-2 h-4 z" fill="#E11D48" fill-rule="evenodd"/>
  <polyline points="4,36 10,30 16,36" fill="none" stroke="#fff" stroke-linecap="round" stroke-linejoin="round" stroke-width="2"/>
  <g opacity="0.5"><polygon points="70,4 76,4 73,10" fill="#ff0"/><line x1="70" y1="4" x2="76" y2="10" stroke="#ff0"/></g>
</svg>
""",
}

SVG_INVALID = {
    "script.svg": f'<svg {NS} viewBox="0 0 10 10"><script>alert(1)</script></svg>\n',
    "no-viewbox.svg": f'<svg {NS} width="10" height="10"><rect width="10" height="10"/></svg>\n',
    "malformed.svg": f'<svg {NS} viewBox="0 0 10 10"><rect width="10" height="10"></svg>\n',
    "external-image.svg": f'<svg {NS} viewBox="0 0 10 10"><image href="https://example.test/x.png" width="10" height="10"/></svg>\n',
    "style.svg": f'<svg {NS} viewBox="0 0 10 10"><rect width="10" height="10" style="fill:red"/></svg>\n',
    "bad-arc.svg": f'<svg {NS} viewBox="0 0 10 10"><path d="M0 0 A5 5 0 0 2 10 10"/></svg>\n',
    "gradient.svg": f'<svg {NS} viewBox="0 0 10 10"><defs><linearGradient id="g"/></defs><rect width="10" height="10" fill="url(#g)"/></svg>\n',
    "entity.svg": f'<!DOCTYPE svg [<!ENTITY x "xx">]><svg {NS} viewBox="0 0 10 10"/>\n',
}


def comp(layers, assets=None, **over):
    c = {"version": 1, "width": 160, "height": 120, "fps": 30, "duration": 1, "background": "#101029"}
    if assets is not None:
        c["assets"] = assets
    c["layers"] = layers
    c.update(over)
    return c


def layer(base, kw):
    """Merge overrides into base; a None value removes the field."""
    out = dict(base)
    out.update(kw)
    return {k: v for k, v in out.items() if v is not None}


def rect(id, **kw):
    return layer({"id": id, "type": "rect", "width": 20, "height": 20, "color": "#7C3AED"}, kw)


def ellipse(id, **kw):
    return layer({"id": id, "type": "ellipse", "width": 20, "height": 20, "color": "#7C3AED"}, kw)


def path(id, d, **kw):
    return layer({"id": id, "type": "path", "d": d, "color": "#7C3AED"}, kw)


def svg_layer(id, asset="badge", **kw):
    return layer({"id": id, "type": "svg", "asset": asset, "width": 80, "height": 40}, kw)


def stops(*pairs):
    return [{"offset": o, "color": c} for o, c in pairs]


def linear(frm, to, *st):
    return {"type": "linear", "from": frm, "to": to, "stops": stops(*st)}


def radial(center, radius, *st):
    return {"type": "radial", "center": center, "radius": radius, "stops": stops(*st)}


def bezier(x1, y1, x2, y2):
    return {"type": "cubicBezier", "x1": x1, "y1": y1, "x2": x2, "y2": y2}


def spring(mass, stiffness, damping):
    return {"type": "spring", "mass": mass, "stiffness": stiffness, "damping": damping}


def lane(id, y, easing, color):
    return rect(id, y=y, width=14, height=14, color=color,
                animations=[{"property": "x", "keyframes": [{"time": 0, "value": 8, "easing": easing}, {"time": 0.8, "value": 130}]}])


SQUARES = "M10 10 H50 V50 H10 Z M20 20 H40 V40 H20 Z"
STAR = "M30 4 L45 52 L5 22 H55 L15 52 Z"


def kf(*pairs, easing=None):
    out = []
    for i, (t, v) in enumerate(pairs):
        k = {"time": t, "value": v}
        if easing and i < len(pairs) - 1:
            k["easing"] = easing
        out.append(k)
    return out


VALID = {
    "minimal": comp([], fps=10, duration=0.5),
    "rect-anchor-scale-rotation": comp([
        rect("tl", x=10, y=10),
        rect("center", x=80, y=60, anchor="center", width=40, height=20, color="#E11D48"),
        rect("scaled", x=120, y=20, scale=1.5, color="#22C55E80"),
        rect("rotated", x=40, y=90, anchor="center", rotation=30, width=40, height=10, color="#F59E0B"),
        rect("alpha", x=100, y=70, width=40, height=40, color="#38BDF8", opacity=0.4),
    ]),
    "keyframes-easings": comp([
        rect("lin", y=5, animations=[{"property": "x", "keyframes": kf((0, 0), (1, 140), easing="linear")}]),
        rect("quad", y=30, animations=[{"property": "x", "keyframes": kf((0, 0), (1, 140), easing="easeInQuad")}]),
        rect("cubic-out", y=55, animations=[{"property": "x", "keyframes": kf((0, 0), (1, 140), easing="easeOutCubic")}]),
        rect("cubic-inout", y=80, animations=[{"property": "x", "keyframes": kf((0, 0), (1, 140), easing="easeInOutCubic")}]),
        rect("spin", x=140, y=105, anchor="center", width=24, height=6, color="#FFFFFF", animations=[
            {"property": "rotation", "keyframes": kf((0.2, 0), (0.8, 180), easing="easeInOutCubic")},
            {"property": "scale", "keyframes": kf((0, 0.5), (0.5, 1.5), (1, 1), easing="easeOutCubic")},
            {"property": "opacity", "keyframes": kf((0, 0.2), (1, 1))},
        ]),
    ]),
    "visibility": comp([
        rect("always", x=10, y=10),
        rect("late", x=40, y=10, start=0.5),
        rect("early", x=70, y=10, end=0.5),
        rect("window", x=100, y=10, start=0.25, end=0.75),
        rect("one-frame", x=130, y=10, start=0.5, end=0.51, color="#FFFFFF"),
    ]),
    "image-fit": comp([
        {"id": "contain", "type": "image", "asset": "red", "x": 5, "y": 5, "width": 40, "height": 40, "fit": "contain"},
        {"id": "cover", "type": "image", "asset": "photo", "x": 55, "y": 5, "width": 40, "height": 20, "fit": "cover"},
        {"id": "stretch", "type": "image", "asset": "photo", "x": 105, "y": 5, "width": 50, "height": 30, "fit": "stretch"},
        {"id": "logo", "type": "image", "asset": "logo", "x": 80, "y": 85, "width": 48, "height": 48, "anchor": "center",
         "animations": [{"property": "scale", "keyframes": kf((0, 0.25), (1, 1), easing="easeOutCubic")},
                        {"property": "rotation", "keyframes": kf((0, -90), (1, 0))}]},
    ], assets=ASSETS),
    "text": comp([
        {"id": "left", "type": "text", "text": "FluxFrame", "fontFamily": "Inter", "fontSize": 18, "color": "#FFFFFF", "x": 6, "y": 6},
        {"id": "center", "type": "text", "text": "Hello, World!", "fontFamily": "Inter", "fontSize": 20, "color": "#C4B5FD",
         "x": 80, "y": 60, "anchor": "center",
         "animations": [{"property": "opacity", "keyframes": kf((0, 0), (0.6, 1), easing="easeInQuad")},
                        {"property": "scale", "keyframes": kf((0, 0.8), (1, 1.1))}]},
        {"id": "translucent", "type": "text", "text": "äöü ß €", "fontFamily": "Inter", "fontSize": 16, "color": "#FFFFFF80",
         "x": 6, "y": 95},
    ], assets=ASSETS),
    "groups-nested": comp([
        {"id": "outer", "type": "group", "x": 80, "y": 60,
         "animations": [{"property": "rotation", "keyframes": kf((0, 0), (1, 90), easing="easeInOutCubic")}],
         "children": [
             rect("o1", x=-30, y=-30, color="#E11D48"),
             {"id": "inner", "type": "group", "x": 20, "y": 0, "scale": 0.5, "start": 0.3, "children": [
                 rect("i1", width=40, height=40, color="#22C55E"),
                 rect("i2", x=40, y=40, width=20, height=20, color="#38BDF8", end=0.8),
             ]},
             {"id": "empty", "type": "group", "children": []},
         ]},
        rect("top", x=130, y=90, color="#F59E0B"),
    ]),
    "group-opacity": comp([
        {"id": "g", "type": "group", "x": 20, "y": 20,
         "animations": [{"property": "opacity", "keyframes": kf((0, 1), (1, 0.25))}],
         "children": [
             rect("a", width=60, height=40, color="#E11D48"),
             rect("b", x=30, y=20, width=60, height=40, color="#38BDF8"),
         ]},
        rect("ref-a", x=20, y=75, width=60, height=40, color="#E11D48", opacity=0.5),
        rect("ref-b", x=50, y=85, width=60, height=40, color="#38BDF8", opacity=0.5),
    ]),
    "integral-floats": comp([rect("r", x=10.0, y=10.0)], version=1.0, width=160.0, height=120.0, fps=30.0),
    "vector-shapes": comp([
        ellipse("e", x=8, y=8, width=60, height=36, color="#F59E0B"),
        rect("rr", x=80, y=8, width=70, height=36, cornerRadius=12, color="#22C55E"),
        rect("pill", x=8, y=56, width=60, height=20, cornerRadius=1000, color="#38BDF8",
             stroke={"color": "#F8FAFC", "width": 3}),
        ellipse("ring", x=80, y=52, width=36, height=36, color=None, stroke={"color": "#E11D48", "width": 6}),
        path("caps", "M0 0 H24 M0 10 H24 M0 20 H24", x=124, y=56, color=None,
             stroke={"color": "#F8FAFC", "width": 6, "cap": "round"}),
        path("joins", "M0 20 L12 0 L24 20", x=12, y=92, color=None,
             stroke={"color": "#F8FAFC", "width": 6, "join": "miter", "miterLimit": 10}),
        path("bevel", "M0 20 L12 0 L24 20", x=48, y=92, color=None,
             stroke={"color": "#F8FAFC", "width": 6, "join": "bevel"}),
        path("round", "M0 20 L12 0 L24 20", x=84, y=92, color=None,
             stroke={"color": "#F8FAFC", "width": 6, "join": "round", "cap": "square"}),
        path("curves", "M0 20 Q12 -10 24 20 C30 0 40 0 44 20", x=112, y=92, color="#7C3AED80",
             stroke={"color": "#F59E0B", "width": 2}),
    ]),
    "vector-fill-rules": comp([
        path("sq-nz", SQUARES, color="#F59E0B"),
        path("sq-eo", SQUARES, x=50, fillRule="evenodd", color="#F59E0B"),
        path("star-nz", STAR, y=60, color="#22C55E"),
        path("star-eo", STAR, x=60, y=60, fillRule="evenodd", color="#22C55E"),
        path("rel", "m110 10 h40 v40 h-40 z m10 10 v20 h20 v-20 z", color="#38BDF8"),
    ]),
    "vector-gradients": comp([
        rect("lin", x=0, y=0, width=160, height=30, color=None,
             fill=linear([0, 0], [160, 0], (0, "#000000"), (1, "#FFFFFF"))),
        rect("hard", x=0, y=30, width=160, height=30, color=None,
             fill=linear([0, 0], [160, 0], (0, "#E11D48"), (0.5, "#E11D48"), (0.5, "#38BDF8"), (1, "#38BDF8"))),
        rect("alpha", x=0, y=60, width=160, height=30, color=None,
             fill=linear([0, 0], [0, 30], (0, "#FFFFFF00"), (1, "#FFFFFFFF"))),
        ellipse("rad", x=0, y=90, width=80, height=30, color=None,
                fill=radial([40, 15], 30, (0, "#F59E0B"), (0.6, "#E11D48"), (1, "#101029"))),
        path("path-grad", STAR, x=100, y=84, scale=0.6, color=None,
             fill=linear([5, 4], [55, 52], (0, "#22C55E"), (1, "#7C3AED")),
             stroke={"color": "#F8FAFC", "width": 1.5}),
    ]),
    "vector-transforms": comp([
        path("spin", STAR, x=40, y=60, anchor="center", color="#F59E0B",
             animations=[{"property": "rotation", "keyframes": kf((0, 0), (1, 72), easing="easeInOutCubic")}]),
        {"id": "g", "type": "group", "x": 80, "y": 20, "opacity": 0.8, "children": [
            rect("morph", width=60, height=60, color="#22C55E",
                 stroke={"color": "#F8FAFC"},
                 animations=[
                     {"property": "cornerRadius", "keyframes": kf((0, 0), (1, 30))},
                     {"property": "strokeWidth", "keyframes": kf((0, 0), (1, 8))},
                 ]),
            ellipse("dot", x=30, y=30, width=16, height=16, anchor="center", opacity=0.5, color="#E11D48",
                    stroke={"color": "#38BDF8", "width": 6},
                    animations=[{"property": "scale", "keyframes": kf((0, 1), (1, 2))}]),
        ]},
    ]),
    "svg-asset": comp([
        svg_layer("contain", x=0, y=0, width=80, height=60),
        svg_layer("cover", x=80, y=0, width=80, height=60, fit="cover"),
        svg_layer("stretch", x=0, y=60, width=160, height=30, fit="stretch"),
        svg_layer("spin", x=80, y=105, width=40, height=20, anchor="center", opacity=0.7,
                  animations=[{"property": "rotation", "keyframes": kf((0, -15), (1, 15))}]),
    ], assets={"badge": ASSETS["badge"]}),
    "easing-curves": comp([
        lane("css-ease", 4, bezier(0.25, 0.1, 0.25, 1), "#F8FAFC"),
        lane("back-overshoot", 23, bezier(0.34, 1.56, 0.64, 1), "#F59E0B"),
        lane("spring-under", 42, spring(1, 200, 6), "#22C55E"),
        lane("spring-critical", 61, spring(1, 100, 20), "#38BDF8"),
        lane("spring-over", 80, spring(1, 100, 60), "#7C3AED"),
        lane("named", 99, "easeInOutCubic", "#E11D48"),
    ]),
    "scale-axes-clamp": comp([
        rect("stretch", x=40, y=60, width=40, height=40, anchor="center", color="#22C55E", scaleY=0.5,
             animations=[{"property": "scaleX", "keyframes": [{"time": 0, "value": 0.2, "easing": spring(1, 150, 5)}, {"time": 0.9, "value": 1.5}]}]),
        rect("squash", x=120, y=60, width=40, height=40, anchor="center", color="#F59E0B", scale=1.2,
             animations=[
                 {"property": "scaleY", "keyframes": [{"time": 0, "value": 1, "easing": bezier(0.5, -2, 0.5, 3)}, {"time": 1, "value": 0.1}]},
                 {"property": "opacity", "keyframes": [{"time": 0, "value": 0.2, "easing": bezier(0.2, 3, 0.6, 1)}, {"time": 0.5, "value": 1}]},
             ]),
    ]),
    # Canonical output of `repeat(yoyo, 3)` + `stagger(each 0.1)` (docs/timing-helpers.md); JSON contains no helpers.
    "helpers-yoyo-stagger": comp([
        ellipse(f"dot{i}", x=20 + 45 * i, width=20, height=20, anchor="center", color=c,
                # repeat: t_clip + k*d (d = 0.3), then stagger: + (0 + i*0.1)
                animations=[{"property": "y", "keyframes": [
                    {"time": (0 + 0 * 0.3) + (0 + i * 0.1), "value": 100, "easing": "easeOutCubic"},
                    {"time": (0.3 + 0 * 0.3) + (0 + i * 0.1), "value": 20, "easing": bezier(1 / 3, 0, 2 / 3, 0)},
                    {"time": (0.3 + 1 * 0.3) + (0 + i * 0.1), "value": 100, "easing": "easeOutCubic"},
                    {"time": (0.3 + 2 * 0.3) + (0 + i * 0.1), "value": 20}]}])
        for i, c in enumerate(["#F59E0B", "#22C55E", "#38BDF8"])
    ]),
    "compositing-blend": comp([
        rect("ramp", width=160, height=120, color=None, fill=linear([0, 0], [160, 0], (0, "#1E293B"), (1, "#F8FAFC"))),
        ellipse("normal", x=10, y=10, width=60, height=60, color="#E11D48", opacity=0.7),
        ellipse("multiply", x=50, y=10, width=60, height=60, color="#F59E0B", blendMode="multiply"),
        ellipse("screen", x=30, y=50, width=60, height=60, color="#38BDF8", blendMode="screen"),
        ellipse("add", x=80, y=50, width=60, height=60, color="#22C55E80", blendMode="add"),
        {"id": "g", "type": "group", "x": 110, "y": 5, "blendMode": "multiply", "opacity": 0.8, "children": [
            rect("ga", width=30, height=30, color="#7C3AED"),
            rect("gb", x=15, y=15, width=30, height=30, color="#F59E0B", opacity=0.5),
        ]},
    ]),
    "compositing-clip-mask": comp([
        rect("bg-stripes", width=160, height=120, color="#334155"),
        {"id": "clipped", "type": "group", "x": 10, "y": 10, "clipPath": {"d": STAR}, "children": [
            rect("c1", width=60, height=30, color="#F59E0B"),
            rect("c2", y=30, width=60, height=30, color="#E11D48"),
        ]},
        {"id": "masked", "type": "group", "x": 80, "y": 10, "opacity": 0.9,
         "mask": {"d": "M0 0 H70 V70 H0 Z M15 15 V55 H55 V15 Z", "fillRule": "evenodd", "opacity": 0.8},
         "children": [rect("m1", width=70, height=70, color=None, fill=linear([0, 0], [70, 70], (0, "#22C55E"), (1, "#38BDF8")))],
         "animations": [{"property": "rotation", "keyframes": kf((0, 0), (1, 20))}]},
        {"id": "both", "type": "group", "x": 20, "y": 75, "clipPath": {"d": "M0 0 H120 V40 H0 Z"},
         "mask": {"d": "M0 20 Q60 -20 120 20 Q60 60 0 20 Z"},
         "children": [rect("b1", width=120, height=40, color="#F8FAFC"), ellipse("b2", x=40, y=0, width=40, height=40, color="#7C3AED")]},
    ]),
    "compositing-effects": comp([
        rect("card", x=10, y=10, width=60, height=40, cornerRadius=8, color="#F8FAFC",
             effects=[{"type": "shadow", "dx": 4, "dy": 6, "sigma": 4, "color": "#00000099"}]),
        ellipse("glow", x=95, y=15, width=40, height=40, color="#F59E0B",
                effects=[{"type": "blur"}],
                animations=[{"property": "effects[0].sigma", "keyframes": kf((0, 0), (1, 8))}]),
        {"id": "g", "type": "group", "x": 20, "y": 65, "opacity": 0.6,
         "effects": [{"type": "shadow", "dx": 0, "dy": 0, "sigma": 6, "color": "#38BDF8"}, {"type": "blur", "sigma": 1}],
         "children": [rect("ga", width=40, height=40, color="#E11D48"), ellipse("gb", x=25, y=10, width=40, height=40, color="#22C55E")]},
        path("stroke-shadow", "M100 70 L140 110 L100 110 Z", color=None, stroke={"color": "#F8FAFC", "width": 3},
             effects=[{"type": "shadow", "dx": -4, "dy": 0, "sigma": 0, "color": "#E11D48"}]),
    ]),
    "compositing-order": comp([
        rect("bg", width=160, height=120, color="#0F172A"),
        # clip → effects → mask → opacity → blend, all on one group
        {"id": "all", "type": "group", "x": 10, "y": 10, "opacity": 0.85, "blendMode": "screen",
         "clipPath": {"d": "M0 0 H140 V100 H0 Z"},
         "effects": [{"type": "shadow", "dx": 6, "dy": 6, "sigma": 3, "color": "#7C3AEDCC"}, {"type": "blur", "sigma": 1.5}],
         "mask": {"d": "M0 0 H140 V100 H0 Z M50 30 H90 V70 H50 Z", "fillRule": "evenodd"},
         "children": [
             ellipse("a", x=-20, y=-20, width=80, height=80, color="#E11D48", opacity=0.6),
             ellipse("b", x=40, y=10, width=80, height=80, color="#22C55E", opacity=0.6),
             ellipse("c", x=90, y=40, width=80, height=80, color="#38BDF8", opacity=0.6),
         ]},
    ]),
}

VALID.update({
    "typography-ligatures-marks": comp([
        # "ffi"/"fi" ligate in Noto Sans; e+U+0301 composes; q+U+0301 keeps a separate mark glyph
        text("lig", "office affine", size=22, x=8, y=8),
        text("marks", "e\u0301 q\u0301 n\u0303 a\u0323\u0302", size=22, x=8, y=44),
        text("inter", "Inter: fi ffi", family="Inter", size=18, x=8, y=84, color="#A5B4FC"),
    ], assets=TYPO_ASSETS),
    "typography-rtl": comp([
        text("ar", "مرحبا بالعالم", family="Noto Sans Arabic", size=22, x=8, y=4, maxWidth=144, align="right"),
        text("he", "שלום עולם 123", family="Noto Sans Hebrew", size=20, x=8, y=46, maxWidth=144, direction="auto", fallbackFamilies=["Noto Sans"]),
        text("mixed", "Hi שלום!", family="Inter", size=18, x=8, y=84, fallbackFamilies=["Noto Sans Hebrew"], color="#FDE68A"),
    ], assets=TYPO_ASSETS),
    "typography-multiline": comp([
        rect("box", x=10, y=6, width=140, height=108, color="#1E293B"),
        text("l", "Left aligned\nsecond line", size=11, x=10, y=8, maxWidth=140, lineHeight=14),
        text("c", "Centered text wraps inside the box", size=11, x=10, y=42, maxWidth=140, lineHeight=14, align="center", color="#7DD3FC"),
        text("r", "Right\naligned", size=11, x=10, y=80, maxWidth=140, lineHeight=14, align="right", color="#FCA5A5"),
    ], assets=TYPO_ASSETS),
    "typography-clusters": comp([
        text("kin", "office motion", size=24, x=80, y=60, anchor="center",
             clusterAnimation={"stagger": 0.05, "animations": [
                 {"property": "opacity", "keyframes": kf((0, 0), (0.3, 1))},
                 {"property": "y", "keyframes": kf((0, 18), (0.4, 0), easing="easeOutCubic")},
                 {"property": "scale", "keyframes": kf((0, 0.4), (0.4, 1), easing=bezier(0.34, 1.56, 0.64, 1))},
                 {"property": "rotation", "keyframes": kf((0, -30), (0.4, 0), easing="easeOutCubic")},
             ]}),
        text("rtl", "سلام", family="Noto Sans Arabic", size=20, x=80, y=100, anchor="center",
             clusterAnimation={"stagger": 0.1, "animations": [{"property": "opacity", "keyframes": kf((0, 0), (0.2, 1))}]}),
    ], assets=TYPO_ASSETS),
})

AUDIO_ASSETS = {"tone": {"type": "audio", "src": "assets/tone.wav"}}

VALID.update({
    # Audio is mixed by the encoder; frames are unaffected (see docs/USAGE.md "Audio").
    "audio-tracks": comp([
        rect("bar", x=10, y=50, width=140, height=20, color="#0EA5E9",
             animations=[{"property": "scaleX", "keyframes": kf((0, 0.1), (1, 1), easing="easeOutCubic")}]),
    ], assets=AUDIO_ASSETS, audio=[
        {"asset": "tone"},
        {"asset": "tone", "start": 0.5, "trimStart": 0.1, "duration": 0.25, "gainDb": -6},
    ]),
})


def ctrack(prop, *pairs, easing=None):
    return {"property": prop, "keyframes": kf(*pairs, easing=easing)}


# P2.1: color animation (solid fill, stroke, gradient stops, text).
VALID.update({
    "color-animation": comp([
        rect("solid", x=8, y=8, width=64, height=40,
             animations=[ctrack("color", (0, "#E11D48"), (1, "#38BDF8"), easing="easeInOutCubic")]),
        ellipse("ring", x=88, y=8, width=64, height=40, color=None, stroke={"color": "#F8FAFC", "width": 4},
                animations=[ctrack("strokeColor", (0, "#F59E0B"), (0.8, "#22C55E40"))]),
        rect("grad", x=8, y=56, width=144, height=24, color=None,
             fill=linear([0, 0], [144, 0], (0, "#000000"), (1, "#FFFFFF")),
             animations=[ctrack("stops[0].color", (0, "#7C3AED"), (1, "#F59E0B")),
                         ctrack("stops[1].color", (0, "#22C55E"), (1, "#E11D48"), easing=bezier(0.3, 1.6, 0.6, 1))]),
        text("label", "Color", y=88, animations=[ctrack("color", (0, "#F8FAFC"), (1, "#F59E0B80"))]),
    ], assets=TYPO_ASSETS),
})
INVALID_COLOR = {
    "color-track-number-value": (comp([rect("r", animations=[ctrack("color", (0, 1))])]), "invalid", "$.layers[0].animations[0].keyframes[0].value"),
    "color-track-bad-string": (comp([rect("r", animations=[ctrack("color", (0, "red"))])]), "invalid", "$.layers[0].animations[0].keyframes[0].value"),
    "x-track-color-value": (comp([rect("r", animations=[ctrack("x", (0, "#FFFFFF"))])]), "invalid", "$.layers[0].animations[0].keyframes[0].value"),
    "stop-color-leading-zero": (comp([rect("r", color=None, fill=linear([0, 0], [20, 0], (0, "#000000"), (1, "#FFFFFF")),
                                           animations=[ctrack("stops[01].color", (0, "#FFFFFF"))])]), "parse", "$.layers[0].animations[0].property"),
    "cluster-color-track": (comp([text("t", "x", clusterAnimation={"animations": [ctrack("color", (0, "#FFFFFF"))]})], assets=TYPO_ASSETS),
                            "invalid", "$.layers[0].clusterAnimation.animations[0].property"),
}
SEMANTIC_COLOR = {
    "color-track-on-gradient": (comp([rect("r", color=None, fill=linear([0, 0], [20, 0], (0, "#000000"), (1, "#FFFFFF")),
                                           animations=[ctrack("color", (0, "#FFFFFF"))])]), "invalid", "$.layers[0].animations[0].property"),
    "stroke-color-without-stroke": (comp([rect("r", animations=[ctrack("strokeColor", (0, "#FFFFFF"))])]), "invalid", "$.layers[0].animations[0].property"),
    "stop-color-out-of-range": (comp([rect("r", color=None, fill=linear([0, 0], [20, 0], (0, "#000000"), (1, "#FFFFFF")),
                                           animations=[ctrack("stops[2].color", (0, "#FFFFFF"))])]), "invalid", "$.layers[0].animations[0].property"),
    "color-track-on-image": (comp([{"id": "i", "type": "image", "asset": "photo", "width": 10, "height": 10,
                                    "animations": [ctrack("color", (0, "#FFFFFF"))]}], assets=ASSETS), "invalid", "$.layers[0].animations[0].property"),
}


# P2.2: stroke trim (draw-on, static trims, offset wrap, multi-contour).
WAVE = "M8 20 C28 0 48 40 68 20 C88 0 108 40 128 20 L152 20"
VALID.update({
    "trim-paths": comp([
        path("draw-on", WAVE, color=None, stroke={"color": "#38BDF8", "width": 3, "cap": "round", "join": "round"},
             animations=[ctrack("trimEnd", (0, 0), (1, 1), easing="easeInOutCubic")]),
        ellipse("spinner", x=8, y=44, width=40, height=40, color=None,
                stroke={"color": "#F59E0B", "width": 4, "cap": "round", "trimEnd": 0.3},
                animations=[ctrack("trimOffset", (0, 0), (1, 1))]),
        rect("half", x=60, y=44, width=40, height=40, color="#1E293B",
             stroke={"color": "#22C55E", "width": 3, "trimStart": 0.25, "trimEnd": 0.75}),
        rect("wrap", x=112, y=44, width=40, height=40, cornerRadius=10, color=None,
             stroke={"color": "#E11D48", "width": 3, "trimEnd": 0.4, "trimOffset": 0.8}),
        path("contours", SQUARES, x=50, y=72, scale=0.6, color=None, stroke={"color": "#F8FAFC", "width": 2},
             animations=[ctrack("trimStart", (0, 0), (1, 0.5)), ctrack("trimEnd", (0, 0.5), (1, 1))]),
    ]),
})
INVALID_TRIM = {
    "trim-end-above-one": (comp([path("p", WAVE, color=None, stroke={"color": "#FFFFFF", "trimEnd": 1.5})]), "invalid", "$.layers[0].stroke.trimEnd"),
    "trim-track-value-above-one": (comp([path("p", WAVE, color=None, stroke={"color": "#FFFFFF"},
                                             animations=[ctrack("trimStart", (0, 0), (1, 2))])]), "invalid", "$.layers[0].animations[0].keyframes[1].value"),
    "trim-in-cluster": (comp([text("t", "x", clusterAnimation={"animations": [ctrack("trimEnd", (0, 1))]})], assets=TYPO_ASSETS),
                        "invalid", "$.layers[0].clusterAnimation.animations[0].property"),
}
SEMANTIC_TRIM = {
    "trim-without-stroke": (comp([path("p", WAVE, animations=[ctrack("trimEnd", (0, 0), (1, 1))])]), "invalid", "$.layers[0].animations[0].property"),
    "trim-static-and-track": (comp([path("p", WAVE, color=None, stroke={"color": "#FFFFFF", "trimEnd": 0.5},
                                        animations=[ctrack("trimEnd", (0, 0), (1, 1))])]), "invalid", "$.layers[0].stroke.trimEnd"),
}
# P2.3: motion blur (fast move, spin, static no-op, group with nested blur).
VALID.update({
    "motion-blur": comp([
        rect("fast", y=8, width=20, height=20, color="#38BDF8", motionBlur={"samples": 8, "shutter": 0.5},
             animations=[ctrack("x", (0, 0), (1, 140))]),
        path("spin", STAR, x=40, y=70, anchor="center", color="#F59E0B", motionBlur={"samples": 16, "shutter": 1},
             animations=[ctrack("rotation", (0, 0), (1, 720))]),
        ellipse("still", x=110, y=40, width=24, height=24, color="#22C55E", motionBlur={}),
        {"id": "g", "type": "group", "x": 80, "motionBlur": {"samples": 4},
         "animations": [ctrack("y", (0, 76), (1, 96))],
         "children": [rect("inner", width=24, height=12, color="#E11D48", motionBlur={"samples": 32},
                           animations=[ctrack("x", (0, 0), (1, 50))])]},
    ]),
})
INVALID_TRIM.update({
    "motion-blur-one-sample": (comp([rect("r", motionBlur={"samples": 1})]), "invalid", "$.layers[0].motionBlur.samples"),
    "motion-blur-too-many-samples": (comp([rect("r", motionBlur={"samples": 64})]), "invalid", "$.layers[0].motionBlur.samples"),
    "motion-blur-shutter-above-one": (comp([rect("r", motionBlur={"shutter": 2})]), "invalid", "$.layers[0].motionBlur.shutter"),
    "motion-blur-unknown-field": (comp([rect("r", motionBlur={"angle": 180})]), "parse", "$.layers[0].motionBlur.angle"),
})
INVALID_COLOR.update(INVALID_TRIM)
SEMANTIC_COLOR.update(SEMANTIC_TRIM)


def tone_wav():
    """Deterministic 0.5 s, 48 kHz mono 16-bit 440 Hz tone (fixture asset)."""
    import io, math, struct, wave
    buf = io.BytesIO()
    with wave.open(buf, "wb") as w:
        w.setnchannels(1)
        w.setsampwidth(2)
        w.setframerate(48000)
        w.writeframes(b"".join(struct.pack("<h", round(8000 * math.sin(2 * math.pi * 440 * i / 48000))) for i in range(24000)))
    return buf.getvalue()


CLIP_W, CLIP_H, CLIP_FRAMES, CLIP_FPS = 32, 24, 12, 12


def clip_frame(i):
    """Frame i of the video fixture as top-down RGBA rows: a horizontal
    gradient tinted by i and a 6x6 white block at x = 2i (marks the index)."""
    rows = []
    for y in range(CLIP_H):
        row = bytearray()
        for x in range(CLIP_W):
            if 2 * i <= x < 2 * i + 6 and 9 <= y < 15:
                row += bytes((255, 255, 255, 255))
            else:
                row += bytes((x * 8, 40 + i * 16, 200 - y * 6, 255))
        rows.append(bytes(row))
    return rows


def clip_avi():
    """Uncompressed 32-bit AVI (BI_RGB, bottom-up BGRA rows): decoding to RGBA
    involves no YUV conversion, so frames are exact on every FFmpeg build."""
    import struct
    def chunk(fourcc, data):
        pad = b"\0" if len(data) % 2 else b""
        return fourcc + struct.pack("<I", len(data)) + data + pad
    def lst(kind, data):
        return chunk(b"LIST", kind + data)
    size = CLIP_W * CLIP_H * 4
    frames = []
    for i in range(CLIP_FRAMES):
        bgra = b"".join(bytes(r[x + 2] if c == 0 else r[x] if c == 2 else r[x + c] for x in range(0, len(r), 4) for c in range(4))
                        for r in reversed(clip_frame(i)))
        frames.append(bgra)
    avih = struct.pack("<10I4I", 1_000_000 // CLIP_FPS, size * CLIP_FPS, 0, 0x10, CLIP_FRAMES, 0, 1, size,
                       CLIP_W, CLIP_H, 0, 0, 0, 0)
    strh = b"vids" + b"\0\0\0\0" + struct.pack("<IHHIIIIIIiI4h", 0, 0, 0, 0, 1, CLIP_FPS, 0, CLIP_FRAMES, size, -1, 0,
                                             0, 0, CLIP_W, CLIP_H)
    strf = struct.pack("<IiiHHIIiiII", 40, CLIP_W, CLIP_H, 1, 32, 0, size, 0, 0, 0, 0)
    hdrl = lst(b"hdrl", chunk(b"avih", avih) + lst(b"strl", chunk(b"strh", strh) + chunk(b"strf", strf)))
    movi_chunks, index, offset = b"", b"", 4
    for f in frames:
        c = chunk(b"00db", f)
        index += b"00db" + struct.pack("<III", 0x10, offset, len(f))
        movi_chunks += c
        offset += len(c)
    body = b"AVI " + hdrl + lst(b"movi", movi_chunks) + chunk(b"idx1", index)
    return b"RIFF" + struct.pack("<I", len(body)) + body


VIDEO_ASSETS = {"clip": {"type": "video", "src": "assets/clip.avi"}}
VALID.update({
    "video-layer": comp([
        {"id": "plain", "type": "video", "asset": "clip", "x": 4, "y": 4, "width": 64, "height": 48, "fit": "stretch"},
        {"id": "late", "type": "video", "asset": "clip", "x": 76, "y": 4, "width": 64, "height": 48, "start": 0.5,
         "sourceStart": 0.25, "fit": "stretch"},
        {"id": "looped", "type": "video", "asset": "clip", "x": 4, "y": 60, "width": 80, "height": 40, "loop": True, "sourceStart": 0.5,
         "fit": "cover", "rotation": -6},
        {"id": "held", "type": "video", "asset": "clip", "x": 96, "y": 64, "width": 48, "height": 36, "sourceStart": 2,
         "opacity": 0.7},
    ], assets=VIDEO_ASSETS),
})

INVALID_VIDEO = {
    "video-missing-asset": (comp([{"id": "v", "type": "video", "width": 10, "height": 10}], assets=VIDEO_ASSETS), "invalid", "$.layers[0]"),
    "video-source-start-negative": (comp([{"id": "v", "type": "video", "asset": "clip", "width": 10, "height": 10, "sourceStart": -1}],
                                         assets=VIDEO_ASSETS), "invalid", "$.layers[0].sourceStart"),
    "loop-on-rect": (comp([rect("r", loop=True)]), "invalid", "$.layers[0].loop"),
    "video-asset-family": (comp([], assets={"clip": {"type": "video", "src": "assets/clip.avi", "family": "x"}}), "invalid", "$.assets.clip.family"),
}
SEMANTIC_VIDEO = {
    "video-uses-image-asset": (comp([{"id": "v", "type": "video", "asset": "photo", "width": 10, "height": 10}], assets=ASSETS),
                               "invalid", "$.layers[0].asset"),
    "video-missing-file": (comp([], assets={"clip": {"type": "video", "src": "assets/missing.mp4"}}), "asset", "$.assets.clip.src"),
}

# P2.5: path following and seeded particles.
ARC = "M20 100 C40 20 120 20 140 100"
VALID.update({
    "motion-path": comp([
        path("guide", ARC, color=None, stroke={"color": "#334155", "width": 1}),
        path("arrow", "M-8 -5 L8 0 L-8 5 Z", color="#F59E0B", motionPath={"d": ARC, "autoOrient": True},
             animations=[ctrack("motionProgress", (0, 0), (1, 1), easing="easeInOutCubic")]),
        ellipse("dot", width=8, height=8, anchor="center", color="#38BDF8", motionPath={"d": ARC, "progress": 0.5}),
        {"id": "g", "type": "group", "motionPath": {"d": "M10 10 H150"},
         "animations": [ctrack("motionProgress", (0, 0), (1, 1))],
         "children": [rect("box", width=10, height=10, color="#22C55E", motionPath={"d": "M0 0 V20", "progress": 1})]},
    ]),
    "particles": comp([
        {"id": "fountain", "type": "particles", "x": 80, "y": 110,
         "particles": {"count": 300, "seed": 3, "emitDuration": 1, "emitter": {"x": -6, "width": 12},
                       "lifetime": [0.5, 1], "speed": [60, 110], "direction": [-110, -70], "gravity": [0, 160],
                       "size": [2, 5], "colors": ["#38BDF8", "#F8FAFC", "#7C3AED"], "fadeOut": 0.4}},
        {"id": "burst", "type": "particles", "x": 40, "y": 40, "motionBlur": {"samples": 6},
         "particles": {"count": 40, "seed": 9, "emitStart": 0.2, "emitDuration": 0, "lifetime": [0.6, 0.8],
                       "speed": [40, 90], "size": [3, 6], "spin": [-360, 360], "shape": "square",
                       "colors": ["#F59E0B", "#E11D48"]}},
    ]),
})
INVALID_P25 = {
    "motion-progress-above-one": (comp([rect("r", motionPath={"d": ARC, "progress": 1.5})]), "invalid", "$.layers[0].motionPath.progress"),
    "motion-path-unknown-field": (comp([rect("r", motionPath={"d": ARC, "speed": 1})]), "parse", "$.layers[0].motionPath.speed"),
    "particles-count-zero": (comp([{"id": "p", "type": "particles", "particles": {"count": 0}}]), "invalid", "$.layers[0].particles.count"),
    "particles-too-many": (comp([{"id": "p", "type": "particles", "particles": {"count": 20000}}]), "invalid", "$.layers[0].particles.count"),
    "particles-missing": (comp([{"id": "p", "type": "particles"}]), "invalid", "$.layers[0]"),
    "particles-no-colors": (comp([{"id": "p", "type": "particles", "particles": {"count": 5, "colors": []}}]), "invalid", "$.layers[0].particles.colors"),
    "particles-unknown-field": (comp([{"id": "p", "type": "particles", "particles": {"count": 5, "mass": 1}}]), "parse", "$.layers[0].particles.mass"),
    "particles-width": (comp([{"id": "p", "type": "particles", "width": 10, "particles": {"count": 5}}]), "invalid", "$.layers[0].width"),
}
SEMANTIC_P25 = {
    "motion-progress-without-path": (comp([rect("r", animations=[ctrack("motionProgress", (0, 0), (1, 1))])]), "invalid", "$.layers[0].animations[0].property"),
    "motion-path-bad-d": (comp([rect("r", motionPath={"d": "M0 0 B5 5"})]), "invalid", "$.layers[0].motionPath.d"),
    "motion-progress-static-and-track": (comp([rect("r", motionPath={"d": ARC, "progress": 0.5}, animations=[ctrack("motionProgress", (0, 0), (1, 1))])]),
                                         "invalid", "$.layers[0].motionPath.progress"),
    "particles-lifetime-min-above-max": (comp([{"id": "p", "type": "particles", "particles": {"count": 5, "lifetime": [2, 1]}}]),
                                         "invalid", "$.layers[0].particles.lifetime"),
}

# blurQuality "fast" (ADR 0017): large blur, shadow and a small exact blur.
def blur_scene(**over):
    return comp([
        rect("card", x=30, y=25, width=60, height=50, cornerRadius=8, color="#38BDF8",
             effects=[{"type": "shadow", "dx": 4, "dy": 8, "sigma": 12, "color": "#000000B0"}]),
        ellipse("glow", x=110, y=60, width=50, height=50, anchor="center", color="#F472B6",
                effects=[{"type": "blur"}],
                animations=[ctrack("effects[0].sigma", (0, 6), (1, 30))]),
        rect("soft", x=20, y=90, width=120, height=8, color="#FBBF24", effects=[{"type": "blur", "sigma": 2}]),
    ], **over)


VALID["blur-fast"] = blur_scene(blurQuality="fast")

# Group A: negative scale mirrors about the anchor.
ARROW = "M0 0 L30 0 L30 7 L8 7 L8 20 L0 20 Z"  # asymmetric on both axes
VALID["mirror"] = comp([
    path("right", ARROW, x=20, y=10, color="#22C55E"),
    path("left", ARROW, x=130, y=10, scaleX=-1, color="#F59E0B"),
    {"id": "g", "type": "group", "x": 80, "y": 60, "scaleY": -1, "children": [
        path("up", ARROW, x=-15, y=0, color="#38BDF8")]},
    path("flip", ARROW, x=80, y=95, anchor="center", color="#F472B6",
         animations=[ctrack("scaleY", (0, 1), (1, -1), easing="easeInOutCubic")]),
])

# Group A: arcs, smooth cubics/quads, and an SVG asset with arcs.
VALID["path-arcs"] = comp([
    path("pie", "M40 40 L40 12 A28 28 0 1 1 12 40 Z", color="#38BDF8"),
    path("wave", "M84 30 C92 10 104 10 108 30 S124 50 132 30 S148 10 152 30", color=None,
         stroke={"color": "#F472B6", "width": 3}),
    path("zig", "M84 60 Q94 44 104 60 T124 60 T144 60", color=None, stroke={"color": "#A3E635", "width": 3}),
    path("pill", "m20 90 h40 a10 10 0 0 1 0 20 h-40 a10 10 0 0 1 0 -20 z", color="#7C3AED",
         animations=[ctrack("x", (0, 0), (1, 20))]),
    svg_layer("arcsvg", asset="arc", x=100, y=78, width=40, height=40),
], assets={"arc": {"type": "svg", "src": "assets/arc.svg"}})

# Group A: dashed strokes (static, marching, odd list, with trim, on shapes).
VALID["dash"] = comp([
    path("line", "M10 15 H150", color=None, stroke={"color": "#F8FAFC", "width": 3, "dash": [12, 6]}),
    path("march", "M10 35 H150", color=None, stroke={"color": "#38BDF8", "width": 3, "dash": [10, 8], "cap": "round"},
         animations=[ctrack("dashOffset", (0, 0), (1, -36))]),
    path("odd", "M10 55 H150", color=None, stroke={"color": "#A3E635", "width": 2, "dash": [4, 2, 10]}),
    path("trimmed", "M10 75 C50 55 110 95 150 75", color=None,
         stroke={"color": "#F472B6", "width": 3, "dash": [8, 5]},
         animations=[ctrack("trimEnd", (0, 0.2), (1, 1))]),
    ellipse("ring", x=40, y=100, width=30, height=30, anchor="center", color=None,
            stroke={"color": "#F59E0B", "width": 3, "dash": [6, 4], "dashOffset": 3}),
    rect("box", x=90, y=88, width=50, height=24, cornerRadius=6, color="#1E293B",
         stroke={"color": "#7C3AED", "width": 2, "dash": [5, 3]}),
])

# Group A: elliptical radial gradients.
def radial(center, radius, stops):
    return {"type": "radial", "center": center, "radius": radius,
            "stops": [{"offset": o, "color": c} for o, c in stops]}


VALID["radial-ellipse"] = comp([
    rect("wide", x=5, y=10, width=150, height=50, color=None,
         fill=radial([75, 25], [75, 25], [(0, "#FDE68A"), (0.6, "#F59E0B"), (1, "#101029")])),
    rect("tall", x=10, y=65, width=60, height=50, color=None,
         fill=radial([30, 25], [12, 25], [(0, "#E0F2FE"), (1, "#1E3A8A")])),
    ellipse("circle", x=90, y=65, width=50, height=50, color=None,
            fill=radial([25, 25], 25, [(0, "#F472B6"), (1, "#4C1D95")]),
            animations=[ctrack("stops[0].color", (0, "#F472B6"), (1, "#FFFFFF"))]),
])

# Group B: rich text runs (karaoke opacity, accent color, size, italic), and
# layer-level letterSpacing / synthetic italic.
def rich(id, runs, **kw):
    return layer({"id": id, "type": "text", "runs": runs, "fontFamily": "Inter", "fontSize": 16,
                  "color": "#F8FAFC"}, kw)


VALID["rich-text"] = comp([
    rich("karaoke", [{"text": "Pernah "}, {"text": "dengar ", "color": "#FFB547"}, {"text": "bisikan?", "fontStyle": "italic"}],
         x=6, y=8, fontSize=13, animations=[
             ctrack("runs[1].opacity", (0, 0.3), (0.5, 1)),
             ctrack("runs[2].opacity", (0.4, 0.3), (0.9, 1)),
             ctrack("runs[1].color", (0, "#FFB547"), (1, "#4C7DFF")),
         ]),
    rich("sizes", [{"text": "Big ", "fontSize": 26, "fontFamily": "Noto Sans"}, {"text": "small", "fontSize": 12, "opacity": 0.6}],
         x=6, y=34),
    text("spaced", "RUMAH", family="Inter", size=13, x=6, y=72, letterSpacing=5),
    text("slant", "kenangan", family="Inter", size=18, x=6, y=92, fontStyle="italic", color="#A5B4FC"),
    rich("wrap", [{"text": "wrapped "}, {"text": "accent ", "color": "#4C7DFF"}, {"text": "words here"}],
         x=98, y=40, maxWidth=58, fontSize=11, lineHeight=13),
], assets=TYPO_ASSETS)

# Group C: transparent background (anti-aliased edges keep partial alpha).
VALID["transparent"] = comp([
    ellipse("dot", x=10, y=10, width=60, height=60, color="#FF8800", opacity=0.75),
    rect("bar", x=40, y=60, width=80, height=20, color="#4C7DFF"),
], background="transparent")

# Group C: card flip and a door opening (rotationY + perspective).
VALID["rotation-y"] = comp([
    {"id": "card", "type": "group", "x": 45, "y": 60, "perspective": 300,
     "animations": [{"property": "rotationY", "keyframes": kf((0, 0), (1.2, 180))}],
     "children": [
        rect("front", x=-30, y=-40, width=60, height=80, color="#4C7DFF", cornerRadius=6),
        text("label", "R", family="Inter", size=40, x=-12, y=-26),
    ]},
    rect("door", x=95, y=20, width=50, height=80, color="#FFB547", rotationY=55, perspective=200,
         stroke={"color": "#7C2D12", "width": 3}),
], assets=TYPO_ASSETS)

# Group C: pattern fills (svg tile drifting, image tile, inside a path).
PATTERN_ASSETS = {"tile": {"type": "svg", "src": "assets/tile.svg"}, "logo": ASSETS["logo"]}
VALID["pattern"] = comp([
    rect("wall", x=4, y=4, width=72, height=72, color=None, cornerRadius=8,
         fill={"type": "pattern", "tile": "tile", "size": [12, 12]},
         animations=[ctrack("patternX", (0, 0), (1, 12)), ctrack("patternY", (0, 0), (1, 6))]),
    ellipse("logos", x=84, y=4, width=72, height=72, color=None,
            fill={"type": "pattern", "tile": "logo", "size": [16, 16], "offset": [4, 4]}),
    path("stripe", "M8 84 L152 84 L144 116 L16 116 Z", color=None,
         fill={"type": "pattern", "tile": "tile", "size": [8, 8]}, stroke={"color": "#F8FAFC", "width": 1}),
], assets=PATTERN_ASSETS)

# Group C: symbols. A figure defined once; two instances (one starts 0.5 s
# later, mirrored, recolored, with the hat hidden) and a nested badge symbol.
FIGURE = {"id": "fig", "type": "group", "children": [
    rect("body", x=-10, y=0, width=20, height=34, color="#4C7DFF", cornerRadius=6),
    ellipse("head", x=-9, y=-20, width=18, height=18, color="#FFD7B5"),
    rect("hat", x=-11, y=-26, width=22, height=7, color="#7C2D12"),
    rect("arm", x=8, y=4, width=18, height=5, color="#4C7DFF",
         animations=[ctrack("rotation", (0, 0), (0.4, -60), (0.8, 0))]),
    {"id": "tag", "type": "use", "symbol": "badge", "x": -6, "y": 10},
]}
BADGE = {"id": "b", "type": "group", "children": [ellipse("dot", width=12, height=12, color="#F59E0B")]}
VALID["symbols"] = comp([
    {"id": "a", "type": "use", "symbol": "figure", "x": 40, "y": 50},
    {"id": "b2", "type": "use", "symbol": "figure", "x": 110, "y": 50, "scaleX": -1, "start": 0.5,
     "overrides": {"body": {"color": "#22C55E"}, "hat": {"visible": False}, "tag/dot": {"opacity": 0.4}}},
], symbols={"figure": FIGURE, "badge": BADGE})

# name -> (composition, rust_kind, rust_path)
INVALID = {
    "audio-unknown-field": (comp([], assets=AUDIO_ASSETS, audio=[{"asset": "tone", "loop": True}]), "parse", "$.audio[0].loop"),
    "audio-gain-too-high": (comp([], assets=AUDIO_ASSETS, audio=[{"asset": "tone", "gainDb": 30}]), "invalid", "$.audio[0].gainDb"),
    "audio-start-negative": (comp([], assets=AUDIO_ASSETS, audio=[{"asset": "tone", "start": -1}]), "invalid", "$.audio[0].start"),
    "audio-duration-zero": (comp([], assets=AUDIO_ASSETS, audio=[{"asset": "tone", "duration": 0}]), "invalid", "$.audio[0].duration"),
    "audio-asset-family": (comp([], assets={"tone": {"type": "audio", "src": "assets/tone.wav", "family": "x"}}), "invalid", "$.assets.tone.family"),
    "audio-too-many-tracks": (comp([], assets=AUDIO_ASSETS, audio=[{"asset": "tone"}] * 65), "invalid", "$.audio"),
    "audio-fade-negative": (comp([], assets=AUDIO_ASSETS, audio=[{"asset": "tone", "fadeIn": -0.1}]), "invalid", "$.audio[0].fadeIn"),
    "text-align-justify": (comp([text("t", "x", align="justify")], assets=TYPO_ASSETS), "parse", "$.layers[0].align"),
    "text-direction-ttb": (comp([text("t", "x", direction="ttb")], assets=TYPO_ASSETS), "parse", "$.layers[0].direction"),
    "text-max-width-zero": (comp([text("t", "x", maxWidth=0)], assets=TYPO_ASSETS), "invalid", "$.layers[0].maxWidth"),
    "text-line-height-negative": (comp([text("t", "x", lineHeight=-4)], assets=TYPO_ASSETS), "invalid", "$.layers[0].lineHeight"),
    "text-fallback-too-many": (comp([text("t", "x", fallbackFamilies=["Inter"] * 9)], assets=TYPO_ASSETS), "invalid", "$.layers[0].fallbackFamilies"),
    "cluster-on-rect": (comp([rect("r", clusterAnimation={"animations": [{"property": "x", "keyframes": kf((0, 0))}]})]), "invalid", "$.layers[0].clusterAnimation"),
    "cluster-property-corner": (comp([text("t", "x", clusterAnimation={"animations": [{"property": "cornerRadius", "keyframes": kf((0, 0))}]})], assets=TYPO_ASSETS), "invalid", "$.layers[0].clusterAnimation.animations[0].property"),
    "cluster-stagger-negative": (comp([text("t", "x", clusterAnimation={"stagger": -1, "animations": [{"property": "x", "keyframes": kf((0, 0))}]})], assets=TYPO_ASSETS), "invalid", "$.layers[0].clusterAnimation.stagger"),
    "cluster-no-tracks": (comp([text("t", "x", clusterAnimation={"animations": []})], assets=TYPO_ASSETS), "invalid", "$.layers[0].clusterAnimation.animations"),
    "cluster-unknown-field": (comp([text("t", "x", clusterAnimation={"animations": [{"property": "x", "keyframes": kf((0, 0))}], "loop": True})], assets=TYPO_ASSETS), "parse", "$.layers[0].clusterAnimation.loop"),
    "unknown-root-field": (comp([], bogus=1), "parse", "$.bogus"),
    "unknown-layer-field": (comp([rect("r", bogus=1)]), "parse", "$.layers[0].bogus"),
    "missing-layers": ({k: v for k, v in comp([]).items() if k != "layers"}, "parse", "$"),
    "version-2": (comp([], version=2), "invalid", "$.version"),
    "width-too-large": (comp([], width=5000), "invalid", "$.width"),
    "fps-zero": (comp([], fps=0), "invalid", "$.fps"),
    "fps-fractional": (comp([], fps=29.97), "parse", "$.fps"),
    "duration-zero": (comp([], duration=0), "invalid", "$.duration"),
    "duration-too-long": (comp([], duration=301), "invalid", "$.duration"),
    "background-translucent": (comp([], background="#10102980"), "invalid", "$.background"),
    "background-transparent-typo": (comp([], background="Transparent"), "invalid", "$.background"),
    "bad-color": (comp([rect("r", color="red")]), "invalid", "$.layers[0].color"),
    "opacity-out-of-range": (comp([rect("r", opacity=1.5)]), "invalid", "$.layers[0].opacity"),
    "scale-out-of-range": (comp([rect("r", scale=-1001)]), "invalid", "$.layers[0].scale"),
    "zero-width": (comp([rect("r", width=0)]), "invalid", "$.layers[0].width"),
    "missing-rect-width": (comp([{"id": "r", "type": "rect", "height": 10, "color": "#FFFFFF"}]), "invalid", "$.layers[0]"),
    "field-not-allowed": (comp([rect("r", asset="red")]), "invalid", "$.layers[0].asset"),
    "children-on-rect": (comp([rect("r", children=[])]), "invalid", "$.layers[0].children"),
    "anchor-on-group": (comp([{"id": "g", "type": "group", "anchor": "center", "children": []}]), "invalid", "$.layers[0].anchor"),
    "group-without-children": (comp([{"id": "g", "type": "group"}]), "invalid", "$.layers[0]"),
    "unknown-layer-type": (comp([{"id": "e", "type": "star", "width": 1, "height": 1}]), "parse", "$.layers[0].type"),
    "unknown-property": (comp([rect("r", animations=[{"property": "skewX", "keyframes": kf((0, 0))}])]), "parse", "$.layers[0].animations[0].property"),
    "unknown-easing": (comp([rect("r", animations=[{"property": "x", "keyframes": [{"time": 0, "value": 0, "easing": "bounce"}, {"time": 1, "value": 1}]}])]), "parse", "$.layers[0].animations[0].keyframes[0].easing"),
    "empty-keyframes": (comp([rect("r", animations=[{"property": "x", "keyframes": []}])]), "invalid", "$.layers[0].animations[0].keyframes"),
    "keyframe-opacity-value": (comp([rect("r", animations=[{"property": "opacity", "keyframes": kf((0, 0), (1, 2))}])]), "invalid", "$.layers[0].animations[0].keyframes[1].value"),
    "keyframe-negative-time": (comp([rect("r", animations=[{"property": "x", "keyframes": kf((-1, 0), (1, 2))}])]), "invalid", "$.layers[0].animations[0].keyframes[0].time"),
    "text-tab": (comp([{"id": "t", "type": "text", "text": "a\tb", "fontFamily": "Inter", "fontSize": 10, "color": "#FFFFFF"}], assets=ASSETS), "invalid", "$.layers[0].text"),
    "text-empty": (comp([{"id": "t", "type": "text", "text": "", "fontFamily": "Inter", "fontSize": 10, "color": "#FFFFFF"}], assets=ASSETS), "invalid", "$.layers[0].text"),
    "empty-id": (comp([rect("")]), "invalid", "$.layers[0].id"),
    "end-zero": (comp([rect("r", end=0)]), "invalid", "$.layers[0].end"),
    "nested-bad-color": (comp([{"id": "g", "type": "group", "children": [rect("c", color="#12")]}]), "invalid", "$.layers[0].children[0].color"),
    "asset-url": (comp([], assets={"x": {"type": "image", "src": "https://example.test/x.png"}}), "asset", "$.assets.x.src"),
    "asset-absolute": (comp([], assets={"x": {"type": "image", "src": "/etc/hosts"}}), "asset", "$.assets.x.src"),
    "font-without-family": (comp([], assets={"f": {"type": "font", "src": "assets/Inter-Regular.ttf"}}), "invalid", "$.assets.f.family"),
    "image-with-family": (comp([], assets={"x": {"type": "image", "src": "assets/red_40x20.png", "family": "X"}}), "invalid", "$.assets.x.family"),
    "unknown-asset-type": (comp([], assets={"v": {"type": "model3d", "src": "a.glb"}}), "parse", "$.assets.v.type"),
    "shape-color-and-fill": (comp([rect("r", fill={"type": "solid", "color": "#FFFFFF"})]), "invalid", "$.layers[0].fill"),
    "shape-without-paint": (comp([ellipse("e", color=None)]), "invalid", "$.layers[0]"),
    "gradient-one-stop": (comp([rect("r", color=None, fill=linear([0, 0], [1, 0], (0, "#000000")))]), "invalid", "$.layers[0].fill.stops"),
    "gradient-unknown-type": (comp([ellipse("e", color=None, fill={"type": "conic", "stops": []})]), "parse", "$.layers[0].fill.type"),
    "stop-offset-range": (comp([ellipse("e", color=None, fill=linear([0, 0], [1, 0], (0, "#000000"), (1.5, "#FFFFFF")))]), "invalid", "$.layers[0].fill.stops[1].offset"),
    "stroke-without-color": (comp([ellipse("e", stroke={"width": 2})]), "parse", "$.layers[0].stroke"),
    "stroke-bad-cap": (comp([ellipse("e", stroke={"color": "#FFFFFF", "cap": "arrow"})]), "parse", "$.layers[0].stroke.cap"),
    "miter-limit-below-one": (comp([ellipse("e", stroke={"color": "#FFFFFF", "miterLimit": 0.5})]), "invalid", "$.layers[0].stroke.miterLimit"),
    "negative-stroke-width": (comp([ellipse("e", stroke={"color": "#FFFFFF", "width": -1})]), "invalid", "$.layers[0].stroke.width"),
    "corner-radius-on-ellipse": (comp([ellipse("e", cornerRadius=4)]), "invalid", "$.layers[0].cornerRadius"),
    "bad-fill-rule": (comp([path("p", "M0 0 L1 1", fillRule="winding")]), "parse", "$.layers[0].fillRule"),
    "path-without-d": (comp([{"id": "p", "type": "path", "color": "#FFFFFF"}]), "invalid", "$.layers[0]"),
    "svg-layer-without-asset": (comp([{"id": "v", "type": "svg", "width": 10, "height": 10}]), "invalid", "$.layers[0]"),
    "svg-asset-with-family": (comp([], assets={"v": {"type": "svg", "src": "assets/badge.svg", "family": "X"}}), "invalid", "$.assets.v.family"),
    "bezier-x-out-of-range": (comp([rect("r", animations=[{"property": "x", "keyframes": [{"time": 0, "value": 0, "easing": bezier(1.2, 0, 0.5, 1)}, {"time": 1, "value": 1}]}])]), "invalid", "$.layers[0].animations[0].keyframes[0].easing.x1"),
    "spring-zero-mass": (comp([rect("r", animations=[{"property": "x", "keyframes": [{"time": 0, "value": 0, "easing": spring(0, 100, 10)}, {"time": 1, "value": 1}]}])]), "invalid", "$.layers[0].animations[0].keyframes[0].easing.mass"),
    "unknown-easing-type": (comp([rect("r", animations=[{"property": "x", "keyframes": [{"time": 0, "value": 0, "easing": {"type": "bounce"}}, {"time": 1, "value": 1}]}])]), "parse", "$.layers[0].animations[0].keyframes[0].easing.type"),
    "bezier-missing-control": (comp([rect("r", animations=[{"property": "x", "keyframes": [{"time": 0, "value": 0, "easing": {"type": "cubicBezier", "x1": 0, "y1": 0, "x2": 1}}, {"time": 1, "value": 1}]}])]), "parse", "$.layers[0].animations[0].keyframes[0].easing"),
    "spring-extra-field": (comp([rect("r", animations=[{"property": "x", "keyframes": [{"time": 0, "value": 0, "easing": spring(1, 100, 10) | {"velocity": 3}}, {"time": 1, "value": 1}]}])]), "parse", "$.layers[0].animations[0].keyframes[0].easing"),
    "scale-x-out-of-range": (comp([rect("r", scaleX=-1001)]), "invalid", "$.layers[0].scaleX"),
    "scale-y-track-out-of-range": (comp([rect("r", animations=[{"property": "scaleY", "keyframes": kf((0, 2000))}])]), "invalid", "$.layers[0].animations[0].keyframes[0].value"),
    "clip-path-on-rect": (comp([rect("r", clipPath={"d": "M0 0 H1 V1 Z"})]), "invalid", "$.layers[0].clipPath"),
    "mask-on-ellipse": (comp([ellipse("e", mask={"d": "M0 0 H1 V1 Z"})]), "invalid", "$.layers[0].mask"),
    "unknown-blend-mode": (comp([rect("r", blendMode="overlay")]), "parse", "$.layers[0].blendMode"),
    "unknown-effect-type": (comp([rect("r", effects=[{"type": "glow", "sigma": 1}])]), "parse", "$.layers[0].effects[0].type"),
    "blur-sigma-out-of-range": (comp([rect("r", effects=[{"type": "blur", "sigma": 200}])]), "invalid", "$.layers[0].effects[0].sigma"),
    "shadow-without-color": (comp([rect("r", effects=[{"type": "shadow", "sigma": 2}])]), "parse", "$.layers[0].effects[0]"),
    "shadow-offset-out-of-range": (comp([rect("r", effects=[{"type": "shadow", "dx": 5000, "color": "#000000"}])]), "invalid", "$.layers[0].effects[0].dx"),
    "too-many-effects": (comp([rect("r", effects=[{"type": "blur", "sigma": 1}] * 9)]), "invalid", "$.layers[0].effects"),
    "mask-opacity-out-of-range": (comp([{"id": "g", "type": "group", "children": [], "mask": {"d": "M0 0 H1 V1 Z", "opacity": 2}}]), "invalid", "$.layers[0].mask.opacity"),
    "effect-property-index-too-large": (comp([rect("r", animations=[{"property": "effects[8].sigma", "keyframes": kf((0, 1))}])]), "parse", "$.layers[0].animations[0].property"),
    "effect-property-leading-zero": (comp([rect("r", animations=[{"property": "effects[01].sigma", "keyframes": kf((0, 1))}])]), "parse", "$.layers[0].animations[0].property"),
    "effect-sigma-track-out-of-range": (comp([rect("r", effects=[{"type": "blur"}], animations=[{"property": "effects[0].sigma", "keyframes": kf((0, 101))}])]), "invalid", "$.layers[0].animations[0].keyframes[0].value"),
}


INVALID.update(INVALID_COLOR)
INVALID.update(INVALID_VIDEO)
INVALID.update(INVALID_P25)
INVALID.update({
    "use-without-symbol": (comp([{"id": "u", "type": "use"}]), "invalid", "$.layers[0]"),
    "symbol-error-points-into-symbols": (comp([{"id": "u", "type": "use", "symbol": "s"}],
                                              symbols={"s": {"id": "g", "type": "group", "children": [rect("r", width=-5)]}}),
                                         "invalid", "$.symbols.s.children[0].width"),
    "use-with-children": (comp([{"id": "u", "type": "use", "symbol": "s", "children": []}], symbols={"s": BADGE}), "invalid", "$.layers[0].children"),
    "id-with-slash": (comp([rect("a/b")]), "invalid", "$.layers[0].id"),
    "override-unknown-field": (comp([{"id": "u", "type": "use", "symbol": "s", "overrides": {"dot": {"x": 3}}}], symbols={"s": BADGE}), "parse", "$.layers[0].overrides.dot.x"),
})
INVALID.update({
    "pattern-size-zero": (comp([rect("r", color=None, fill={"type": "pattern", "tile": "tile", "size": [0, 4]})], assets=PATTERN_ASSETS), "invalid", "$.layers[0].fill.size[0]"),
    "pattern-missing-size": (comp([rect("r", color=None, fill={"type": "pattern", "tile": "tile"})], assets=PATTERN_ASSETS), "parse", "$.layers[0].fill"),
})
INVALID.update({
    "perspective-zero": (comp([rect("r", rotationY=10, perspective=0)]), "invalid", "$.layers[0].perspective"),
})
INVALID.update({
    "text-and-runs": (comp([dict(text("t", "a", family="Inter"), runs=[{"text": "b"}])], assets=TYPO_ASSETS), "invalid", "$.layers[0].runs"),
    "text-without-text-or-runs": (comp([{"id": "t", "type": "text", "fontFamily": "Inter", "fontSize": 10, "color": "#FFFFFF"}], assets=TYPO_ASSETS), "invalid", "$.layers[0].text"),
    "runs-empty": (comp([rich("t", [])], assets=TYPO_ASSETS), "invalid", "$.layers[0].runs"),
    "run-text-empty": (comp([rich("t", [{"text": ""}])], assets=TYPO_ASSETS), "invalid", "$.layers[0].runs[0].text"),
    "run-unknown-field": (comp([rich("t", [{"text": "a", "weight": 700}])], assets=TYPO_ASSETS), "parse", "$.layers[0].runs[0].weight"),
    "run-opacity-above-one": (comp([rich("t", [{"text": "a", "opacity": 2}])], assets=TYPO_ASSETS), "invalid", "$.layers[0].runs[0].opacity"),
    "letter-spacing-too-large": (comp([text("t", "a", family="Inter", letterSpacing=5000)], assets=TYPO_ASSETS), "invalid", "$.layers[0].letterSpacing"),
    "font-style-oblique": (comp([text("t", "a", family="Inter", fontStyle="oblique")], assets=TYPO_ASSETS), "parse", "$.layers[0].fontStyle"),
    "letter-spacing-on-rect": (comp([rect("r", letterSpacing=2)]), "invalid", "$.layers[0].letterSpacing"),
})
SEMANTIC_RICH = {
    "run-font-unregistered": (comp([rich("t", [{"text": "a", "fontFamily": "Nope"}])], assets=TYPO_ASSETS), "invalid", "$.layers[0].runs[0].fontFamily"),
    "run-track-missing-run": (comp([rich("t", [{"text": "a"}], animations=[ctrack("runs[3].color", (0, "#FFFFFF"), (1, "#000000"))])], assets=TYPO_ASSETS),
                              "invalid", "$.layers[0].animations[0].property"),
    "run-opacity-static-and-track": (comp([rich("t", [{"text": "a", "opacity": 0.5}], animations=[ctrack("runs[0].opacity", (0, 0), (1, 1))])], assets=TYPO_ASSETS),
                                     "invalid", "$.layers[0].runs[0].opacity"),
}
INVALID.update({
    "radial-radius-zero-axis": (comp([rect("r", color=None, fill=radial([10, 10], [10, 0], [(0, "#FFFFFF"), (1, "#000000")]))]),
                                "invalid", "$.layers[0].fill.radius[1]"),
    "radial-radius-three": (comp([rect("r", color=None, fill=radial([10, 10], [10, 5, 1], [(0, "#FFFFFF"), (1, "#000000")]))]),
                            "parse", "$.layers[0].fill"),
})
DASHED = lambda **st: path("p", "M0 0 H50", color=None, stroke={"color": "#FFFFFF", **st})
INVALID.update({
    "dash-empty": (comp([DASHED(dash=[])]), "invalid", "$.layers[0].stroke.dash"),
    "dash-negative": (comp([DASHED(dash=[4, -1])]), "invalid", "$.layers[0].stroke.dash[1]"),
    "dash-too-long": (comp([DASHED(dash=[1] * 17)]), "invalid", "$.layers[0].stroke.dash"),
    "dash-offset-without-dash": (comp([DASHED(dashOffset=3)]), "invalid", "$.layers[0].stroke.dashOffset"),
})
SEMANTIC_DASH = {
    "dash-all-zero": (comp([DASHED(dash=[0, 0])]), "invalid", "$.layers[0].stroke.dash"),
    "dash-offset-track-without-dash": (comp([dict(DASHED(), animations=[ctrack("dashOffset", (0, 0), (1, 5))])]),
                                       "invalid", "$.layers[0].animations[0].property"),
    "dash-offset-static-and-track": (comp([dict(DASHED(dash=[3, 3], dashOffset=1), animations=[ctrack("dashOffset", (0, 0), (1, 5))])]),
                                     "invalid", "$.layers[0].stroke.dashOffset"),
}
INVALID["blur-quality-unknown"] = (comp([rect("r")], blurQuality="draft"), "parse", "$.blurQuality")


def nest(depth):
    node = rect("leaf")
    for d in range(depth):
        node = {"id": f"g{d}", "type": "group", "children": [node]}
    return node


SEMANTIC = {
    "audio-start-at-end": (comp([], assets=AUDIO_ASSETS, audio=[{"asset": "tone", "start": 1}]), "invalid", "$.audio[0].start"),
    "audio-unknown-asset": (comp([], assets=AUDIO_ASSETS, audio=[{"asset": "nope"}]), "invalid", "$.audio[0].asset"),
    "audio-not-an-audio-asset": (comp([], assets=ASSETS, audio=[{"asset": "photo"}]), "invalid", "$.audio[0].asset"),
    "image-uses-audio-asset": (comp([{"id": "i", "type": "image", "asset": "tone", "width": 10, "height": 10}], assets=AUDIO_ASSETS), "invalid", "$.layers[0].asset"),
    "audio-missing-file": (comp([], assets={"tone": {"type": "audio", "src": "assets/missing.wav"}}, audio=[{"asset": "tone"}]), "asset", "$.assets.tone.src"),
    "text-fallback-unregistered": (comp([text("t", "x", family="Inter", fallbackFamilies=["Noto Sans Hebrew"])], assets=ASSETS), "invalid", "$.layers[0].fallbackFamilies[0]"),
    "text-fallback-duplicate": (comp([text("t", "x", fallbackFamilies=["Noto Sans Arabic", "Noto Sans"])], assets=TYPO_ASSETS), "invalid", "$.layers[0].fallbackFamilies[1]"),
    "cluster-duplicate-track": (comp([text("t", "x", clusterAnimation={"animations": [{"property": "y", "keyframes": kf((0, 0))}, {"property": "y", "keyframes": kf((0, 1))}]})], assets=TYPO_ASSETS), "invalid", "$.layers[0].clusterAnimation.animations[1].property"),
    "cluster-keyframes-not-increasing": (comp([text("t", "x", clusterAnimation={"animations": [{"property": "opacity", "keyframes": kf((0.5, 0), (0.2, 1))}]})], assets=TYPO_ASSETS), "invalid", "$.layers[0].clusterAnimation.animations[0].keyframes[1].time"),
    "duplicate-ids": (comp([rect("r"), rect("r")]), "invalid", "$.layers[1].id"),
    "duplicate-nested-ids": (comp([rect("r"), {"id": "g", "type": "group", "children": [rect("r")]}]), "invalid", "$.layers[1].children[0].id"),
    "duplicate-tracks": (comp([rect("r", animations=[{"property": "x", "keyframes": kf((0, 0))}, {"property": "x", "keyframes": kf((0, 1))}])]), "invalid", "$.layers[0].animations[1].property"),
    "keyframes-not-increasing": (comp([rect("r", animations=[{"property": "x", "keyframes": kf((0.5, 0), (0.5, 1))}])]), "invalid", "$.layers[0].animations[0].keyframes[1].time"),
    "static-and-track": (comp([rect("r", x=5, animations=[{"property": "x", "keyframes": kf((0, 0))}])]), "invalid", "$.layers[0].x"),
    "start-after-end": (comp([rect("r", start=0.8, end=0.2)]), "invalid", "$.layers[0].end"),
    "unknown-image-asset": (comp([{"id": "i", "type": "image", "asset": "nope", "width": 10, "height": 10}]), "invalid", "$.layers[0].asset"),
    "unregistered-font": (comp([{"id": "t", "type": "text", "text": "x", "fontFamily": "Comic", "fontSize": 10, "color": "#FFFFFF"}]), "invalid", "$.layers[0].fontFamily"),
    "duplicate-font-family": (comp([], assets={"a": {"type": "font", "src": "x.ttf", "family": "Inter"}, "b": {"type": "font", "src": "y.ttf", "family": "Inter"}}), "invalid", "$.assets.b.family"),
    "missing-asset-file": (comp([], assets={"x": {"type": "image", "src": "assets/missing.png"}}), "asset", "$.assets.x.src"),
    "asset-escape": (comp([], assets={"x": {"type": "image", "src": "../valid/assets/red_40x20.png"}}), "asset", "$.assets.x.src"),
    "depth-33": (comp([nest(32)]), "invalid", "$.layers[0]" + ".children[0]" * 31 + ".children"),
    "duration-below-one-frame": (comp([], duration=0.000000001), "invalid", "$.duration"),
    "path-arc-bad-flag": (comp([path("p", "M0 0 A5 5 0 2 1 10 10")]), "invalid", "$.layers[0].d"),
    "path-missing-moveto": (comp([path("p", "L10 10")]), "invalid", "$.layers[0].d"),
    "path-bad-number": (comp([path("p", "M0 0 L1e999 0")]), "invalid", "$.layers[0].d"),
    "stops-not-ordered": (comp([ellipse("e", color=None, fill=linear([0, 0], [1, 0], (0.6, "#000000"), (0.4, "#FFFFFF")))]), "invalid", "$.layers[0].fill.stops[1].offset"),
    "linear-degenerate": (comp([ellipse("e", color=None, fill=linear([5, 5], [5, 5], (0, "#000000"), (1, "#FFFFFF")))]), "invalid", "$.layers[0].fill.to"),
    "stroke-width-track-without-stroke": (comp([rect("r", animations=[{"property": "strokeWidth", "keyframes": kf((0, 1))}])]), "invalid", "$.layers[0].animations[0].property"),
    "corner-radius-track-on-ellipse": (comp([ellipse("e", animations=[{"property": "cornerRadius", "keyframes": kf((0, 1))}])]), "invalid", "$.layers[0].animations[0].property"),
    "stroke-width-static-and-track": (comp([ellipse("e", stroke={"color": "#FFFFFF", "width": 2}, animations=[{"property": "strokeWidth", "keyframes": kf((0, 1))}])]), "invalid", "$.layers[0].stroke.width"),
    "unknown-svg-asset": (comp([svg_layer("v", asset="nope")]), "invalid", "$.layers[0].asset"),
    # Core only checks that image files exist (decoding is the renderer's job), so any existing file works here.
    "svg-layer-image-asset": (comp([svg_layer("v", asset="img")], assets={"img": {"type": "image", "src": "assets/script.svg"}}), "invalid", "$.layers[0].asset"),
    "svg-script": (comp([], assets={"v": {"type": "svg", "src": "assets/script.svg"}}), "asset", "$.assets.v.src"),
    "svg-no-viewbox": (comp([], assets={"v": {"type": "svg", "src": "assets/no-viewbox.svg"}}), "asset", "$.assets.v.src"),
    "svg-malformed": (comp([], assets={"v": {"type": "svg", "src": "assets/malformed.svg"}}), "asset", "$.assets.v.src"),
    "svg-external-image": (comp([], assets={"v": {"type": "svg", "src": "assets/external-image.svg"}}), "asset", "$.assets.v.src"),
    "svg-style": (comp([], assets={"v": {"type": "svg", "src": "assets/style.svg"}}), "asset", "$.assets.v.src"),
    "svg-arc-bad-flag": (comp([], assets={"v": {"type": "svg", "src": "assets/bad-arc.svg"}}), "asset", "$.assets.v.src"),
    "svg-gradient": (comp([], assets={"v": {"type": "svg", "src": "assets/gradient.svg"}}), "asset", "$.assets.v.src"),
    "svg-entity": (comp([], assets={"v": {"type": "svg", "src": "assets/entity.svg"}}), "asset", "$.assets.v.src"),
    "spring-segment-too-short": (comp([rect("r", animations=[{"property": "x", "keyframes": [{"time": 0, "value": 0, "easing": spring(1000, 0.001, 1)}, {"time": 0.001, "value": 10}]}])]), "invalid", "$.layers[0].animations[0].keyframes[0].easing"),
    "static-scale-x-and-track": (comp([rect("r", scaleX=2, animations=[{"property": "scaleX", "keyframes": kf((0, 1))}])]), "invalid", "$.layers[0].scaleX"),
    "effect-sigma-track-missing-effect": (comp([rect("r", effects=[{"type": "blur", "sigma": 1}], animations=[{"property": "effects[1].sigma", "keyframes": kf((0, 1))}])]), "invalid", "$.layers[0].animations[0].property"),
    "blur-without-sigma": (comp([rect("r", effects=[{"type": "blur"}])]), "invalid", "$.layers[0].effects[0].sigma"),
    "effect-sigma-static-and-track": (comp([rect("r", effects=[{"type": "blur", "sigma": 2}], animations=[{"property": "effects[0].sigma", "keyframes": kf((0, 1))}])]), "invalid", "$.layers[0].effects[0].sigma"),
    "clip-path-bad-arc-flag": (comp([{"id": "g", "type": "group", "children": [], "clipPath": {"d": "M0 0 A1 1 0 0 3 2 2"}}]), "invalid", "$.layers[0].clipPath.d"),
    "mask-bad-path": (comp([{"id": "g", "type": "group", "children": [], "mask": {"d": "L5 5"}}]), "invalid", "$.layers[0].mask.d"),
}


# Timing-helper contract (docs/timing-helpers.md). Expectations are written by
# hand from the specified arithmetic; Rust (crates/core/src/helpers) and every
# SDK must reproduce them bit-exactly.
SEMANTIC.update(SEMANTIC_COLOR)
SEMANTIC.update(SEMANTIC_VIDEO)
SEMANTIC.update(SEMANTIC_P25)
SEMANTIC.update(SEMANTIC_DASH)
SEMANTIC.update(SEMANTIC_RICH)
SEMANTIC.update({
    "use-unknown-symbol": (comp([{"id": "u", "type": "use", "symbol": "nope"}]), "invalid", "$.layers[0].symbol"),
    "symbol-cycle": (comp([{"id": "u", "type": "use", "symbol": "x"}],
                          symbols={"x": {"id": "gx", "type": "group", "children": [{"id": "uy", "type": "use", "symbol": "y"}]},
                                   "y": {"id": "uy2", "type": "use", "symbol": "x"}}), "invalid", "$.symbols.x"),
    "override-unknown-layer": (comp([{"id": "u", "type": "use", "symbol": "s", "overrides": {"nope": {"opacity": 0.5}}}], symbols={"s": BADGE}),
                               "invalid", "$.layers[0].overrides.nope"),
    "override-text-on-ellipse": (comp([{"id": "u", "type": "use", "symbol": "s", "overrides": {"dot": {"text": "hi"}}}], symbols={"s": BADGE}),
                                 "invalid", "$.layers[0].overrides.dot.text"),
    "override-nested-not-use": (comp([{"id": "u", "type": "use", "symbol": "s", "overrides": {"dot/x": {"opacity": 0.5}}}], symbols={"s": BADGE}),
                                "invalid", "$.layers[0].overrides.dot/x"),
})
SEMANTIC.update({
    "pattern-unknown-tile": (comp([rect("r", color=None, fill={"type": "pattern", "tile": "nope", "size": [4, 4]})], assets=PATTERN_ASSETS), "invalid", "$.layers[0].fill.tile"),
    "pattern-track-without-pattern": (comp([rect("r", animations=[ctrack("patternX", (0, 0), (1, 1))])]), "invalid", "$.layers[0].animations[0].property"),
    "pattern-offset-static-and-track": (comp([rect("r", color=None, fill={"type": "pattern", "tile": "tile", "size": [4, 4], "offset": [1, 1]},
                                                   animations=[ctrack("patternY", (0, 0), (1, 1))])], assets=PATTERN_ASSETS), "invalid", "$.layers[0].fill.offset[1]"),
})
SEMANTIC.update({
    "perspective-without-rotation-y": (comp([rect("r", perspective=500)]), "invalid", "$.layers[0].perspective"),
})

# 3D.1: 3D layers and the camera.
def face3d(id, color, **kw):
    return rect(id, width=40, height=40, anchor="center", color=color, **kw)


CUBE = {"id": "cube", "type": "group", "threeD": True, "preserve3d": True, "x": 80, "y": 66,
        "rotationX": -20, "animations": [ctrack("rotationY", (0, 20), (1, 110))],
        "children": [face3d("front", "#F97316", z=-20), face3d("back", "#FACC15", z=20, rotationY=180),
                     face3d("left", "#38BDF8", x=-20, rotationY=90), face3d("right", "#A855F7", x=20, rotationY=-90),
                     face3d("top", "#4ADE80", y=-20, rotationX=-90), face3d("bottom", "#F43F5E", y=20, rotationX=90)]}
CAMERA_3D = {"y": 30, "targetX": 80, "targetY": 66, "fov": 50,
             "animations": [ctrack("x", (0, 40), (1, 120), easing="easeInOutCubic")]}
VALID.update({
    "three-d": comp([
        rect("floor", threeD=True, anchor="center", x=80, y=90, z=20, rotationX=90, width=400, height=400,
             color=None, fill={"type": "linear", "from": [0, 0], "to": [0, 400],
                               "stops": [{"offset": 0, "color": "#1E293B"}, {"offset": 1, "color": "#475569"}]}),
        rect("card-front", threeD=True, anchor="center", x=30, y=40, z=60, width=24, height=34, cornerRadius=4,
             color="#E11D48", backfaceVisible=False, animations=[ctrack("rotationY", (0, 0), (1, 180))]),
        rect("card-back", threeD=True, anchor="center", x=30, y=40, z=60, width=24, height=34, cornerRadius=4,
             color="#0EA5E9", backfaceVisible=False, animations=[ctrack("rotationY", (0, 180), (1, 360))]),
        CUBE,
        rect("hud", x=6, y=6, width=40, height=8, color="#F8FAFC"),
    ], camera=CAMERA_3D),
})
INVALID.update({
    "camera-fov-zero": (comp([rect("r", threeD=True)], camera={"fov": 0}), "invalid", "$.camera.fov"),
    "camera-unknown-field": (comp([rect("r", threeD=True)], camera={"zoom": 2}), "parse", "$.camera.zoom"),
    "camera-track-rotation": (comp([rect("r", threeD=True)], camera={"animations": [ctrack("rotation", (0, 0), (1, 90))]}),
                              "invalid", "$.camera.animations[0].property"),
    "layer-track-fov": (comp([rect("r", threeD=True, animations=[ctrack("fov", (0, 30), (1, 60))])]),
                        "invalid", "$.layers[0].animations[0].property"),
    "three-d-not-boolean": (comp([rect("r", threeD=1)]), "parse", "$.layers[0].threeD"),
    "preserve3d-on-rect": (comp([rect("r", threeD=True, preserve3d=True)]), "invalid", "$.layers[0].preserve3d"),
})
SEMANTIC.update({
    "camera-without-3d-layers": (comp([rect("r")], camera={"fov": 30}), "invalid", "$.camera"),
    "z-on-2d-layer": (comp([rect("r", z=10)]), "invalid", "$.layers[0].z"),
    "z-track-on-2d-layer": (comp([rect("r", animations=[ctrack("z", (0, 0), (1, 10))])]), "invalid", "$.layers[0].animations[0].property"),
    "three-d-inside-2d-group": (comp([{"id": "g", "type": "group", "children": [rect("r", threeD=True)]}]),
                                "invalid", "$.layers[0].children[0].threeD"),
    "preserve3d-without-three-d": (comp([{"id": "g", "type": "group", "preserve3d": True, "children": [rect("r")]}]),
                                   "invalid", "$.layers[0].preserve3d"),
    "preserve3d-with-effects": (comp([{"id": "g", "type": "group", "threeD": True, "preserve3d": True,
                                       "effects": [{"type": "blur", "sigma": 2}], "children": [rect("r")]}]),
                                "invalid", "$.layers[0].effects"),
    "preserve3d-child-not-3d": (comp([{"id": "g", "type": "group", "threeD": True, "preserve3d": True,
                                       "children": [rect("r", threeD=False)]}]),
                                "invalid", "$.layers[0].children[0].threeD"),
    "perspective-on-3d-layer": (comp([rect("r", threeD=True, rotationY=30, perspective=500)]), "invalid", "$.layers[0].perspective"),
})

# 3D.2: solid meshes and lights.
def mesh(id, shape, **kw):
    return layer({"id": id, "type": "mesh", "shape": shape}, kw)


VALID.update({
    "three-d-solids": comp([
        mesh("floor", {"type": "plane", "width": 600, "height": 600}, x=80, y=96, z=40, rotationX=90,
             material={"color": "#475569", "roughness": 0.9}),
        mesh("box", {"type": "box", "width": 34, "height": 34, "depth": 34}, x=40, y=79, z=40,
             material={"faceColors": ["#F97316", "#FACC15", "#38BDF8", "#A855F7", "#4ADE80", "#F43F5E"]},
             animations=[ctrack("rotationY", (0, 0), (1, 90))]),
        mesh("ball", {"type": "sphere", "radius": 18, "segments": 32}, x=82, y=78, z=50,
             material={"color": "#E11D48", "roughness": 0.2}),
        mesh("can", {"type": "cylinder", "radius": 12, "height": 36, "segments": 24}, x=122, y=78, z=30,
             material={"color": "#10B981", "emissive": "#022C22"}),
        mesh("logo", {"type": "extrude", "text": "3D", "fontFamily": "Inter", "fontSize": 30, "depth": 8}, x=80, y=28, z=60,
             material={"color": "#F8FAFC"}, effects=[{"type": "shadow", "dx": 0, "dy": 2, "sigma": 2, "color": "#00000099"}],
             animations=[ctrack("rotationY", (0, -25), (1, 25))]),
        rect("hud", x=6, y=6, width=30, height=5, color="#F8FAFC"),
    ], assets={"inter": ASSETS["inter"]},
       camera={"y": 20, "targetX": 80, "targetY": 70, "targetZ": 40, "fov": 50,
               "animations": [ctrack("x", (0, 50), (1, 110), easing="easeInOutCubic")]},
       lights=[{"type": "ambient", "intensity": 0.3},
               {"type": "directional", "direction": [0.4, 1, 0.5], "intensity": 0.9, "castShadow": True},
               {"type": "point", "color": "#60A5FA", "intensity": 0.7, "x": 150, "y": 60, "z": 0, "range": 300}]),
})
INVALID.update({
    "mesh-unknown-shape": (comp([mesh("m", {"type": "torus", "radius": 5})]), "parse", "$.layers[0].shape.type"),
    "mesh-missing-shape": (comp([layer({"id": "m", "type": "mesh"}, {})]), "invalid", "$.layers[0]"),
    "mesh-segments-too-many": (comp([mesh("m", {"type": "sphere", "radius": 5, "segments": 1000})]), "invalid", "$.layers[0].shape.segments"),
    "mesh-zero-size": (comp([mesh("m", {"type": "box", "width": 0, "height": 5, "depth": 5})]), "invalid", "$.layers[0].shape.width"),
    "mesh-color-field": (comp([mesh("m", {"type": "box", "width": 5, "height": 5, "depth": 5}, color="#FF0000")]), "invalid", "$.layers[0].color"),
    "mesh-roughness-out-of-range": (comp([mesh("m", {"type": "box", "width": 5, "height": 5, "depth": 5}, material={"roughness": 2})]),
                                    "invalid", "$.layers[0].material.roughness"),
    "light-unknown-type": (comp([mesh("m", {"type": "box", "width": 5, "height": 5, "depth": 5})], lights=[{"type": "spot"}]), "parse", "$.lights[0].type"),
    "light-intensity-negative": (comp([mesh("m", {"type": "box", "width": 5, "height": 5, "depth": 5})], lights=[{"type": "ambient", "intensity": -1}]),
                                 "invalid", "$.lights[0].intensity"),
})
SEMANTIC.update({
    "lights-without-mesh": (comp([rect("r")], lights=[{"type": "ambient"}]), "invalid", "$.lights"),
    "mesh-not-3d": (comp([mesh("m", {"type": "box", "width": 5, "height": 5, "depth": 5}, threeD=False)]), "invalid", "$.layers[0].threeD"),
    "mesh-inside-2d-group": (comp([{"id": "g", "type": "group", "children": [mesh("m", {"type": "box", "width": 5, "height": 5, "depth": 5})]}]),
                             "invalid", "$.layers[0].children[0].type"),
    "mesh-face-colors-not-box": (comp([mesh("m", {"type": "sphere", "radius": 5}, material={"faceColors": ["#FFFFFF"] * 6})]),
                                 "invalid", "$.layers[0].material.faceColors"),
    "light-direction-zero": (comp([mesh("m", {"type": "box", "width": 5, "height": 5, "depth": 5})],
                                  lights=[{"type": "directional", "direction": [0, 0, 0]}]), "invalid", "$.lights[0].direction"),
    "extrude-needs-one-source": (comp([mesh("m", {"type": "extrude", "depth": 5})]), "invalid", "$.layers[0].shape"),
    "extrude-unknown-font": (comp([mesh("m", {"type": "extrude", "text": "A", "fontFamily": "Nope", "fontSize": 20, "depth": 5})]),
                             "invalid", "$.layers[0].shape.fontFamily"),
})

# Loudness normalization of the audio mix.
LOUD_AUDIO = [{"asset": "tone"}]
INVALID.update({
    "loudness-target-too-high": (comp([], assets=AUDIO_ASSETS, audio=LOUD_AUDIO, loudness={"target": 0}), "invalid", "$.loudness.target"),
    "loudness-true-peak-positive": (comp([], assets=AUDIO_ASSETS, audio=LOUD_AUDIO, loudness={"target": -14, "truePeak": 1}), "invalid", "$.loudness.truePeak"),
    "loudness-missing-target": (comp([], assets=AUDIO_ASSETS, audio=LOUD_AUDIO, loudness={"truePeak": -1}), "parse", "$.loudness"),
    "loudness-unknown-field": (comp([], assets=AUDIO_ASSETS, audio=LOUD_AUDIO, loudness={"target": -14, "range": 7}), "parse", "$.loudness.range"),
})
SEMANTIC.update({
    "loudness-without-audio": (comp([], loudness={"target": -14}), "invalid", "$.loudness"),
})


def K(t, v, e=None):
    k = {"time": t, "value": v}
    if e is not None:
        k["easing"] = e
    return k


def BEZ(x1, y1, x2, y2):
    return {"type": "cubicBezier", "x1": x1, "y1": y1, "x2": x2, "y2": y2}


SPRING = {"type": "spring", "mass": 1, "stiffness": 100, "damping": 10}
T1, T2 = 1 / 3, 2 / 3
A = [K(0, 0, "easeOutCubic"), K(1, 100)]
B = [K(0, 100, "easeInQuad"), K(0.5, 50)]
LOOP = [K(0, 0), K(0.5, 1, "easeInQuad"), K(1, 0)]
HELPER_CASES = [
    {"name": "sequence-gap0-merges-joint", "op": "sequence", "clips": [A, B], "gap": 0,
     "expect": [K(0, 0, "easeOutCubic"), K(1, 100, "easeInQuad"), K(1.5, 50)]},
    {"name": "sequence-gap-holds", "op": "sequence", "clips": [A, B], "gap": 0.25,
     "expect": [K(0, 0, "easeOutCubic"), K(1, 100, "linear"), K(1.25, 100, "easeInQuad"), K(1.75, 50)]},
    {"name": "sequence-discontinuity", "op": "sequence", "clips": [A, [K(0, 90), K(1, 0)]], "gap": 0, "error": "discontinuity"},
    {"name": "sequence-negative-gap", "op": "sequence", "clips": [A, B], "gap": -1, "error": "bad_time"},
    {"name": "clip-must-start-at-zero", "op": "sequence", "clips": [[K(0.5, 0), K(1, 1)]], "gap": 0, "error": "clip_must_start_at_zero"},
    {"name": "clip-not-increasing", "op": "reverse", "clip": [K(0, 0), K(0, 1)], "error": "not_increasing"},
    {"name": "reverse-named-easings", "op": "reverse", "clip": [K(0, 0, "easeInQuad"), K(2, 10, "easeOutCubic"), K(3, 20)],
     "expect": [K(0, 20, BEZ(T1, 0, T2, 0)), K(1, 10, BEZ(T1, T2, T2, 1)), K(3, 0)]},
    {"name": "reverse-bezier", "op": "reverse", "clip": [K(0, 0, BEZ(0.25, 0.1, 0.25, 1)), K(1, 1)],
     "expect": [K(0, 1, BEZ(1 - 0.25, 1 - 1, 1 - 0.25, 1 - 0.1)), K(1, 0)]},
    {"name": "reverse-symmetric-named", "op": "reverse", "clip": [K(0, 0, "easeInOutCubic"), K(1, 5)],
     "expect": [K(0, 5, "easeInOutCubic"), K(1, 0)]},
    {"name": "reverse-spring-rejected", "op": "reverse", "clip": [K(0, 0, SPRING), K(1, 1)], "error": "spring_not_reversible"},
    {"name": "repeat-closed-loop", "op": "repeat", "clip": LOOP, "count": 3,
     "expect": [K(0, 0), K(0.5, 1, "easeInQuad"), K(1, 0), K(1.5, 1, "easeInQuad"), K(2, 0), K(2.5, 1, "easeInQuad"), K(3, 0)]},
    {"name": "repeat-open-loop-rejected", "op": "repeat", "clip": A, "count": 2, "error": "not_loop_closed"},
    {"name": "repeat-yoyo", "op": "repeat", "clip": A, "count": 3, "yoyo": True,
     "expect": [K(0, 0, "easeOutCubic"), K(1, 100, BEZ(T1, 0, T2, 0)), K(2, 0, "easeOutCubic"), K(3, 100)]},
    {"name": "repeat-yoyo-spring-rejected", "op": "repeat", "clip": [K(0, 0, SPRING), K(1, 1)], "count": 2, "yoyo": True, "error": "spring_not_reversible"},
    {"name": "repeat-spring-forward-ok", "op": "repeat", "clip": [K(0, 0, SPRING), K(1, 1, SPRING), K(2, 0)], "count": 2,
     "expect": [K(0, 0, SPRING), K(1, 1, SPRING), K(2, 0, SPRING), K(3, 1, SPRING), K(4, 0)]},
    {"name": "repeat-count-zero", "op": "repeat", "clip": LOOP, "count": 0, "error": "bad_count"},
    {"name": "repeat-bounded-expansion", "op": "repeat", "clip": LOOP, "count": 100000, "max": 100000, "error": "too_many_keyframes"},
    {"name": "repeat-zero-duration", "op": "repeat", "clip": [K(0, 1)], "count": 2, "error": "zero_duration"},
    {"name": "stagger", "op": "stagger", "clip": [K(0, 0, "easeOutCubic"), K(0.5, 1)], "count": 3, "delay": 0.2, "each": 0.1,
     "expect": [[K(0.2 + 0 * 0.1 + 0, 0, "easeOutCubic"), K(0.2 + 0 * 0.1 + 0.5, 1)],
                [K(0.2 + 1 * 0.1 + 0, 0, "easeOutCubic"), K((0.2 + 1 * 0.1) + 0.5, 1)],
                [K(0.2 + 2 * 0.1 + 0, 0, "easeOutCubic"), K((0.2 + 2 * 0.1) + 0.5, 1)]]},
    {"name": "stagger-negative-each", "op": "stagger", "clip": A, "count": 2, "delay": 0, "each": -0.1, "error": "bad_time"},
    {"name": "parallel", "op": "parallel", "tracks": [["y", A], ["opacity", [K(0, 0), K(1, 1)]]],
     "expect": [["opacity", [K(0, 0), K(1, 1)]], ["y", A]]},
    {"name": "parallel-conflict", "op": "parallel", "tracks": [["x", A], ["x", B]], "error": "duplicate_property"},
]


def write(sub, name, data):
    p = HERE / sub / f"{name}.json"
    p.parent.mkdir(parents=True, exist_ok=True)
    p.write_text(json.dumps(data, indent=1, ensure_ascii=False) + "\n")
    return f"{sub}/{name}.json"


def main():
    for sub, files in (("valid", SVG_VALID), ("semantic", SVG_INVALID)):
        d = HERE / sub / "assets"
        d.mkdir(parents=True, exist_ok=True)
        for name, text in files.items():
            (d / name).write_text(text)
    (HERE / "valid" / "assets" / "tone.wav").write_bytes(tone_wav())
    (HERE / "valid" / "assets" / "clip.avi").write_bytes(clip_avi())
    for sub in ("valid", "invalid", "semantic"):
        for old in (HERE / sub).glob("*.json"):
            old.unlink()
    entries = []
    for name, c in VALID.items():
        entries.append({"file": write("valid", name, c), "schema": True, "rust": "valid"})
    for name, (c, kind, path) in INVALID.items():
        entries.append({"file": write("invalid", name, c), "schema": False, "rust": kind, "path": path})
    for name, (c, kind, path) in SEMANTIC.items():
        entries.append({"file": write("semantic", name, c), "schema": True, "rust": kind, "path": path})
    (HERE / "manifest.json").write_text(json.dumps({"fixtures": entries}, indent=1) + "\n")
    (HERE / "helpers").mkdir(exist_ok=True)
    (HERE / "helpers" / "cases.json").write_text(json.dumps({"cases": HELPER_CASES}, indent=1) + "\n")
    print(f"{len(entries)} fixtures")


main()
