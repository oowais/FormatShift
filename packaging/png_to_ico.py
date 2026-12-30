"""Convert a PNG file to a Windows .ico (single 256x256 PNG-payload entry, Vista+).

Usage: python packaging/png_to_ico.py <in.png> <out.ico>
"""

import struct
import sys


def encode_ico(png_data):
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
    if len(sys.argv) != 3:
        sys.exit("usage: png_to_ico.py <in.png> <out.ico>")
    with open(sys.argv[1], "rb") as f:
        data = f.read()
    if data[:8] != b"\x89PNG\r\n\x1a\n":
        sys.exit("input is not a PNG file")
    with open(sys.argv[2], "wb") as f:
        f.write(encode_ico(data))
    print(f"wrote {sys.argv[2]} ({len(data)} bytes png payload)")


if __name__ == "__main__":
    main()
