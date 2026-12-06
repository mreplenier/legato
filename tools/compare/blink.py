#!/usr/bin/env python3
# blink.py OUT.png: the frames LEGATO_SNAPSHOT_FILM wrote next to OUT.png
# (OUT-000.png, …), searched for a blink: a part of the window that changes
# on one frame and is back the next (A, B, A), where a transition only goes
# one way. Squares of 48 px, compared by their mean difference. An edge
# sweeping over flat ground (inside a box, its border, outside) looks the
# same and is not one: the first and last squares must be alike in grain
# too, and the middle one flat (a ground that changes for a frame) or the
# first hold something (a picture that goes and comes back).
import glob
import sys

from PIL import Image, ImageChops, ImageStat

base = sys.argv[1].removesuffix(".png")
files = sorted(glob.glob(f"{glob.escape(base)}-[0-9][0-9][0-9].png"))
frames = [Image.open(f).convert("L") for f in files]
if len(frames) < 3:
    sys.exit(f"{base}: {len(frames)} frames, at least 3 are needed")
W, H, T = *frames[0].size, 48


def diff(a, b):
    return ImageChops.difference(a, b).resize((W // T, H // T), Image.BOX).load()


def spread(img, x, y):
    return ImageStat.Stat(img.crop((x * T, y * T, x * T + T, y * T + T))).stddev[0]


blinks = 0
for k in range(1, len(frames) - 1):
    ab, bc, ac = diff(frames[k - 1], frames[k]), diff(frames[k], frames[k + 1]), diff(frames[k - 1], frames[k + 1])
    hits = [(x * T, y * T) for y in range(H // T) for x in range(W // T)
            if min(ab[x, y], bc[x, y]) >= 6 and ac[x, y] < 0.35 * min(ab[x, y], bc[x, y])
            and abs(spread(frames[k - 1], x, y) - spread(frames[k + 1], x, y)) < 3
            and (spread(frames[k], x, y) < 6 or spread(frames[k - 1], x, y) >= 6)]
    if hits:
        blinks += 1
        print(f"frame {k:03d}: {len(hits)} squares, from {hits[:6]}")
print(f"{base}: {len(frames)} frames, {blinks} with a blink")
sys.exit(1 if blinks else 0)
