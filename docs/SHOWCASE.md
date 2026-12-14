# Showcase (M2B.5)

Five original scenes, each 4 s at 30 fps (120 frames), rendered by the serial Skia CPU renderer and encoded to H.264 by FFmpeg. The sources are `examples/showcase-*.json`, written by `python3 -I examples/showcase.py` (a plain generator that outputs canonical JSON). Assets are in `examples/assets` (provenance in its README). Sample frames are in `docs/showcase/`.

```sh
fluxframe render examples/showcase-brand-reveal.json -o out/brand-reveal.mp4
fluxframe frame examples/showcase-brand-reveal.json --frame 70 -o out/brand-reveal-70.png
```

| Scene | Size | Features used (exactly) | Samples |
|---|---|---|---|
| Brand reveal | 1920x1080 | radial gradient fill; ellipse with `blur` effect + `add` blend + animated opacity/scale (glow); stroke-only ellipse with animated `strokeWidth`; image with `spring` scale and rotation; text `clusterAnimation` (opacity, y, rotation; stagger 0.05 s); blurred rect with `add` blend, `start`/`end` and a `cubicBezier` x track (light streak); text y/opacity | f015, f040, f070, f119 |
| Kinetic typography | 1920x1080 | three `clusterAnimation` styles (spring drop with rotation; back-out `cubicBezier` scale pop; fast per-cluster fade); group with animated `scaleX` (underline); group exit with opacity + scale + animated `effects[0].sigma` blur | f012, f045, f075, f108 |
| Animated chart | 1920x1080 | groups at the baseline with animated `scaleY` (bars grow up from the group origin), rects with vertical linear gradients and `cornerRadius`; path grid/axis/trend line strokes (round caps and joins); value labels; ellipse dots with staggered back-out scale; animated drop-`shadow` sigma as a glow on the peak bar; spring "Peak" badge | f020, f045, f080, f119 |
| Product ad | 1080x1920 | linear gradient background; blurred ellipses with `screen` blend drifting; group with rounded-rect `clipPath` then `shadow` (clip → effects order) and spring scale; image `fit: cover` with a slow scale; rotated badge group (ellipse + stroke + text) with spring pop; headline `clusterAnimation`; multiline centered text (`\n`, `maxWidth`, `lineHeight`); CTA group with gradient pill, shadow and a pulsing scale track | f015, f045, f080, f119 |
| UI card transition | 1920x1080 | app shell (rects, text); three card groups with shadows and staggered slide-in; card → panel expand via `scaleX`/`scaleY`/`y` on a rect (the anchor is the center); background group blur with animated `effects[0].sigma`; dim overlay opacity; progress bar as a group `scaleX`; toggle with a spring knob and a crossfaded pill | f015, f057, f080, f119 |

## Not used or not supported here
Video layers, audio (M4), masks with animated paths, text on path, rich text, and per-word animation. Corner radius is scaled with its rect during the card → panel expand; there is no layout engine that reflows content. The panel's content fades in after the expand. Fonts are Inter Regular/Bold only.

## Baseline
Measured numbers are in docs/PROGRESS.md (M2B.5) with the raw run directory. They are serial CPU numbers from one machine and do not compare against any other tool.
