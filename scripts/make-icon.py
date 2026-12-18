"""Draws the Ricochet icon. Needs Pillow: pip install pillow

Every size is laid out on its own pixels, so small icons stay sharp.
Writes crates/ricochet/assets/ricochet.ico and docs/logo.svg.
"""
import io
import math
import struct
import sys
from pathlib import Path

from PIL import Image, ImageDraw

ROOT = Path(__file__).resolve().parent.parent
SIZES = [16, 20, 24, 32, 40, 48, 64, 128, 256]
TILE = ("#2c2620", "#15120e")
CHEVRON = ("#ffa467", "#f8743a")
CURSOR = "#f5efe6"


def layout(size):
    """Positions in pixels: height, stroke across, gap and cursor width."""
    if size <= 24:
        # Too few pixels to scale: chosen by eye.
        height, across, gap, bar = {16: (10, 3, 1, 2), 20: (12, 4, 1, 2), 24: (14, 5, 1, 3)}[size]
    else:
        unit = size / 256
        height = 2 * round(132 * unit / 2)
        across, gap, bar = (max(1, round(n * unit)) for n in (47, 14, 28))
    reach = height / 2
    width = across + reach + gap + bar
    # A point looks further left than it is, so the group sits a touch to the right.
    x = round((size - width) / 2 + size * 0.004)
    top = (size - height) // 2
    chevron = [(x, top), (x + across, top), (x + across + reach, top + reach),
               (x + across, top + height), (x, top + height), (x + reach, top + reach)]
    bar_x = x + across + reach + gap
    return chevron, (bar_x, top, bar_x + bar, top + height)


def inset(points, by):
    """Moves every edge of a clockwise shape inwards."""
    edges = []
    for (ax, ay), (bx, by_) in zip(points, points[1:] + points[:1]):
        length = math.hypot(bx - ax, by_ - ay)
        nx, ny = -(by_ - ay) / length * by, (bx - ax) / length * by
        edges.append((ax + nx, ay + ny, bx - ax, by_ - ay))
    out = []
    for (x1, y1, dx1, dy1), (x2, y2, dx2, dy2) in zip(edges[-1:] + edges[:-1], edges):
        t = ((x2 - x1) * dy2 - (y2 - y1) * dx2) / (dx1 * dy2 - dy1 * dx2)
        out.append((x1 + dx1 * t, y1 + dy1 * t))
    return out


def gradient(size, colors, box):
    top, bottom = ([int(c[i:i + 2], 16) for i in (1, 3, 5)] for c in colors)
    strip = Image.new("RGB", (1, size))
    for y in range(size):
        t = min(1, max(0, (y - box[0]) / max(1, box[1] - box[0])))
        strip.putpixel((0, y), tuple(round(a + (b - a) * t) for a, b in zip(top, bottom)))
    return strip.resize((size, size))


def render(size):
    k = 16
    big = size * k
    chevron, bar = layout(size)
    soft = size * 0.017 if size >= 32 else 0

    def mask(draw_shape):
        image = Image.new("L", (big, big), 0)
        draw_shape(ImageDraw.Draw(image))
        # Averaging whole blocks keeps edges that lie on pixels perfectly sharp.
        return image.resize((size, size), Image.BOX)

    def tile(draw, edge=0.0):
        e = edge * k
        draw.rounded_rectangle((e, e, big - 1 - e, big - 1 - e), big * 0.22 - e, fill=255)

    def arrow(draw):
        points = [(x * k, y * k) for x, y in (inset(chevron, soft) if soft else chevron)]
        draw.polygon(points, fill=255)
        if not soft:
            # Pillow includes the last row, which would show as a faint line.
            draw.rectangle((0, chevron[3][1] * k, big, big), fill=0)
        else:
            r = soft * k
            for a, b in zip(points, points[1:] + points[:1]):
                draw.line((a, b), fill=255, width=round(2 * r))
                draw.ellipse((a[0] - r, a[1] - r, a[0] + r, a[1] + r), fill=255)

    def cursor(draw):
        x0, y0, x1, y1 = (n * k for n in bar)
        draw.rounded_rectangle((x0, y0, x1 - 1, y1 - 1), soft * k, fill=255)

    image = Image.new("RGBA", (size, size))
    shape = mask(tile)
    # A faint light edge separates the dark tile from a dark taskbar.
    edge = "#463d33" if size >= 32 else "#332c25"
    image.paste(Image.new("RGB", (size, size), edge), mask=shape)
    line = max(1.0, size / 128)
    image.paste(gradient(size, TILE, (0, size)), mask=mask(lambda d: tile(d, line)))
    top, bottom = chevron[0][1], chevron[3][1]
    image.paste(gradient(size, CHEVRON, (top, bottom)), mask=mask(arrow))
    image.paste(Image.new("RGB", (size, size), CURSOR), mask=mask(cursor))
    image.putalpha(shape)
    return image


def svg():
    chevron, (x0, y0, x1, y1) = layout(256)
    soft = 256 * 0.017
    points = " ".join(f"{x:.2f},{y:.2f}" for x, y in inset(chevron, soft))
    return f"""<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 256 256" role="img" aria-label="Ricochet">
  <defs>
    <linearGradient id="tile" x2="0" y2="1"><stop stop-color="{TILE[0]}"/><stop offset="1" stop-color="{TILE[1]}"/></linearGradient>
    <linearGradient id="chevron" x2="0" y2="1"><stop stop-color="{CHEVRON[0]}"/><stop offset="1" stop-color="{CHEVRON[1]}"/></linearGradient>
  </defs>
  <rect x="1" y="1" width="254" height="254" rx="55.3" fill="url(#tile)" stroke="#463d33" stroke-width="2"/>
  <polygon points="{points}" fill="url(#chevron)" stroke="url(#chevron)" stroke-width="{2 * soft:.2f}" stroke-linejoin="round"/>
  <rect x="{x0}" y="{y0}" width="{x1 - x0}" height="{y1 - y0}" rx="{soft:.2f}" fill="{CURSOR}"/>
</svg>
"""


def write_ico(path, images):
    """Written by hand because Pillow may rescale the sizes it is given."""
    blobs = []
    for image in images:
        data = io.BytesIO()
        image.save(data, "PNG", optimize=True)
        blobs.append(data.getvalue())
    offset = 6 + 16 * len(blobs)
    head = struct.pack("<HHH", 0, 1, len(blobs))
    for image, blob in zip(images, blobs):
        side = image.width % 256
        head += struct.pack("<BBBBHHII", side, side, 0, 0, 1, 32, len(blob), offset)
        offset += len(blob)
    path.write_bytes(head + b"".join(blobs))


if __name__ == "__main__":
    images = [render(size) for size in SIZES]
    write_ico(ROOT / "crates/ricochet/assets/ricochet.ico", images)
    (ROOT / "docs/logo.svg").write_text(svg(), encoding="utf-8", newline="\n")
    if len(sys.argv) > 1:
        # A sheet for checking: real size, then small sizes enlarged.
        sheet = Image.new("RGB", (900, 560), "#202020")
        ImageDraw.Draw(sheet).rectangle((450, 0, 900, 280), fill="#f3f3f3")
        for left in (10, 460):
            x = left
            for image in (images[-1], images[5], images[3], images[2], images[0]):
                sheet.paste(image, (x, 12), image)
                x += image.width + 14
        x = 10
        for image in images[:4]:
            zoom = image.resize((image.width * 200 // image.width,) * 2, Image.NEAREST)
            sheet.paste(zoom, (x, 320), zoom)
            x += 215
        sheet.save(sys.argv[1])
