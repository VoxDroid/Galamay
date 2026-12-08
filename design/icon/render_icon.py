"""Re-render every Galamay app icon output from galamay-icon.blend.

    blender -b design/icon/galamay-icon.blend --python design/icon/render_icon.py

Writes design/icon/out/galamay-<size>.png for 1024, 512, 256, 128, 64, 48, 32
and 16 px, plus galamay.ico (PNG-compressed entries, 256 down to 16).

Two hand-built variants live in the file:
  Icon_Main  + Cam_Main   the full arm (two sucker rows, brush-point root), 64 px and up
  Icon_Small + Cam_Small  a heavier arm with one sparse sucker row, 48 px and down
The geometry itself is rebuilt by the text blocks gm_arm_lib and gm_build_icon
inside the .blend; this script only renders.
"""
import os
import struct

import bpy

MAIN_SIZES = (1024, 512, 256, 128, 64)
SMALL_SIZES = (48, 32, 16)
ICO_SIZES = (256, 128, 64, 48, 32, 16)

scene = bpy.context.scene
out_dir = bpy.path.abspath("//out")
os.makedirs(out_dir, exist_ok=True)

# The look depends on EEVEE (Shader to RGB banding) and on untouched colours.
try:
    scene.render.engine = "BLENDER_EEVEE"
except TypeError as err:  # engine id changed in a later Blender: pick the EEVEE one it lists
    print("engine:", err)
scene.view_settings.view_transform = "Standard"
scene.view_settings.look = "None"
scene.render.film_transparent = True
scene.render.resolution_percentage = 100
scene.render.image_settings.file_format = "PNG"
scene.render.image_settings.color_mode = "RGBA"
scene.render.image_settings.color_depth = "8"
scene.eevee.taa_render_samples = 128


def use_variant(name):
    for coll in ("Icon_Main", "Icon_Small"):
        bpy.data.collections[coll].hide_render = coll != name
    scene.camera = bpy.data.objects["Cam_Main" if name == "Icon_Main" else "Cam_Small"]


def render(size):
    scene.render.resolution_x = scene.render.resolution_y = size
    path = os.path.join(out_dir, f"galamay-{size}.png")
    scene.render.filepath = path
    bpy.ops.render.render(write_still=True)
    print("wrote", path)
    return path


use_variant("Icon_Main")
for s in MAIN_SIZES:
    render(s)
use_variant("Icon_Small")
for s in SMALL_SIZES:
    render(s)
use_variant("Icon_Main")


def write_ico(path, sizes):
    """ICO with PNG payloads (valid since Windows Vista); no Pillow needed."""
    blobs = []
    for s in sizes:
        with open(os.path.join(out_dir, f"galamay-{s}.png"), "rb") as f:
            blobs.append((s, f.read()))
    header = struct.pack("<HHH", 0, 1, len(blobs))
    offset = 6 + 16 * len(blobs)
    entries, data = b"", b""
    for s, png in blobs:
        dim = 0 if s >= 256 else s
        entries += struct.pack("<BBBBHHII", dim, dim, 0, 0, 1, 32, len(png), offset + len(data))
        data += png
    with open(path, "wb") as f:
        f.write(header + entries + data)
    print("wrote", path)


write_ico(os.path.join(out_dir, "galamay.ico"), ICO_SIZES)
