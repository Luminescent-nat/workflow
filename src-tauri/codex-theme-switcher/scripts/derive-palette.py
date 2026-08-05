#!/usr/bin/env python3
"""Derive a theme palette + terminal scheme from a user-provided image.

Usage:
    derive-palette.py <image> [--accent #rrggbb] [--out-image <path>]

Prints a JSON object to stdout:
    {"accent": ..., "surface": ..., "ink": ..., "terminal": {...}}

- accent: the most visually prominent saturated color in the image
  (overridable with --accent).
- surface/ink: readable light/dark companions derived from the accent.
- terminal scheme: contrast-checked 16-color scheme (WCAG), reusing the
  derivation logic from generate-themes.py.
- --out-image: re-encode the source image as PNG at this path.
"""
import argparse
import importlib.util
import json
import os
import sys

# generate-themes.py is not importable by name (hyphen); load it explicitly.
_spec = importlib.util.spec_from_file_location(
    "generate_themes", os.path.join(os.path.dirname(os.path.abspath(__file__)), "generate-themes.py")
)
_gt = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(_gt)
derive_terminal_scheme = _gt.derive_terminal_scheme
mix = _gt.mix
contrast_ratio = _gt.contrast_ratio
darken = _gt.darken
lighten = _gt.lighten
CSS_TEMPLATE = _gt.CSS_TEMPLATE
JS_TEMPLATE = _gt.JS_TEMPLATE

from PIL import Image  # noqa: E402


def rgb_to_hex(rgb) -> str:
    return "#{:02x}{:02x}{:02x}".format(*rgb[:3])


def prominent_accent(image_path: str) -> str:
    img = Image.open(image_path).convert("RGB")
    img.thumbnail((200, 200))
    # Quantize down to a small palette and score by saturation with a
    # lightness sweet-spot (neither washed out nor too dark to be a theme color).
    quantized = img.quantize(colors=16, method=Image.MEDIANCUT).convert("RGB")
    colors = quantized.getcolors(200 * 200) or []
    best, best_score = None, -1.0
    for count, rgb in colors:
        r, g, b = [c / 255.0 for c in rgb]
        mx, mn = max(r, g, b), min(r, g, b)
        lightness = (mx + mn) / 2
        saturation = 0.0 if mx == mn else (mx - mn) / (1 - abs(2 * lightness - 1) or 1e-6)
        score = count * saturation * (1.0 - abs(lightness - 0.55))
        if score > best_score:
            best, best_score = rgb, score
    if best is None:
        # Fall back to the average color.
        small = img.resize((1, 1))
        best = small.getpixel((0, 0))
    return rgb_to_hex(best)


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("image")
    parser.add_argument("--accent")
    parser.add_argument("--out-image")
    parser.add_argument("--css-out", help="directory to write theme.css/inject.js (Codex-specific injection assets)")
    parser.add_argument("--css-id", default="custom", help="theme id used as CSS class suffix")
    parser.add_argument("--label", default="", help="theme display name embedded in generated CSS")
    args = parser.parse_args()

    accent = args.accent or prominent_accent(args.image)
    surface = mix(accent, "#ffffff", 0.92)
    ink = darken(accent, 0.45)

    preview = {"accent": accent, "surface": surface, "ink": ink}
    scheme = derive_terminal_scheme("custom", preview)

    # Contrast validation (same bar as generate-themes.py).
    fg_ratio = contrast_ratio(scheme["foreground"], scheme["background"])
    if fg_ratio < 7.0:
        raise SystemExit(f"foreground/background contrast {fg_ratio:.2f} < 7.0")
    ansi_names = ["black", "red", "green", "yellow", "blue", "purple", "cyan", "white"]
    ratios = {n: contrast_ratio(scheme[n], scheme["background"]) for n in ansi_names}
    worst = min(ratios, key=ratios.get)
    if ratios[worst] < 4.5:
        raise SystemExit(f"ANSI '{worst}' contrast {ratios[worst]:.2f} < 4.5")

    terminal = {
        "scheme": scheme,
        "backgroundImage": "art.png",
        "backgroundImageOpacity": 0.15,
        "backgroundImageAlignment": "bottomRight",
    }

    if args.out_image:
        img = Image.open(args.image)
        if img.mode in ("RGBA", "LA", "P"):
            img = img.convert("RGBA")
        else:
            img = img.convert("RGB")
        img.save(args.out_image, "PNG")

    if args.css_out:
        # Generate the Codex-specific injection assets from the shared template
        # so custom themes also theme the ChatGPT desktop app properly.
        vars_map = {
            "id": args.css_id,
            "ink": ink,
            "primary": accent,
            "secondary": lighten(accent, 0.25),
            "surface": surface,
            "light": mix(surface, "#ffffff", 0.5),
            "dark": darken(accent, 0.3),
            "accent": lighten(accent, 0.35),
            "glow": accent,
            "emblem": "✦",
            "label": args.label or "Custom",
            "signature": f"{args.label or 'Custom'} ✦",
            "tagline": "自定义主题",
            "art_position": "50",
        }
        css, js = CSS_TEMPLATE, JS_TEMPLATE
        for key, value in vars_map.items():
            css = css.replace("{{" + key + "}}", value)
            js = js.replace("{{" + key + "}}", value)
        with open(os.path.join(args.css_out, "theme.css"), "w", encoding="utf-8") as f:
            f.write(css)
        with open(os.path.join(args.css_out, "inject.js"), "w", encoding="utf-8") as f:
            f.write(js)

    print(json.dumps({**preview, "terminal": terminal}, ensure_ascii=False))
    return 0


if __name__ == "__main__":
    sys.exit(main())
