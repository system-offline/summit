"""Render Summit's icon in the Jog-Dial Summit look (Carbon Graphite chassis + Seiko 5 GMT Cobalt/Amethyst bezel
arcs + machined XDJ/CDJ platter ring + razor-sharp mitered twin-peak monogram).

Writes the macOS icon (mac/Resources/icon.png, 1024 px, used by mac/scripts/bundle.sh; Big Sur proportions:
an 824 px rounded square with room around it), and the Android launcher layers (android/app/src/main/res/
mipmap-xxxhdpi): the adaptive foreground and a monochrome silhouette for themed icons. Drawn 4x large and scaled down
so every arc and mitered corner stays razor sharp.

Run with: uv run --with pillow scripts/make_icon.py
"""

import math
from pathlib import Path

from PIL import Image, ImageDraw, ImageFilter

ROOT = Path(__file__).resolve().parent.parent
SS = 4  # supersampling

# Carbon Graphite + Seiko 5 GMT tokens (mac/Sources/SummitUI/Tokens.swift)
BG_TOP = (24, 24, 28)            # #18181C
BG_BOTTOM = (10, 10, 12)         # #0A0A0C
DISC_FILL = (16, 16, 20)
INNER_FILL = (13, 13, 16)
TRACK = (58, 58, 68)
HI = (236, 236, 239)             # #ECECEF
COBALT_FILL = (59, 95, 212)      # #3B5FD4
COBALT_TEXT = (108, 143, 245)    # #6C8FF5
AMETHYST_TEXT = (176, 124, 232)  # #B07CE8
WHITE = (255, 255, 255)


def lerp_rgb(a: tuple[int, int, int], b: tuple[int, int, int], t: float) -> tuple[int, int, int]:
    return tuple(round(x + (y - x) * t) for x, y in zip(a, b))


def _line_intersection(p1, d1, p2, d2):
    """Intersect line (p1 + t*d1) with line (p2 + u*d2). Returns None if nearly parallel."""
    denom = d1[0] * d2[1] - d1[1] * d2[0]
    if abs(denom) < 1e-6:
        return None
    dx = p2[0] - p1[0]
    dy = p2[1] - p1[1]
    t = (dx * d2[1] - dy * d2[0]) / denom
    return (p1[0] + t * d1[0], p1[1] + t * d1[1])


def mitered_polyline_polygon(pts: list[tuple[float, float]], width: float, flat_base_y: float | None = None):
    """Build a single closed polygon representing a sharp miter-joined stroke along `pts`."""
    hw = width / 2.0
    n = len(pts)
    dirs = []
    norms = []
    for i in range(n - 1):
        dx = pts[i + 1][0] - pts[i][0]
        dy = pts[i + 1][1] - pts[i][1]
        length = math.hypot(dx, dy)
        ux, uy = dx / length, dy / length
        dirs.append((ux, uy))
        norms.append((-uy, ux))

    def offset_chain(side: float):
        out = []
        # Start point
        sp = (pts[0][0] + side * hw * norms[0][0], pts[0][1] + side * hw * norms[0][1])
        if flat_base_y is not None and abs(dirs[0][1]) > 1e-4:
            t = (flat_base_y - sp[1]) / dirs[0][1]
            sp = (sp[0] + t * dirs[0][0], flat_base_y)
        out.append(sp)
        # Interior mitered vertices
        for i in range(1, n - 1):
            a = (pts[i][0] + side * hw * norms[i - 1][0], pts[i][1] + side * hw * norms[i - 1][1])
            b = (pts[i][0] + side * hw * norms[i][0], pts[i][1] + side * hw * norms[i][1])
            inter = _line_intersection(a, dirs[i - 1], b, dirs[i])
            if inter is None:
                out.append(a)
            else:
                out.append(inter)
        # End point
        ep = (pts[n - 1][0] + side * hw * norms[-1][0], pts[n - 1][1] + side * hw * norms[-1][1])
        if flat_base_y is not None and abs(dirs[-1][1]) > 1e-4:
            t = (flat_base_y - ep[1]) / dirs[-1][1]
            ep = (ep[0] + t * dirs[-1][0], flat_base_y)
        out.append(ep)
        return out

    left = offset_chain(1.0)
    right = offset_chain(-1.0)
    return left + list(reversed(right))


def background(size: int) -> Image.Image:
    im = Image.new("RGBA", (size, size), (0, 0, 0, 255))
    d = ImageDraw.Draw(im)
    for y in range(size):
        t = y / max(1, size - 1)
        d.line([(0, y), (size, y)], fill=lerp_rgb(BG_TOP, BG_BOTTOM, t) + (255,))
    # Subtle top anodized sheen
    sheen = Image.new("RGBA", (size, size), (0, 0, 0, 0))
    ImageDraw.Draw(sheen).ellipse([size * 0.05, -size * 0.45, size * 0.95, size * 0.45], fill=(255, 255, 255, 14))
    im = Image.alpha_composite(im, sheen.filter(ImageFilter.GaussianBlur(size * 0.14)))
    # Restrained center Cobalt undertone
    glow = Image.new("RGBA", (size, size), (0, 0, 0, 0))
    cx, cy, r = size * 0.5, size * 0.5, size * 0.45
    ImageDraw.Draw(glow).ellipse([cx - r, cy - r, cx + r, cy + r], fill=COBALT_FILL + (26,))
    return Image.alpha_composite(im, glow.filter(ImageFilter.GaussianBlur(r * 0.55)))


def peak_points(s: float) -> list[tuple[float, float]]:
    cx, cy = s * 0.5, s * 0.5
    return [
        (cx - s * 0.195, cy + s * 0.105),
        (cx - s * 0.068, cy - s * 0.060),
        (cx - s * 0.002, cy + s * 0.015),
        (cx + s * 0.072, cy - s * 0.135),
        (cx + s * 0.198, cy + s * 0.105),
    ]


def emblem(s: int) -> Image.Image:
    """Full Jog-Dial Summit artwork on transparent RGBA."""
    ov = Image.new("RGBA", (s, s), (0, 0, 0, 0))
    d = ImageDraw.Draw(ov)
    cx, cy = s * 0.5, s * 0.5

    # Outer dark machined platter disc
    r_disc = s * 0.385
    d.ellipse([cx - r_disc, cy - r_disc, cx + r_disc, cy + r_disc], fill=DISC_FILL + (255,))

    # Subtle vinyl/platter concentric grooves
    for frac in (0.355, 0.335, 0.315):
        r = s * frac
        d.ellipse([cx - r, cy - r, cx + r, cy + r], outline=(255, 255, 255, 11), width=max(1, round(s * 0.0025)))

    # Seiko 5 GMT dual-tone bezel arc
    r_arc = s * 0.385
    w_arc = round(s * 0.020)
    d.ellipse([cx - r_arc, cy - r_arc, cx + r_arc, cy + r_arc], outline=TRACK + (255,), width=w_arc)
    d.arc([cx - r_arc, cy - r_arc, cx + r_arc, cy + r_arc], start=-78, end=52, fill=COBALT_TEXT + (255,), width=w_arc)
    d.arc([cx - r_arc, cy - r_arc, cx + r_arc, cy + r_arc], start=118, end=222, fill=AMETHYST_TEXT + (235,), width=w_arc)

    # Crisp inner machined ring (PKJogRingView DNA)
    r_in = s * 0.285
    d.ellipse([cx - r_in, cy - r_in, cx + r_in, cy + r_in], fill=INNER_FILL + (255,), outline=HI + (195,), width=max(1, round(s * 0.009)))

    # 12 o'clock cue/playhead marker notch
    tw, th = s * 0.026, s * 0.044
    d.rectangle([cx - tw / 2, cy - r_arc + s * 0.028, cx + tw / 2, cy - r_arc + s * 0.028 + th], fill=HI + (255,))

    # 11 radial index ticks (3 cardinal brighter, 8 minor subtler)
    for deg in range(0, 360, 30):
        if deg == 270:
            continue
        ang = math.radians(deg)
        r0 = s * (0.320 if deg % 90 == 0 else 0.334)
        r1 = s * 0.352
        col = HI + (110 if deg % 90 == 0 else 55,)
        d.line(
            [(cx + math.cos(ang) * r0, cy + math.sin(ang) * r0), (cx + math.cos(ang) * r1, cy + math.sin(ang) * r1)],
            fill=col,
            width=max(1, round(s * (0.007 if deg % 90 == 0 else 0.0045))),
        )

    # Subtle Cobalt right-slope facet under main peak
    pts = peak_points(s)
    base_y = cy + s * 0.105
    d.polygon([pts[3], (cx + s * 0.015, base_y), pts[4]], fill=COBALT_FILL + (95,))

    # Razor-sharp mitered twin-peak monogram
    poly = mitered_polyline_polygon(pts, width=s * 0.026, flat_base_y=base_y)
    d.polygon(poly, fill=HI + (255,))

    # Precision Cobalt baseline bar
    bar_h = max(1, round(s * 0.011))
    bar_y = cy + s * 0.152
    d.rectangle([cx - s * 0.155, bar_y, cx + s * 0.155, bar_y + bar_h], fill=COBALT_TEXT + (225,))
    return ov


def render_mac_icon(out_path: Path):
    size = 824
    big = size * SS
    art = Image.alpha_composite(background(big), emblem(big))

    # Crisp 1.5 px machined bezel rim inside squircle
    rim = Image.new("RGBA", (big, big), (0, 0, 0, 0))
    ImageDraw.Draw(rim).rounded_rectangle(
        [2 * SS, 2 * SS, big - 2 * SS, big - 2 * SS],
        radius=183 * SS,
        outline=(255, 255, 255, 34),
        width=round(1.6 * SS),
    )
    art = Image.alpha_composite(art, rim).resize((size, size), Image.LANCZOS)

    mask = Image.new("L", (big, big), 0)
    ImageDraw.Draw(mask).rounded_rectangle([0, 0, big - 1, big - 1], radius=185 * SS, fill=255)
    art.putalpha(mask.resize((size, size), Image.LANCZOS))

    mac = Image.new("RGBA", (1024, 1024), (0, 0, 0, 0))
    shadow = Image.new("RGBA", (1024, 1024), (0, 0, 0, 0))
    ImageDraw.Draw(shadow).rounded_rectangle([100, 114, 924, 938], radius=185, fill=(0, 0, 0, 120))
    mac = Image.alpha_composite(mac, shadow.filter(ImageFilter.GaussianBlur(16)))
    mac.alpha_composite(art, (100, 100))
    mac.save(out_path)
    print(out_path)


def render_android_icons(res_dir: Path):
    res_dir.mkdir(parents=True, exist_ok=True)
    big = 432 * SS
    inner_s = 316 * SS

    # Adaptive foreground: Carbon Graphite field to edges + Jog-Dial Summit centered inside safe zone
    fg = background(big)
    mark = emblem(inner_s)
    fg.alpha_composite(mark, ((big - inner_s) // 2, (big - inner_s) // 2))
    fg.resize((432, 432), Image.LANCZOS).save(res_dir / "ic_launcher_foreground.png")

    # Monochrome silhouette (outer ring, 12-o'clock marker, inner ring, mitered peak, baseline)
    m = Image.new("L", (inner_s, inner_s), 0)
    d = ImageDraw.Draw(m)
    cx, cy = inner_s * 0.5, inner_s * 0.5

    r_arc = inner_s * 0.385
    w_arc = round(inner_s * 0.028)
    d.ellipse([cx - r_arc, cy - r_arc, cx + r_arc, cy + r_arc], outline=255, width=w_arc)

    tw, th = inner_s * 0.032, inner_s * 0.052
    d.rectangle([cx - tw / 2, cy - r_arc + inner_s * 0.032, cx + tw / 2, cy - r_arc + inner_s * 0.032 + th], fill=255)

    r_in = inner_s * 0.285
    d.ellipse([cx - r_in, cy - r_in, cx + r_in, cy + r_in], outline=255, width=round(inner_s * 0.015))

    pts = peak_points(inner_s)
    base_y = cy + inner_s * 0.105
    d.polygon(mitered_polyline_polygon(pts, width=inner_s * 0.034, flat_base_y=base_y), fill=255)

    bar_h = round(inner_s * 0.018)
    bar_y = cy + inner_s * 0.152
    d.rectangle([cx - inner_s * 0.155, bar_y, cx + inner_s * 0.155, bar_y + bar_h], fill=255)

    mono = Image.new("RGBA", (432, 432), (0, 0, 0, 0))
    white = Image.new("RGBA", (316, 316), WHITE + (255,))
    white.putalpha(m.resize((316, 316), Image.LANCZOS))
    mono.alpha_composite(white, ((432 - 316) // 2, (432 - 316) // 2))
    mono.save(res_dir / "ic_launcher_monochrome.png")
    print(res_dir)


if __name__ == "__main__":
    render_mac_icon(ROOT / "mac/Resources/icon.png")
    render_android_icons(ROOT / "android/app/src/main/res/mipmap-xxxhdpi")
