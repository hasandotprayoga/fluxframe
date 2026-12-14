#!/usr/bin/env python3
"""Generate the M4 audio demo: examples/audio_demo.json plus two synthesized
WAV files in examples/assets/audio/ (deterministic, no third-party assets).

Run: python3 -I examples/audio_demo.py
The beat track has a kick at every 0.5 s (120 BPM). The ring pulses on the
same beats, so audio/visual alignment can be checked by eye and by ear.
"""
import io
import json
import math
import pathlib
import struct
import sys
import wave

HERE = pathlib.Path(sys.argv[0]).resolve().parent
RATE = 44_100  # deliberately not 48 kHz: the encoder resamples
FPS, DURATION, BEAT = 30, 4, 0.5


def wav(samples, channels=1):
    buf = io.BytesIO()
    with wave.open(buf, "wb") as w:
        w.setnchannels(channels)
        w.setsampwidth(2)
        w.setframerate(RATE)
        w.writeframes(b"".join(struct.pack("<h", max(-32767, min(32767, round(v * 32767)))) for v in samples))
    return buf.getvalue()


def kick(t):
    """Pitch-dropping sine with a fast exponential decay."""
    if t < 0 or t > 0.35:
        return 0.0
    phase = 2 * math.pi * (45 * t + 90 * (1 - math.exp(-t * 30)) / 30)
    return 0.8 * math.exp(-t * 12) * math.sin(phase)


def beat_track(seconds):
    n = int(seconds * RATE)
    return [kick((i / RATE) % BEAT) for i in range(n)]


def pad_track(seconds):
    """A minor triad with a slow attack and release."""
    n = int(seconds * RATE)
    freqs = (220.0, 261.63, 329.63)
    out = []
    for i in range(n):
        t = i / RATE
        env = min(1.0, t / 0.4, (seconds - t) / 0.4)
        out.append(0.15 * env * sum(math.sin(2 * math.pi * f * t) for f in freqs))
    return out


def K(t, v, e=None):
    k = {"time": round(t, 4), "value": v}
    if e is not None:
        k["easing"] = e
    return k


def pulse_keys(lo, hi):
    """hi on every beat, decaying to lo before the next one (beats at k * BEAT)."""
    keys = []
    beats = int(DURATION / BEAT)
    for b in range(beats):
        t = b * BEAT
        keys.append(K(t, hi, "easeOutCubic"))
        keys.append(K(t + BEAT * 0.6, lo))
        if b + 1 < beats:
            keys.append(K(t + BEAT - 1 / FPS, lo))  # hold, then jump to hi on the next beat
    return keys


def main():
    audio_dir = HERE / "assets" / "audio"
    audio_dir.mkdir(parents=True, exist_ok=True)
    (audio_dir / "beat-120bpm.wav").write_bytes(wav(beat_track(DURATION)))
    (audio_dir / "pad-a-minor.wav").write_bytes(wav(pad_track(5)))

    c = {
        "version": 1, "width": 720, "height": 720, "fps": FPS, "duration": DURATION, "background": "#0B1020",
        "assets": {
            "inter-bold": {"type": "font", "src": "assets/fonts/Inter-Bold.ttf", "family": "Inter Bold"},
            "beat": {"type": "audio", "src": "assets/audio/beat-120bpm.wav"},
            "pad": {"type": "audio", "src": "assets/audio/pad-a-minor.wav"},
        },
        "audio": [
            {"asset": "beat"},
            {"asset": "pad", "start": 0.5, "trimStart": 0.5, "duration": 3.5, "gainDb": -6},
        ],
        "layers": [
            {"id": "glow", "type": "ellipse", "x": 360, "y": 330, "width": 360, "height": 360, "anchor": "center",
             "color": "#7C3AED", "effects": [{"type": "blur", "sigma": 40}], "blendMode": "add",
             "animations": [{"property": "opacity", "keyframes": pulse_keys(0.25, 0.9)}]},
            {"id": "ring", "type": "ellipse", "x": 360, "y": 330, "width": 240, "height": 240, "anchor": "center",
             "stroke": {"color": "#E9D5FF", "width": 10},
             "animations": [{"property": "scale", "keyframes": pulse_keys(1.0, 1.18)}]},
            {"id": "title", "type": "text", "text": "120 BPM", "fontFamily": "Inter Bold", "fontSize": 64,
             "color": "#F8FAFC", "x": 360, "y": 330, "anchor": "center"},
            {"id": "caption", "type": "text", "text": "kick on every beat · pad from 0.5 s", "fontFamily": "Inter Bold",
             "fontSize": 26, "color": "#94A3B8", "x": 360, "y": 600, "anchor": "center"},
        ],
    }
    (HERE / "audio_demo.json").write_text(json.dumps(c, indent=1, ensure_ascii=False) + "\n")
    print("examples/audio_demo.json")


if __name__ == "__main__":
    main()
