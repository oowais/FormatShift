"""Pack one or more PNG files into a multi-size Windows .ico (PNG-payload entries, Vista+).

Usage: python packaging/png_to_ico.py <out.ico> <in.png> [more.png ...]

Each entry's dimensions are read from its PNG IHDR. Supply 16/32/48/64/256
renders for a full icon (Inno Setup's recommendation); entries are stored
smallest first.
"""

import struct
import sys


def png_size(data, path):
    if data[:8] != b"\x89PNG\r\n\x1a\n" or data[12:16] != b"IHDR":
        sys.exit(f"{path}: not a PNG file")
    return struct.unpack(">II", data[16:24])


def encode_ico(entries):
    """entries: list of (width, height, png_data)."""
    header = struct.pack("<HHH", 0, 1, len(entries))  # reserved, type=icon, count
    offset = 6 + 16 * len(entries)
    directory = b""
    body = b""
    for w, h, data in entries:
        directory += struct.pack(
            "<BBBBHHII",
            0 if w >= 256 else w,  # width byte: 0 means 256
            0 if h >= 256 else h,  # height byte: 0 means 256
            0,  # palette colors
            0,  # reserved
            1,  # planes
            32,  # bits per pixel
            len(data),
            offset,
        )
        body += data
        offset += len(data)
    return header + directory + body


def main():
    if len(sys.argv) < 3:
        sys.exit("usage: png_to_ico.py <out.ico> <in.png> [more.png ...]")
    out = sys.argv[1]
    entries = []
    for path in sys.argv[2:]:
        with open(path, "rb") as f:
            data = f.read()
        w, h = png_size(data, path)
        entries.append((w, h, data))
    entries.sort(key=lambda e: (e[0], e[1]))
    with open(out, "wb") as f:
        f.write(encode_ico(entries))
    sizes = ", ".join(f"{w}x{h}" for w, h, _ in entries)
    print(f"wrote {out} ({len(entries)} sizes: {sizes})")


if __name__ == "__main__":
    main()
