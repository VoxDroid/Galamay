"""Remove text and time chunks from PNG files, also inside ICO files.

Blender writes the path of the .blend file into every PNG it renders. Run
this after rendering so no local path is stored in the icons:

    python design/icon/strip_metadata.py <file> [<file> ...]
"""
import struct
import sys

PNG_SIG = b"\x89PNG\r\n\x1a\n"
DROP = {b"tEXt", b"zTXt", b"iTXt", b"tIME"}


def strip_png(data: bytes) -> bytes:
    if not data.startswith(PNG_SIG):
        return data
    out = [PNG_SIG]
    pos = len(PNG_SIG)
    while pos < len(data):
        (length,) = struct.unpack(">I", data[pos : pos + 4])
        kind = data[pos + 4 : pos + 8]
        end = pos + 12 + length
        if kind not in DROP:
            out.append(data[pos:end])
        pos = end
    return b"".join(out)


def strip_ico(data: bytes) -> bytes:
    reserved, kind, count = struct.unpack("<HHH", data[:6])
    entries = []
    for i in range(count):
        head = data[6 + 16 * i : 6 + 16 * (i + 1)]
        size, offset = struct.unpack("<II", head[8:])
        entries.append((head[:8], strip_png(data[offset : offset + size])))
    out = [struct.pack("<HHH", reserved, kind, count)]
    offset = 6 + 16 * count
    for head, image in entries:
        out.append(head + struct.pack("<II", len(image), offset))
        offset += len(image)
    out.extend(image for _, image in entries)
    return b"".join(out)


for path in sys.argv[1:]:
    with open(path, "rb") as handle:
        before = handle.read()
    after = strip_ico(before) if path.lower().endswith(".ico") else strip_png(before)
    if after != before:
        with open(path, "wb") as handle:
            handle.write(after)
        print("stripped", path)
