#!/usr/bin/env python3
"""Generate the FormatShift AppImage icon (original artwork, clean-room).

Draws a 256x256 RGBA icon: violet rounded square (app accent #7C3AED)
with a lighter diagonal "shift" band and a bold white geometric "F".
Writes a valid PNG using only zlib/struct (no PIL dependency) and
re-parses it afterwards to verify structure and CRCs.

Usage: python3 packaging/appimage/make_icon.py [output.png]
"""

import struct
import sys
import zlib

SIZE = 256
RADIUS = 56
VIOLET = (124, 58, 237, 255)       # #7C3AED app accent
VIOLET_LIGHT = (139, 92, 246, 255)  # #8B5CF6 shift band
WHITE = (255, 255, 255, 255)
TRANSPARENT = (0, 0, 0, 0)


def in_rounded_rect(x, y, size, radius):
    """Point-in-rounded-rect test (supersampled edges are unnecessary here)."""
    if radius <= 0:
        return 0 <= x < size and 0 <= y < size
    cx = min(max(x, radius), size - 1 - radius)
    cy = min(max(y, radius), size - 1 - radius)
    dx = x - cx
    dy = y - cy
    return dx * dx + dy * dy <= radius * radius


def build_pixels():
    px = [[TRANSPARENT] * SIZE for _ in range(SIZE)]
    for y in range(SIZE):
        for x in range(SIZE):
            if not in_rounded_rect(x, y, SIZE, RADIUS):
                continue
            # Diagonal "shift" band: lighter violet stripe, bottom-left to
            # top-right, ~28px wide, clipped by the rounded rect.
            band = abs((x + (SIZE - 1 - y)) - (SIZE - 1)) <= 14
            px[y][x] = VIOLET_LIGHT if band else VIOLET
    # Bold geometric "F" in white.
    def rect(x0, y0, x1, y1):
        for y in range(y0, y1):
            for x in range(x0, x1):
                if in_rounded_rect(x, y, SIZE, RADIUS):
                    px[y][x] = WHITE
    rect(84, 60, 108, 196)   # stem
    rect(84, 60, 172, 84)    # top bar
    rect(84, 118, 156, 142)  # middle bar
    return px


def chunk(tag, data):
    return (
        struct.pack(">I", len(data))
        + tag
        + data
        + struct.pack(">I", zlib.crc32(tag + data) & 0xFFFFFFFF)
    )


def encode_png(px):
    raw = b"".join(
        b"\x00" + b"".join(bytes(p) for p in row) for row in px
    )
    ihdr = struct.pack(">IIBBBBB", SIZE, SIZE, 8, 6, 0, 0, 0)  # RGBA8
    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", ihdr)
        + chunk(b"IDAT", zlib.compress(raw, 9))
        + chunk(b"IEND", b"")
    )


def verify_png(data):
    assert data[:8] == b"\x89PNG\r\n\x1a\n", "bad signature"
    pos = 8
    seen = set()
    while pos < len(data):
        (length,) = struct.unpack(">I", data[pos : pos + 4])
        tag = data[pos + 4 : pos + 8]
        body = data[pos + 8 : pos + 8 + length]
        (crc,) = struct.unpack(">I", data[pos + 8 + length : pos + 12 + length])
        assert zlib.crc32(tag + body) & 0xFFFFFFFF == crc, f"bad CRC in {tag}"
        seen.add(tag)
        pos += 12 + length
    assert seen == {b"IHDR", b"IDAT", b"IEND"}, f"unexpected chunks: {seen}"
    (w, h, depth, color) = struct.unpack(">IIBB", data[16:26])
    assert (w, h, depth, color) == (SIZE, SIZE, 8, 6), "bad IHDR"
    # Decompress IDAT and confirm scanline count.
    idat_start = data.index(b"IDAT") + 4
    (idat_len,) = struct.unpack(">I", data[idat_start - 8 : idat_start - 4])
    raw = zlib.decompress(data[idat_start : idat_start + idat_len])
    assert len(raw) == SIZE * (1 + SIZE * 4), "bad raw size"


def encode_ico(png_data):
    """ICO container with a single 256x256 PNG-compressed entry (Vista+)."""
    header = struct.pack("<HHH", 0, 1, 1)  # reserved, type=icon, count=1
    entry = struct.pack(
        "<BBBBHHII",
        0,  # width byte: 0 means 256
        0,  # height byte: 0 means 256
        0,  # palette colors
        0,  # reserved
        1,  # planes
        32,  # bits per pixel
        len(png_data),
        6 + 16,  # data offset: header + one entry
    )
    return header + entry + png_data


def main():
    out = sys.argv[1] if len(sys.argv) > 1 else "packaging/appimage/formatshift.png"
    data = encode_png(build_pixels())
    verify_png(data)
    with open(out, "wb") as f:
        f.write(data)
    ico_out = out.rsplit(".", 1)[0] + ".ico"
    with open(ico_out, "wb") as f:
        f.write(encode_ico(data))
    print(f"wrote {out} and {ico_out} ({len(data)} bytes png, verified)")


if __name__ == "__main__":
    main()
