#!/usr/bin/env python3
"""Draws the 考拉考卡 app icon (1024x1024 PNG) without any image library.

An orange rounded square (insblocks accent gradient) with a white memory card and a check mark:
the card was copied and verified. Shapes are drawn with signed distances for smooth edges.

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


def sd_convex(x, y, pts):
    """Signed distance to a convex polygon given clockwise (screen coords): max of edge distances."""
    d = -1e9
    n = len(pts)
    for i in range(n):
        x1, y1 = pts[i]
        x2, y2 = pts[(i + 1) % n]
        ex, ey = x2 - x1, y2 - y1
        length = math.hypot(ex, ey)
        # outward normal for clockwise points in screen space (y down)
        nx, ny = ey / length, -ex / length
        d = max(d, (x - x1) * nx + (y - y1) * ny)
    return d


def sd_convex_rounded(x, y, pts):
    """Exact distance outside a convex polygon (distance to its edges), negative inside."""
    inside = sd_convex(x, y, pts)
    if inside <= 0:
        return inside
    n = len(pts)
    return min(sd_segment(x, y, *pts[i], *pts[(i + 1) % n], 0) for i in range(n))


def sd_segment(x, y, ax, ay, bx, by, r):
    px, py = x - ax, y - ay
    vx, vy = bx - ax, by - ay
    t = clamp((px * vx + py * vy) / (vx * vx + vy * vy))
    return math.hypot(px - vx * t, py - vy * t) - r


def cover(d):
    return clamp(0.5 - d)


def lerp(a, b, t):
    return tuple(a[i] + (b[i] - a[i]) * t for i in range(len(a)))


TOP = (247, 146, 46)
BOTTOM = (218, 82, 10)
WHITE = (255, 255, 255)
ACCENT = (234, 95, 16)

# the card outline inset by CARD_R, then grown back by CARD_R: rounded corners
# (outer shape: (352,286) (604,286) (672,354) (672,738) (352,738), clockwise, clipped corner)
CARD_R = 18
CARD = [(370, 304), (596.5, 304), (654, 361.5), (654, 720), (370, 720)]
NOTCHES = [(408 + k * 52, 286, 22, 92) for k in range(3)]  # x, top, width, height
CHECK = [(424, 560), (498, 634), (614, 494)]


def pixel(x, y):
    # base tile
    d_tile = sd_round_rect(x, y, 512, 512, 412, 412, 186)
    a_tile = cover(d_tile)
    if a_tile == 0:
        return (0, 0, 0, 0)
    t = clamp((y - 100) / 824)
    col = lerp(TOP, BOTTOM, t)
    # soft top sheen
    sheen = clamp(1 - (y - 100) / 360) * 0.10
    col = lerp(col, WHITE, sheen)
    # card body (rounded by shrinking and growing)
    d_card = sd_convex_rounded(x, y, CARD) - CARD_R
    a_card = cover(d_card)
    for nx, ny, nw, nh in NOTCHES:
        d_n = sd_round_rect(x, y, nx + nw / 2, ny + nh / 2, nw / 2, nh / 2, 6)
        a_card = min(a_card, 1 - cover(d_n))
    col = lerp(col, WHITE, a_card)
    # check mark on the card
    d_check = min(
        sd_segment(x, y, *CHECK[0], *CHECK[1], 22),
        sd_segment(x, y, *CHECK[1], *CHECK[2], 22),
    )
    col = lerp(col, ACCENT, cover(d_check) * a_card)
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
