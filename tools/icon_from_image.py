"""Build assets/icon.ico + icon.png from a square source image (e.g. GPT icon).

Usage: python tools/icon_from_image.py "<source.png>"
Near-black background corners are keyed out to transparency (soft edge),
then the image is resized to 256px and packed into a multi-size .ico.
"""
import io
import os
import struct
import sys

import numpy as np
from PIL import Image

src = sys.argv[1] if len(sys.argv) > 1 else os.path.expanduser(
    r"~\Downloads\LOL Helper App Icon.png"
)
im = Image.open(src).convert("RGB")
a = np.asarray(im).astype(np.float32)
mx = a.max(axis=2)
alpha = np.clip(mx / 16.0, 0.0, 1.0)  # 0 for pure black bg, 1 inside the tile
rgba = np.dstack([a, alpha[..., None] * 255.0]).astype(np.uint8)
img = Image.fromarray(rgba, "RGBA").resize((256, 256), Image.LANCZOS)

out = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "assets", "icon.ico")
os.makedirs(os.path.dirname(out), exist_ok=True)

sizes = [16, 24, 32, 48, 64, 128, 256]
entries = []
for s in sizes:
    small = img.resize((s, s), Image.LANCZOS)
    if s == 256:
        buf = io.BytesIO()
        small.save(buf, format="PNG")
        data = buf.getvalue()
    else:
        px = small.load()
        rows = []
        for y in range(s - 1, -1, -1):  # bottom-up
            row = bytearray()
            for x in range(s):
                r, g, b, al = px[x, y]
                row += bytes((b, g, r, al))
            rows.append(bytes(row))
        pixels = b"".join(rows)
        mask_row = ((s + 31) // 32) * 4
        mask = bytes(mask_row * s)
        header = struct.pack("<IiiHHIIiiII", 40, s, s * 2, 1, 32, 0, len(pixels), 0, 0, 0, 0)
        data = header + pixels + mask
    entries.append((s, data))

with open(out, "wb") as f:
    f.write(struct.pack("<HHH", 0, 1, len(entries)))
    offset = 6 + 16 * len(entries)
    for s, data in entries:
        f.write(struct.pack("<BBBBHHII", s if s < 256 else 0, s if s < 256 else 0, 0, 0, 1, 32, len(data), offset))
        offset += len(data)
    for _, data in entries:
        f.write(data)
img.save(os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "assets", "icon.png"))
print("wrote", out, os.path.getsize(out))
