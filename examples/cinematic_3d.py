#!/usr/bin/env python3
"""Generate the 3D sample film: examples/cinematic_3d.json plus a synthesized
score in examples/assets/audio/cinematic-3d-score.wav (deterministic, no
third-party assets besides the Inter font already in examples/assets).

Run:    python3 -I examples/cinematic_3d.py
Render: fluxframe render examples/cinematic_3d.json -o out/cinematic-3d.mp4

14 s at 1920x1080, 30 fps. Shows 3D.1 (cards and text placed in space, the
camera) and 3D.2 (extruded title, pillars, spheres, lights, shadows).
"""
import io
import json
import math
import pathlib
import struct
import sys
import wave

HERE = pathlib.Path(sys.argv[0]).resolve().parent
W, H, FPS, DURATION = 1920, 1080, 30, 14.0
RATE = 44_100

FLOOR_Y = 820.0
STAGE = (960.0, 800.0)  # x, z of the stage center
TITLE_Y = 500.0


# ---------------------------------------------------------------- helpers

def kf(*pairs, easing=None):
    out = []
    for i, (t, v) in enumerate(pairs):
        k = {"time": round(t, 4), "value": round(v, 3)}
        if easing and i < len(pairs) - 1:
            k["easing"] = easing
        out.append(k)
    return out


def track(prop, *pairs, easing=None):
    return {"property": prop, "keyframes": kf(*pairs, easing=easing)}


def ease_in_out(u):
    return 4 * u * u * u if u < 0.5 else 1 - (-2 * u + 2) ** 3 / 2


def sampled(prop, t0, t1, f, step=0.2):
    """Dense linear keyframes of f(t) for a curved path (random access)."""
    n = max(2, round((t1 - t0) / step))
    return track(prop, *[(t0 + (t1 - t0) * i / n, f(t0 + (t1 - t0) * i / n)) for i in range(n + 1)])


# ---------------------------------------------------------------- camera

def camera():
    cx, cz = STAGE
    # Segment 2 (3-7 s): orbit from the front-left to the right side.
    r, a0, a1 = 2150.0, math.radians(-120), math.radians(-40)

    def orbit(t):
        u = ease_in_out((t - 3.0) / 4.0)
        a = a0 + (a1 - a0) * u
        return cx + r * math.cos(a), cz + r * math.sin(a)

    x_keys = sampled("x", 3.0, 7.0, lambda t: orbit(t)[0])
    z_keys = sampled("z", 3.0, 7.0, lambda t: orbit(t)[1])
    # Prepend segment 1 and append segments 3 and 4 to the orbit keys.
    e = "easeInOutCubic"
    x_keys["keyframes"] = (
        [{"time": 0, "value": 1300.0, "easing": e}]
        + x_keys["keyframes"]
        + [{"time": 10.0, "value": 960.0}, {"time": 14.0, "value": 960.0}]
    )
    x_keys["keyframes"][-3]["easing"] = e
    x_keys["keyframes"][-2]["easing"] = e
    z_keys["keyframes"] = (
        [{"time": 0, "value": -2300.0, "easing": e}]
        + z_keys["keyframes"]
        + [{"time": 10.0, "value": 250.0}, {"time": 14.0, "value": -1250.0}]
    )
    z_keys["keyframes"][-3]["easing"] = e
    z_keys["keyframes"][-2]["easing"] = e
    return {
        "targetZ": cz,
        "animations": [
            x_keys,
            z_keys,
            track("y", (0, 640), (3, 330), (7, 250), (10, -1250), (14, 430), easing=e),
            track("targetX", (0, 1150), (3, 960), (14, 960), easing=e),
            track("targetY", (0, 600), (3, TITLE_Y), (7, TITLE_Y + 40), (10, FLOOR_Y - 60), (14, TITLE_Y), easing=e),
            track("fov", (0, 30), (3, 36), (10, 44), (14, 33), easing=e),
            track("roll", (0, -4), (3, 0), (7, 3), (10, 0), (14, 0), easing=e),
        ],
    }


# ---------------------------------------------------------------- layers

def mesh(id, shape, **kw):
    out = {"id": id, "type": "mesh", "shape": shape}
    out.update(kw)
    return out


def layers():
    cx, cz = STAGE
    out = []
    # 2D sky behind everything.
    out.append({"id": "sky", "type": "rect", "width": W, "height": H,
                "fill": {"type": "linear", "from": [0, 0], "to": [0, H],
                         "stops": [{"offset": 0, "color": "#0B1530"}, {"offset": 0.6, "color": "#060912"},
                                   {"offset": 1, "color": "#05070D"}]}})
    # Floor.
    out.append(mesh("floor", {"type": "plane", "width": 9000, "height": 9000},
                    x=cx, y=FLOOR_Y, z=cz, rotationX=90,
                    material={"color": "#1E293B", "roughness": 0.45}))
    # Glass cards far behind the stage (3D.1 planes with text).
    words = ["Deterministic", "CPU only", "JSON scenes", "Shadows", "Any camera"]
    for i, w in enumerate(words):
        x = cx - 1700 + i * 850
        z = cz + 1900 + (i % 2) * 400
        y = 260 + (i % 3) * 120
        rot = -25 + i * 12.5
        out.append({"id": f"card-{i}", "type": "group", "threeD": True, "preserve3d": True,
                    "x": x, "z": z, "rotationY": rot,
                    "animations": [track("y", (0, y + 30), (14, y - 30))],
                    "children": [
                        {"id": f"card-{i}-bg", "type": "rect", "anchor": "center", "width": 560, "height": 300,
                         "cornerRadius": 28, "opacity": 0.85,
                         "fill": {"type": "linear", "from": [0, 0], "to": [560, 300],
                                  "stops": [{"offset": 0, "color": "#1D4ED8CC"}, {"offset": 1, "color": "#7C3AEDCC"}]},
                         "stroke": {"color": "#C4B5FD", "width": 3}},
                        {"id": f"card-{i}-text", "type": "text", "anchor": "center", "z": -2, "text": w,
                         "fontFamily": "Inter Bold", "fontSize": 64, "color": "#F8FAFC"},
                    ]})
    # Ring of pillars growing from the floor (staggered).
    n = 10
    colors = ["#22D3EE", "#38BDF8", "#60A5FA", "#818CF8", "#A78BFA", "#C084FC", "#E879F9", "#F472B6", "#FB7185", "#F59E0B"]
    for i in range(n):
        a = 2 * math.pi * i / n + 0.3
        x, z = cx + 1050 * math.cos(a), cz + 1050 * math.sin(a)
        h = 140 + 160 * (0.5 + 0.5 * math.sin(i * 1.7))
        t0 = 0.8 + i * 0.12
        s0 = 0.02
        e = "easeOutCubic"
        out.append(mesh(f"pillar-{i}", {"type": "box", "width": 90, "height": h, "depth": 90},
                        x=x, z=z, rotationY=math.degrees(-a),
                        material={"color": colors[i], "roughness": 0.25, "emissive": "#0B1020"},
                        animations=[
                            track("scaleY", (t0, s0), (t0 + 1.4, 1.0), easing=e),
                            track("y", (t0, FLOOR_Y - h * s0 / 2), (t0 + 1.4, FLOOR_Y - h / 2), easing=e),
                        ]))
    # Title: extruded, turns in and floats.
    out.append(mesh("title", {"type": "extrude", "text": "FLUXFRAME", "fontFamily": "Inter Bold",
                              "fontSize": 190, "letterSpacing": 6, "depth": 70},
                    x=cx, z=cz,
                    material={"color": "#F1F5F9", "roughness": 0.18},
                    animations=[
                        track("rotationY", (0.6, -95), (2.8, 0), (7, 8), (14, -6), easing="easeInOutCubic"),
                        track("y", (0.6, TITLE_Y - 160), (2.8, TITLE_Y), (14, TITLE_Y - 25), easing="easeOutCubic"),
                        track("opacity", (0.6, 0), (1.2, 1)),
                    ]))
    # Glossy spheres orbiting the title.
    for k, (color, r, rad, y, speed, phase) in enumerate([
        ("#22D3EE", 46, 560, TITLE_Y + 170, 0.55, 0.0),
        ("#F472B6", 34, 640, TITLE_Y - 210, -0.45, 2.1),
        ("#FACC15", 28, 500, TITLE_Y + 40, 0.7, 4.0),
    ]):
        def pos(t, rad=rad, speed=speed, phase=phase):
            a = phase + speed * t
            return cx + rad * math.cos(a), cz + rad * 0.55 * math.sin(a)

        out.append(mesh(f"orb-{k}", {"type": "sphere", "radius": r, "segments": 40}, y=y,
                        material={"color": color, "roughness": 0.12, "emissive": "#111827"},
                        animations=[sampled("x", 0, DURATION, lambda t, p=pos: p(t)[0], 0.25),
                                    sampled("z", 0, DURATION, lambda t, p=pos: p(t)[1], 0.25),
                                    track("opacity", (1.5, 0), (2.5, 1))]))
    # Small rotating cube on a plinth in front.
    out.append(mesh("plinth", {"type": "cylinder", "radius": 120, "height": 40, "segments": 64},
                    x=cx, y=FLOOR_Y - 20, z=cz - 420, material={"color": "#334155", "roughness": 0.35}))
    out.append(mesh("cube", {"type": "box", "width": 110, "height": 110, "depth": 110},
                    x=cx, y=FLOOR_Y - 40 - 95, z=cz - 420, rotationX=-20,
                    material={"roughness": 0.3, "faceColors": ["#F97316", "#FACC15", "#22D3EE", "#A855F7", "#4ADE80", "#F43F5E"]},
                    animations=[track("rotationY", (0, 0), (14, 300))]))
    # 2D overlays: vignette, letterbox, subtitle, fades.
    out.append({"id": "vignette", "type": "rect", "width": W, "height": H,
                "fill": {"type": "radial", "center": [W / 2, H / 2], "radius": [W * 0.75, H * 0.85],
                         "stops": [{"offset": 0.55, "color": "#00000000"}, {"offset": 1, "color": "#000000B0"}]}})
    bar = 138
    out.append({"id": "bar-top", "type": "rect", "width": W, "height": bar, "color": "#000000"})
    out.append({"id": "bar-bottom", "type": "rect", "y": H - bar, "width": W, "height": bar, "color": "#000000"})
    out.append({"id": "subtitle", "type": "text", "anchor": "center", "x": W / 2,
                "text": "Rendered by FluxFrame  ·  3D layers, camera, solid meshes, lights",
                "fontFamily": "Inter", "fontSize": 30, "color": "#CBD5E1", "letterSpacing": 2,
                "animations": [track("opacity", (11.2, 0), (12.0, 1)),
                               track("y", (11.2, H - bar / 2 + 14), (12.0, H - bar / 2), easing="easeOutCubic")]})
    out.append({"id": "fade-in", "type": "rect", "width": W, "height": H, "color": "#000000",
                "animations": [track("opacity", (0, 1), (0.9, 0))]})
    out.append({"id": "fade-out", "type": "rect", "width": W, "height": H, "color": "#000000",
                "animations": [track("opacity", (13.2, 0), (14.0, 1))]})
    return out


# ---------------------------------------------------------------- score

def score():
    n = int(DURATION * RATE)
    out = [0.0] * n
    seed = 0x2545F491

    def noise():
        nonlocal seed
        seed = (seed * 1103515245 + 12345) & 0x7FFFFFFF
        return seed / 0x3FFFFFFF - 1.0

    lp = 0.0
    lp2 = 0.0
    for i in range(n):
        t = i / RATE
        # Drone: A minor, slowly breathing.
        env = min(1.0, t / 2.5) * min(1.0, max(0.0, (DURATION - t) / 1.5))
        lfo = 0.75 + 0.25 * math.sin(2 * math.pi * 0.11 * t)
        drone = (0.30 * math.sin(2 * math.pi * 55.0 * t)
                 + 0.22 * math.sin(2 * math.pi * 82.41 * t + 0.4)
                 + 0.16 * math.sin(2 * math.pi * 110.3 * t + 1.1)
                 + 0.07 * math.sin(2 * math.pi * 164.8 * t + 2.0))
        v = 0.55 * drone * env * lfo
        # Risers into the title (3.0 s) and the swoop (10.0 s).
        x = noise()
        for (a, b) in ((0.6, 3.0), (8.4, 10.0)):
            if a <= t < b:
                u = (t - a) / (b - a)
                k = 0.02 + 0.25 * u * u
                lp += k * (x - lp)
                v += 0.55 * u ** 2.2 * lp
        # Impacts.
        for (t0, f0, g) in ((3.0, 48.0, 0.42), (10.0, 42.0, 0.34), (12.0, 60.0, 0.2)):
            d = t - t0
            if 0 <= d < 1.6:
                ph = 2 * math.pi * (f0 * d + 60 * (1 - math.exp(-d * 18)) / 18)
                v += g * math.exp(-d * 3.2) * math.sin(ph)
                lp2 += 0.08 * (x - lp2)
                v += g * 0.6 * math.exp(-d * 9) * lp2
        # Glassy plinks (A minor pentatonic) after the title lands.
        if 3.4 <= t < 12.8:
            notes = [440.0, 523.25, 587.33, 659.25, 783.99, 880.0]
            step = 0.5
            k = int((t - 3.4) / step)
            d = (t - 3.4) - k * step
            f = notes[(k * 7 + 3) % len(notes)]
            v += 0.09 * math.exp(-d * 6) * math.sin(2 * math.pi * f * d) * (1 + 0.3 * math.sin(2 * math.pi * 2 * f * d))
        out[i] = v
    peak = max(abs(s) for s in out) or 1.0
    buf = io.BytesIO()
    with wave.open(buf, "wb") as w:
        w.setnchannels(1)
        w.setsampwidth(2)
        w.setframerate(RATE)
        w.writeframes(b"".join(struct.pack("<h", round(s / peak * 0.89 * 32767)) for s in out))
    return buf.getvalue()


def main():
    comp = {
        "version": 1, "width": W, "height": H, "fps": FPS, "duration": DURATION, "background": "#05070D",
        "assets": {
            "inter": {"type": "font", "src": "assets/fonts/Inter-Regular.ttf", "family": "Inter"},
            "inter-bold": {"type": "font", "src": "assets/fonts/Inter-Bold.ttf", "family": "Inter Bold"},
            "score": {"type": "audio", "src": "assets/audio/cinematic-3d-score.wav"},
        },
        "audio": [{"asset": "score"}],
        "loudness": {"target": -16, "truePeak": -1.5},
        "camera": camera(),
        "lights": [
            {"type": "ambient", "color": "#93A4C3", "intensity": 0.2},
            {"type": "directional", "color": "#FFE7C7", "intensity": 1.05, "direction": [-0.35, 1, 0.45], "castShadow": True},
            {"type": "point", "color": "#22D3EE", "intensity": 1.3, "x": 250, "y": 350, "z": 350, "range": 1900},
            {"type": "point", "color": "#E879F9", "intensity": 1.1, "x": 1750, "y": 300, "z": 1350, "range": 1900},
        ],
        "layers": layers(),
    }
    (HERE / "cinematic_3d.json").write_text(json.dumps(comp, indent=1) + "\n")
    audio = HERE / "assets" / "audio" / "cinematic-3d-score.wav"
    audio.write_bytes(score())
    print(f"wrote {HERE / 'cinematic_3d.json'} and {audio}")


if __name__ == "__main__":
    main()
