from PIL import Image, ImageDraw, ImageFont
import os

S = 256
img = Image.new("RGBA", (S, S), (0, 0, 0, 0))
d = ImageDraw.Draw(img)

# dark rounded square
d.rounded_rectangle([8, 8, S - 8, S - 8], radius=54, fill=(16, 24, 35, 255))
# top accent bar
d.rounded_rectangle([8, 8, S - 8, 30], radius=12, fill=(79, 143, 209, 255))
d.rectangle([8, 20, S - 8, 40], fill=(16, 24, 35, 255))
# subtle inner border
d.rounded_rectangle([20, 44, S - 20, S - 20], radius=38, outline=(79, 143, 209, 255), width=5)

def load_font(size, candidates):
    for path in candidates:
        if os.path.exists(path):
            try:
                return ImageFont.truetype(path, size)
            except Exception:
                pass
    return ImageFont.load_default()

bold = [r"C:\Windows\Fonts\seguisb.ttf", r"C:\Windows\Fonts\segoeuib.ttf", r"C:\Windows\Fonts\arialbd.ttf"]
reg = [r"C:\Windows\Fonts\segoeui.ttf", r"C:\Windows\Fonts\seguisb.ttf", r"C:\Windows\Fonts\arial.ttf"]
font_lol = load_font(96, bold)
font_helper = load_font(34, reg)

# "LOL" main wordmark
text = "LOL"
bbox = d.textbbox((0, 0), text, font=font_lol)
tw, th = bbox[2] - bbox[0], bbox[3] - bbox[1]
tx = (S - tw) / 2 - bbox[0]
ty = 74 - bbox[1]
d.text((tx, ty), text, font=font_lol, fill=(238, 244, 250, 255))

# "HELPER" subtitle in accent blue, spaced out
sub = "HELPER"
spacing = 5
widths = [d.textlength(ch, font=font_helper) for ch in sub]
total = sum(widths) + spacing * (len(sub) - 1)
sx = (S - total) / 2
sy = 190
for ch, w in zip(sub, widths):
    d.text((sx, sy), ch, font=font_helper, fill=(79, 143, 209, 255))
    sx += w + spacing

# thin gold underline accent below the subtitle
d.rounded_rectangle([70, 226, 186, 234], radius=4, fill=(247, 196, 70, 255))

out = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "assets", "icon.ico")
os.makedirs(os.path.dirname(out), exist_ok=True)

# Classic ICO: small sizes as uncompressed 32-bit BMP entries (maximum Windows
# shell compatibility), 256px as PNG (the standard for large icons).
import struct, io

sizes = [16, 24, 32, 48, 64, 128, 256]
entries = []
for s in sizes:
    im = img.resize((s, s), Image.LANCZOS)
    if s == 256:
        buf = io.BytesIO()
        im.save(buf, format="PNG")
        data = buf.getvalue()
    else:
        px = im.convert("RGBA").load()
        rows = []
        for y in range(s - 1, -1, -1):  # bottom-up
            row = bytearray()
            for x in range(s):
                r, g, b, a = px[x, y]
                row += bytes((b, g, r, a))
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
print("wrote", out, os.path.getsize(out))
img.save(os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "assets", "icon.png"))
