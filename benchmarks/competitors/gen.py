"""Translate FluxFrame benchmark compositions (examples/bench-*.json) into
equivalent HyperFrames (HTML + GSAP) and Remotion (React) scenes.

Both competitors get the *same* motion definition: keyframes, easings, layer
geometry and assets come from the canonical JSON. Only the features used by
fixtures A-E are supported; anything else raises, so a scene is never
silently simplified.

Usage: python3 -I benchmarks/competitors/gen.py FIXTURE_NAME [...]
Writes benchmarks/competitors/hyperframes/<name>/ and
benchmarks/competitors/remotion/src/scenes/<name>.json.
"""
import html
import json
import pathlib
import shutil
import sys

HERE = pathlib.Path(sys.argv[0]).resolve().parent
ROOT = HERE.parent.parent
EXAMPLES = ROOT / "examples"

# FluxFrame easing -> GSAP ease (GSAP power1 = quad, power2 = cubic).
GSAP_EASE = {"linear": "none", "easeInQuad": "power1.in", "easeOutCubic": "power2.out", "easeInOutCubic": "power2.inOut"}
PROPS = {"x", "y", "scale", "rotation", "opacity", "effects[0].sigma"}
LAYER_KEYS = {"id", "type", "x", "y", "scale", "rotation", "opacity", "anchor", "animations", "width", "height",
              "color", "fill", "stroke", "cornerRadius", "d", "asset", "fit", "text", "fontFamily", "fontSize",
              "maxWidth", "lineHeight", "align", "clusterAnimation", "children", "effects", "blendMode", "mask"}
BLEND = {"normal": "normal", "multiply": "multiply", "screen": "screen", "add": "plus-lighter"}


class Unsupported(Exception):
    pass


def check(layer):
    extra = set(layer) - LAYER_KEYS
    if extra:
        raise Unsupported(f"{layer['id']}: unsupported fields {sorted(extra)}")
    for t in layer.get("animations", []):
        if t["property"] not in PROPS:
            raise Unsupported(f"{layer['id']}: property {t['property']}")
        for k in t["keyframes"]:
            if k.get("easing", "linear") not in GSAP_EASE:
                raise Unsupported(f"{layer['id']}: easing {k.get('easing')}")
    for c in layer.get("children", []):
        check(c)


def font_faces(assets):
    out = []
    for a in assets.values():
        if a["type"] == "font":
            # Unique family names so no runtime substitutes a bundled/remote "Inter".
            out.append(f"@font-face {{ font-family: 'FF {a['family']}'; src: url('{a['src']}') format('truetype'); font-display: block; }}")
    return "\n".join(out)


def anchor_of(layer):
    """Anchor offset in px for leaf layers; text centers with percent offsets."""
    if layer.get("anchor") != "center":
        return (0, 0)
    if layer["type"] == "path":
        raise Unsupported("center-anchored paths need geometry bounds; see path_bounds")
    return (layer.get("width", 0) / 2, layer.get("height", 0) / 2)


def path_bounds(d):
    nums = []
    tok = d.replace(",", " ")
    for ch in "MLHVCQZmlhvcqz":
        tok = tok.replace(ch, f" {ch} ")
    parts = tok.split()
    cmd, xs, ys, cur = None, [], [], [0.0, 0.0]
    i = 0
    while i < len(parts):
        p = parts[i]
        if p.isalpha():
            cmd = p
            i += 1
            if cmd in "Zz":
                continue
            continue
        if cmd == "M" or cmd == "L":
            cur = [float(parts[i]), float(parts[i + 1])]
            i += 2
        elif cmd == "H":
            cur = [float(p), cur[1]]
            i += 1
        elif cmd == "V":
            cur = [cur[0], float(p)]
            i += 1
        else:
            raise Unsupported(f"path command {cmd} in bounds")
        xs.append(cur[0])
        ys.append(cur[1])
    return min(xs), min(ys), max(xs), max(ys)


def paint_svg(layer, gid):
    """SVG markup for rect/ellipse/path in layer-local coordinates (stroke centered, like Skia)."""
    defs, fill = "", "none"
    if "color" in layer:
        fill = layer["color"]
    elif "fill" in layer:
        f = layer["fill"]
        if f["type"] == "solid":
            fill = f["color"]
        elif f["type"] == "linear":
            stops = "".join(f'<stop offset="{s["offset"]}" stop-color="{s["color"]}"/>' for s in f["stops"])
            defs = (f'<defs><linearGradient id="{gid}" gradientUnits="userSpaceOnUse" x1="{f["from"][0]}" y1="{f["from"][1]}" '
                    f'x2="{f["to"][0]}" y2="{f["to"][1]}">{stops}</linearGradient></defs>')
            fill = f"url(#{gid})"
        else:
            raise Unsupported(f"fill {f['type']}")
    stroke = ""
    if "stroke" in layer:
        s = layer["stroke"]
        stroke = (f' stroke="{s["color"]}" stroke-width="{s.get("width", 1)}" stroke-linecap="{s.get("cap", "butt")}"'
                  f' stroke-linejoin="{s.get("join", "miter")}" stroke-miterlimit="{s.get("miterLimit", 4)}"')
    t = layer["type"]
    if t == "rect":
        r = layer.get("cornerRadius", 0)
        shape = f'<rect width="{layer["width"]}" height="{layer["height"]}" rx="{r}" ry="{r}" fill="{fill}"{stroke}/>'
    elif t == "ellipse":
        w, h = layer["width"], layer["height"]
        shape = f'<ellipse cx="{w / 2}" cy="{h / 2}" rx="{w / 2}" ry="{h / 2}" fill="{fill}"{stroke}/>'
    else:
        shape = f'<path d="{layer["d"]}" fill="{fill}" fill-rule="{layer.get("fillRule", "nonzero")}"{stroke}/>'
    return f'<svg width="1" height="1" style="overflow:visible;position:absolute;left:0;top:0">{defs}{shape}</svg>'


def filters(effects, sigma_override=None):
    out = []
    for i, e in enumerate(effects):
        sigma = sigma_override if (i == 0 and sigma_override is not None) else e.get("sigma", 0)
        if e["type"] == "blur":
            out.append(f"blur({sigma}px)")
        else:  # CSS drop-shadow blur radius = 2 x standard deviation
            out.append(f"drop-shadow({e['dx']}px {e['dy']}px {2 * sigma}px {e['color']})")
    return " ".join(out)


def css_color(c):
    return c  # #RRGGBB / #RRGGBBAA are valid CSS


def layer_meta(layer):
    """Static description shared by both generators."""
    t = layer["type"]
    ax, ay = 0, 0
    if t in ("rect", "ellipse", "image") and layer.get("anchor") == "center":
        ax, ay = layer["width"] / 2, layer["height"] / 2
    if t == "path" and layer.get("anchor") == "center":
        x0, y0, x1, y1 = path_bounds(layer["d"])
        ax, ay = (x0 + x1) / 2, (y0 + y1) / 2
    return ax, ay


def hf_element(layer, assets, out, script, depth=0):
    check(layer)
    lid = "L-" + layer["id"]
    t = layer["type"]
    ax, ay = layer_meta(layer)
    style = ["position:absolute", f"left:{-ax}px", f"top:{-ay}px", f"transform-origin:{ax}px {ay}px"]
    if t in ("rect", "ellipse", "path", "image"):
        style += [f"width:{layer.get('width', 1)}px", f"height:{layer.get('height', 1)}px"] if t != "path" else ["width:1px", "height:1px"]
    effects = layer.get("effects", [])
    sigma_track = any(tr["property"] == "effects[0].sigma" for tr in layer.get("animations", []))
    if effects:
        style.append(f"filter:{filters(effects, 0 if sigma_track else None)}")
    if "mask" in layer:
        m = layer["mask"]
        style.append(f"clip-path:path({m.get('fillRule', 'nonzero')}, '{m['d']}')")
    if layer.get("blendMode", "normal") != "normal":
        style.append(f"mix-blend-mode:{BLEND[layer['blendMode']]}")
    if t == "group":
        style.append("isolation:isolate" if layer.get("blendMode") or effects or "mask" in layer else "")
    inner = ""
    if t in ("rect", "ellipse", "path"):
        inner = paint_svg(layer, f"g-{layer['id']}")
    elif t == "image":
        src = assets[layer["asset"]]["src"]
        inner = f'<img src="{src}" style="width:100%;height:100%;object-fit:{layer.get("fit", "contain")};display:block">'
    elif t == "text":
        fam = f"'FF {layer['fontFamily']}'"
        style += [f"font-family:{fam}", f"font-size:{layer['fontSize']}px", f"color:{css_color(layer['color'])}",
                  "white-space:pre", "line-height:normal" if "lineHeight" not in layer else f"line-height:{layer['lineHeight']}px"]
        if "maxWidth" in layer:
            style += [f"width:{layer['maxWidth']}px", "white-space:pre-wrap", f"text-align:{layer.get('align', 'left')}"]
        if layer.get("anchor") == "center":
            style.append("translate:-50% -50%")  # CSS translate property runs before GSAP's transform
        if "clusterAnimation" in layer:
            inner = cluster_spans(layer, lid)
        else:
            inner = html.escape(layer["text"]).replace("\n", "<br>")
    out.append(f'<div id="{lid}" style="{";".join(s for s in style if s)}">{inner}')
    for c in layer.get("children", []):
        hf_element(c, assets, out, script, depth + 1)
    out.append("</div>")
    # static transform/opacity, then tracks
    static = {"x": layer.get("x", 0), "y": layer.get("y", 0), "rotation": layer.get("rotation", 0),
              "scale": layer.get("scale", 1), "opacity": layer.get("opacity", 1)}
    script.append(f"gsap.set('#{lid}', {json.dumps(static)});")
    for tr in layer.get("animations", []):
        gsap_track(f"#{lid}", tr, script, effects)
    if "clusterAnimation" in layer:
        ca = layer["clusterAnimation"]
        n = cluster_count(layer["text"])
        for i in range(n):
            for tr in ca["animations"]:
                shifted = {"property": tr["property"],
                           "keyframes": [{**k, "time": k["time"] + i * ca.get("stagger", 0)} for k in tr["keyframes"]]}
                gsap_track(f"#{lid}-c{i}", shifted, script, [])


def clusters(text):
    """ASCII-only grapheme split (fixtures are ASCII; anything else is refused)."""
    if not text.isascii():
        raise Unsupported("non-ASCII cluster text")
    return [c for c in text if c != "\n"]


def cluster_count(text):
    return len(clusters(text))


def cluster_spans(layer, lid):
    """One span per cluster; non-space runs are wrapped in a nowrap word span
    so the browser breaks lines only at spaces (as FluxFrame does)."""
    out, i, word = [], 0, []

    def flush():
        if word:
            out.append('<span style="white-space:nowrap">' + "".join(word) + "</span>")
            word.clear()

    for ch in layer["text"]:
        if ch == "\n":
            flush()
            out.append("<br>")
            continue
        span = f'<span id="{lid}-c{i}" style="display:inline-block;white-space:pre">{html.escape(ch)}</span>'
        i += 1
        if ch == " ":
            flush()
            out.append(span)
        else:
            word.append(span)
    flush()
    return "".join(out)


def gsap_track(sel, tr, script, effects):
    prop = tr["property"]
    ks = tr["keyframes"]

    def val(v):
        if prop == "effects[0].sigma":
            return {"filter": filters(effects, v)}
        return {prop: v}

    if len(ks) == 1:
        script.append(f"gsap.set('{sel}', {json.dumps(val(ks[0]['value']))});")
        return
    for i in range(len(ks) - 1):
        a, b = ks[i], ks[i + 1]
        ease = GSAP_EASE[a.get("easing", "linear")]
        to = {**val(b["value"]), "duration": b["time"] - a["time"], "ease": ease, "immediateRender": i == 0}
        script.append(f"tl.fromTo('{sel}', {json.dumps(val(a['value']))}, {json.dumps(to)}, {a['time']});")


def hyperframes(name, comp, base=EXAMPLES):
    proj = HERE / "hyperframes" / name
    if proj.exists():
        shutil.rmtree(proj)
    (proj / "assets").mkdir(parents=True)
    assets = comp.get("assets", {})
    for a in assets.values():
        dst = proj / a["src"]
        dst.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(base / a["src"], dst)
    shutil.copyfile(HERE / "hyperframes" / "node_modules" / "gsap" / "dist" / "gsap.min.js", proj / "gsap.min.js")
    w, h, d = comp["width"], comp["height"], comp["duration"]
    body, script = [], []
    for layer in comp["layers"]:
        hf_element(layer, assets, body, script)
    doc = f"""<!doctype html>
<html lang="en">
  <head>
    <meta charset="UTF-8" />
    <meta name="viewport" content="width={w}, height={h}" />
    <script src="gsap.min.js"></script>
    <style>
      {font_faces(assets)}
      * {{ margin: 0; padding: 0; box-sizing: border-box; }}
      html, body {{ width: {w}px; height: {h}px; overflow: hidden; background: {comp['background']}; }}
      #root {{ position: relative; width: {w}px; height: {h}px; overflow: hidden; background: {comp['background']}; }}
    </style>
  </head>
  <body>
    <div id="root" data-composition-id="main" data-start="0" data-duration="{d}" data-fps="{comp['fps']}" data-width="{w}" data-height="{h}">
      <div class="clip" id="scene" data-start="0" data-duration="{d}" data-track-index="0" style="position:absolute;inset:0">
      {''.join(body)}
      </div>
    </div>
    <script>
      const tl = gsap.timeline({{ paused: true }});
      {chr(10).join('      ' + s for s in script)}
      tl.set({{}}, {{}}, {d});
      window.__timelines["main"] = tl;
      tl.seek(0);
    </script>
  </body>
</html>
"""
    (proj / "index.html").write_text(doc)
    (proj / "hyperframes.json").write_text(json.dumps({"name": name}) + "\n")


def remotion(name, comp, base=EXAMPLES):
    for layer in comp["layers"]:
        check(layer)
    scenes = HERE / "remotion" / "src" / "scenes"
    scenes.mkdir(parents=True, exist_ok=True)
    pub = HERE / "remotion" / "public"
    for a in comp.get("assets", {}).values():
        dst = pub / a["src"]
        dst.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(base / a["src"], dst)
    # Precompute static anchors/bounds in Python so both generators agree exactly.
    def annotate(layer):
        ax, ay = layer_meta(layer)
        out = {**layer, "_ax": ax, "_ay": ay}
        if "children" in layer:
            out["children"] = [annotate(c) for c in layer["children"]]
        if "clusterAnimation" in layer:
            clusters(layer["text"])
        return out
    data = {**comp, "layers": [annotate(l) for l in comp["layers"]]}
    (scenes / f"{name}.json").write_text(json.dumps(data, indent=1) + "\n")


G_VARS = [
    {"id": "name", "type": "string", "label": "Output name (file name only)", "default": "v01"},
    {"id": "title", "type": "string", "label": "Title", "default": "Aurora Lamp"},
    {"id": "subtitle", "type": "string", "label": "Subtitle", "default": "Only today: 10% off"},
    {"id": "titleColor", "type": "color", "label": "Title color", "default": "#FFFFFF"},
    {"id": "background", "type": "color", "label": "Background", "default": "#101010"},
]


def batch_template():
    """Fixture G: the v01 variant as a template with variables (HyperFrames) or
    inputProps overrides (Remotion). Rows: benchmarks/fixtures/g-rows.json."""
    comp = json.loads((EXAMPLES / "bench-g" / "v01.json").read_text())
    name = "bench-g"
    hyperframes(name, comp, base=EXAMPLES / "bench-g")
    proj = HERE / "hyperframes" / name
    doc = (proj / "index.html").read_text()
    doc = doc.replace('<html lang="en">', "<html lang=\"en\" data-composition-variables='" + json.dumps(G_VARS) + "'>", 1)
    for lid, var in (("L-title", "title"), ("L-subtitle", "subtitle")):
        doc = doc.replace(f'<div id="{lid}" style="', f'<div id="{lid}" data-var-text="{var}" style="', 1)
    doc = doc.replace(f"color:{comp['layers'][2]['color']};", "color:var(--titleColor);", 1)
    doc = doc.replace(f"background: {comp['background']};", "background: var(--background);")
    assert doc.count("var(--background)") == 2 and "var(--titleColor)" in doc and doc.count("data-var-text") == 2
    (proj / "index.html").write_text(doc)
    remotion(name, comp, base=EXAMPLES / "bench-g")


def main():
    names = sys.argv[1:]
    if names == ["--batch-g"]:
        batch_template()
        names = []
    for name in names:
        comp = json.loads((EXAMPLES / f"{name}.json").read_text())
        hyperframes(name, comp)
        remotion(name, comp)
        print(name)
    idx = HERE / "remotion" / "src" / "scenes" / "index.ts"
    all_scenes = sorted(p.stem for p in idx.parent.glob("*.json"))
    lines = [f'import s{i} from "./{n}.json";' for i, n in enumerate(all_scenes)]
    lines.append("export const SCENES: Record<string, any> = {")
    lines += [f'  "{n}": s{i},' for i, n in enumerate(all_scenes)]
    lines.append("};")
    idx.write_text("\n".join(lines) + "\n")


if __name__ == "__main__":
    main()
