"""gif.py FILM.png OUT.gif FIRST [--path "t:x,y;..."] [--keys "t:label;..."]
[--width 1120] [--points 1400] [--fps 30] [--radius 10]: the frames LEGATO_SNAPSHOT_FILM wrote (FILM-000.png…)
as a GIF for the README. Frame n is FIRST + n/60 s after launch (FIRST: the
first event's second), so the pointer is drawn where --path puts it then,
gliding between its points, and each key of --keys shows as a keycap for a
moment; --points is the window's width in points (LEGATO_SNAPSHOT_SIZE), and
--radius the window's corners in points (corners.rs), cut out transparent. Run with $W/venv/bin/python."""

import argparse
import glob
import os
import re

from PIL import Image, ImageDraw, ImageFont

FONT = os.path.join(os.path.dirname(__file__), "../../src/app/fonts/Inter.ttf")

a = argparse.ArgumentParser()
a.add_argument("film")
a.add_argument("out")
a.add_argument("first", type=float)
a.add_argument("--path", default="")
a.add_argument("--keys", default="")
a.add_argument("--width", type=int, default=1120)
a.add_argument("--points", type=int, default=1400)
a.add_argument("--fps", type=int, default=30)
a.add_argument("--radius", type=float, default=10)
args = a.parse_args()

stem = args.film[:-4]
frames = sorted(glob.glob(stem + "-*.png"), key=lambda p: int(re.findall(r"-(\d+)\.png$", p)[0]))
path = [(float(t), float(x), float(y)) for t, xy in (p.split(":") for p in args.path.split(";") if p) for x, y in [xy.split(",")]]
keys = [(float(t), label) for t, label in (k.split(":", 1) for k in args.keys.split(";") if k)]


def pointer(t):
    if not path or t < path[0][0]:
        return None
    for (t0, x0, y0), (t1, x1, y1) in zip(path, path[1:]):
        if t0 <= t < t1:
            u = (t - t0) / (t1 - t0)
            e = u * u * (3 - 2 * u)
            return x0 + (x1 - x0) * e, y0 + (y1 - y0) * e
    return path[-1][1:]


# An arrow in points, tip at (0, 0).
ARROW = [(0, 0), (0, 17), (4.5, 13), (7.5, 20), (10, 19), (7, 12.5), (12.5, 12.5)]


def draw(im, t, scale):
    d = ImageDraw.Draw(im)
    p = pointer(t)
    if p:
        pts = [(p[0] * scale + x * scale * 1.1, p[1] * scale + y * scale * 1.1) for x, y in ARROW]
        d.polygon(pts, fill="black", outline="white", width=max(1, round(scale * 1.6)))
    for t0, label in keys:
        if t0 - 0.05 <= t < t0 + 0.9:
            alpha = min(1.0, (t0 + 0.9 - t) / 0.25)
            font = ImageFont.truetype(FONT, round(22 * scale))
            w = d.textlength(label, font=font) + 36 * scale
            h = 44 * scale
            x, y = (im.width - w) / 2, im.height - h - 70 * scale
            box = Image.new("RGBA", im.size, (0, 0, 0, 0))
            b = ImageDraw.Draw(box)
            b.rounded_rectangle((x, y, x + w, y + h), radius=10 * scale, fill=(28, 28, 34, round(225 * alpha)))
            b.text((x + w / 2, y + h / 2), label, font=font, fill=(255, 255, 255, round(255 * alpha)), anchor="mm")
            im.alpha_composite(box)


step = 60 / args.fps
picked = [frames[round(i * step)] for i in range(int(len(frames) / step))]
out = []
for i, f in enumerate(picked):
    im = Image.open(f).convert("RGBA")
    im = im.resize((args.width, round(im.height * args.width / im.width)), Image.LANCZOS)
    draw(im, args.first + i / args.fps, args.width / args.points)
    out.append(im.convert("RGB"))

# One palette for the whole film, so that what does not move is not written
# again: a median cut of a dozen frames, which gives the greys and the
# accent their nuances, and the strong colours it would lose to their small
# surface (the state dots, the marks), one entry per hue.
sample = out[:: max(1, len(out) // 12)]
board = Image.new("RGB", (out[0].width, out[0].height * len(sample)))
for k, im in enumerate(sample):
    board.paste(im, (0, im.height * k))
hues = {}
for n, c in board.getcolors(1 << 24):
    if max(c) - min(c) > 60:
        key = tuple(v // 24 for v in c)
        if n > hues.get(key, (0,))[0]:
            hues[key] = (n, c)
strong = [c for _, c in sorted(hues.values(), reverse=True)[:64]]
# The last entry is left for the corners: GIF has no partial transparency,
# so their curve is whole pixels.
n = 255 - len(strong)
cut = board.quantize(n, method=Image.Quantize.MEDIANCUT).getpalette()[: n * 3]
palette = Image.new("P", (1, 1))
palette.putpalette(cut + [v for c in strong for v in c] + [0, 0, 0])
corners = Image.new("L", out[0].size, 255)
r = round(args.radius * args.width / args.points)
ImageDraw.Draw(corners).rounded_rectangle((0, 0, corners.width - 1, corners.height - 1), radius=r, fill=0)
gif = [im.quantize(palette=palette, dither=Image.Dither.NONE) for im in out]
for im in gif:
    im.paste(255, mask=corners)
ms = 1000 / args.fps
durations = [round((i + 1) * ms, -1) - round(i * ms, -1) for i in range(len(gif))]
durations[-1] += 1500
gif[0].save(args.out, save_all=True, append_images=gif[1:], duration=durations, loop=0, optimize=True, transparency=255)
print(args.out, len(gif), "frames", os.path.getsize(args.out) // 1024, "KB")
