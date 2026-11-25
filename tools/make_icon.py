#!/usr/bin/env python3
"""Draws the 考拉考卡 app icon (1024x1024 PNG) without any image library.

Three memory cards fanned on a charcoal tile (the 白卡 logo, ui/img/logo.svg), flat colours.
The geometry is the logo's own 256-unit drawing, scaled onto the macOS icon tile (824 px at 100,100).
Shapes are drawn with signed distances for smooth edges.

    python3 -I tools/make_icon.py src-tauri/icon-source.png
    cargo tauri icon src-tauri/icon-source.png
"""

import math
import struct
import sys
import zlib

N = 1024


def clamp(v, lo=0.0, hi=1.0):
    return lo if v < lo else hi if v > hi else v


def sd_round_rect(x, y, cx, cy, hw, hh, r):
    qx = abs(x - cx) - hw + r
    qy = abs(y - cy) - hh + r
    ox, oy = max(qx, 0.0), max(qy, 0.0)
    return math.hypot(ox, oy) + min(max(qx, qy), 0.0) - r


def cover(d):
    return clamp(0.5 - d)


def lerp(a, b, t):
    return tuple(a[i] + (b[i] - a[i]) * t for i in range(len(a)))


def hex_rgb(h):
    return tuple(int(h[i:i + 2], 16) for i in (1, 3, 5))


TILE = hex_rgb("#2a2a31")
PIN = hex_rgb("#f3c3a0")
# (rotation in degrees about (155, 310), colour), back to front; each card is then moved by (100, 80)
CARDS = [(-20, hex_rgb("#e0671c")), (-9, hex_rgb("#f7bd92")), (3, hex_rgb("#ffffff"))]
PINS = [(42 + i * 20, 18, 11, 32) for i in range(5)]  # x, y, width, height on the front card
SCALE = 824 / 256  # logo units -> icon pixels


def sd_card(x, y):
    """A 150 x 220 card, corners rounded 12, top-left corner cut at 30, drawn with a 6-unit stroke."""
    box = sd_round_rect(x, y, 75, 110, 75, 110, 12)
    cut = (30 - (x + y)) / math.sqrt(2)
    return max(box, cut) - 3


def to_card(u, v, deg):
    """Logo point -> the card's own coordinates (inverse of rotate(deg 155 310) translate(100 80))."""
    a = math.radians(-deg)
    dx, dy = u - 155, v - 310
    return (dx * math.cos(a) - dy * math.sin(a) + 155 - 100, dx * math.sin(a) + dy * math.cos(a) + 310 - 80)


def pixel(x, y):
    a_tile = cover(sd_round_rect(x, y, 512, 512, 412, 412, 186))
    if a_tile == 0:
        return (0, 0, 0, 0)
    u, v = (x - 100) / SCALE, (y - 100) / SCALE
    col = TILE
    for i, (deg, fill) in enumerate(CARDS):
        cx, cy = to_card(u, v, deg)
        col = lerp(col, fill, cover(sd_card(cx, cy) * SCALE))
        if i == len(CARDS) - 1:
            for px, py, pw, ph in PINS:
                d = sd_round_rect(cx, cy, px + pw / 2, py + ph / 2, pw / 2, ph / 2, pw / 2)
                col = lerp(col, PIN, cover(d * SCALE))
    return (round(col[0]), round(col[1]), round(col[2]), round(255 * a_tile))


def write_png(path, rows):
    raw = b"".join(b"\x00" + bytes(r) for r in rows)

    def chunk(tag, data):
        c = struct.pack(">I", len(data)) + tag + data
        return c + struct.pack(">I", zlib.crc32(tag + data) & 0xFFFFFFFF)

    png = b"\x89PNG\r\n\x1a\n"
    png += chunk(b"IHDR", struct.pack(">IIBBBBB", N, N, 8, 6, 0, 0, 0))
    png += chunk(b"IDAT", zlib.compress(raw, 9))
    png += chunk(b"IEND", b"")
    with open(path, "wb") as f:
        f.write(png)


def main():
    out = sys.argv[1] if len(sys.argv) > 1 else "icon-source.png"
    rows = []
    for y in range(N):
        row = bytearray()
        for x in range(N):
            row.extend(pixel(x + 0.5, y + 0.5))
        rows.append(row)
    write_png(out, rows)
    print(out)


if __name__ == "__main__":
    main()
