"""Validate icon files: PNG structure/dimensions and ICO structure/payloads.

Usage: python packaging/validate_icon.py <file.png|file.ico> [more files ...]
Exits non-zero on the first invalid file.
"""

import struct
import sys
import zlib

PNG_SIG = b"\x89PNG\r\n\x1a\n"


def fail(msg):
    sys.exit(f"INVALID: {msg}")


def validate_png(path):
    with open(path, "rb") as f:
        data = f.read()
    if data[:8] != PNG_SIG:
        fail(f"{path}: bad PNG signature")
    if data[12:16] != b"IHDR":
        fail(f"{path}: missing IHDR")
    w, h = struct.unpack(">II", data[16:24])
    bit_depth, color_type = data[24], data[25]
    if bit_depth != 8 or color_type != 6:
        fail(f"{path}: expected 8-bit RGBA, got depth={bit_depth} type={color_type}")
    idat = b""
    i = 8
    while i + 12 <= len(data):
        ln, typ = struct.unpack(">I4s", data[i : i + 8])
        if typ == b"IDAT":
            idat += data[i + 8 : i + 8 + ln]
        i += 12 + ln
    try:
        raw = zlib.decompress(idat)
    except zlib.error as e:
        fail(f"{path}: IDAT does not decompress: {e}")
    if len(raw) != (w * 4 + 1) * h:
        fail(f"{path}: unexpected raw image size {len(raw)}")
    print(f"OK {path}: PNG {w}x{h} RGBA, IDAT verifies")
    return w, h


def validate_ico(path, expected_sizes=None):
    with open(path, "rb") as f:
        data = f.read()
    if len(data) < 6:
        fail(f"{path}: too short for ICO header")
    reserved, typ, count = struct.unpack("<HHH", data[:6])
    if reserved != 0 or typ != 1 or count < 1:
        fail(f"{path}: bad ICO header (reserved={reserved} type={typ} count={count})")
    sizes = []
    for i in range(count):
        e = data[6 + 16 * i : 6 + 16 * (i + 1)]
        if len(e) < 16:
            fail(f"{path}: truncated directory entry {i}")
        w = e[0] or 256
        h = e[1] or 256
        ln, off = struct.unpack("<II", e[8:16])
        payload = data[off : off + ln]
        if len(payload) != ln or payload[:8] != PNG_SIG:
            fail(f"{path}: entry {i} payload is not a complete PNG")
        pw, ph = struct.unpack(">II", payload[16:24])
        if (pw, ph) != (w, h):
            fail(f"{path}: entry {i} directory says {w}x{h} but payload says {pw}x{ph}")
        sizes.append((w, h))
    if expected_sizes and sorted(sizes) != sorted(expected_sizes):
        fail(f"{path}: sizes {sorted(sizes)} != expected {sorted(expected_sizes)}")
    print(f"OK {path}: ICO with {count} entries, sizes {sorted(sizes)}")


def main():
    if len(sys.argv) < 2:
        sys.exit("usage: validate_icon.py <file.png|file.ico> [more files ...]")
    for path in sys.argv[1:]:
        if path.lower().endswith(".ico"):
            validate_ico(path)
        else:
            validate_png(path)


if __name__ == "__main__":
    main()
