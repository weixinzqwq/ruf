"""Fit the four white-matte action6592 repaints to their original Spine silhouettes."""

import argparse
from pathlib import Path

import numpy as np
from PIL import Image, ImageDraw
from scipy import ndimage

from spine_render import font


TOOLS = Path(__file__).resolve().parent
BUILD = TOOLS.parents[2] / "build/spine-backview/6592"
RAW = Path.home() / ".gemini/antigravity/brain/278cd344-c093-4b66-b71e-3af5f6129f0c"
SOURCES = {
    "nsk1_112": "nsk1_112_back_raw_final_1796784814181.jpg",
    "nsk1_113": "nsk1_113_back_raw_v2_1796784730058.jpg",
    "nsk1_146": "nsk1_146_back_raw_v3_1796784779651.jpg",
    "nsk1_91": "nsk1_91_back_raw_v3_1796784808354.jpg",
}


def bleed(rgb, interior):
    """Extend the nearest reliable paint colour into every non-interior texel."""
    if not interior.any():
        raise ValueError("No interior paint found")
    indices = ndimage.distance_transform_edt(
        ~interior, return_distances=False, return_indices=True
    )
    return rgb[tuple(indices)]


def prepare(raw, template):
    rgb = np.asarray(raw.convert("RGB"))
    # Discard disconnected JPEG specks. Fill enclosed white cloth/highlights.
    labels, count = ndimage.label(rgb.min(axis=2) < 233)
    if not count:
        raise ValueError("White image has no foreground")
    largest = np.bincount(labels.ravel())[1:].argmax() + 1
    foreground = ndimage.binary_fill_holes(labels == largest)
    raw_box = Image.fromarray(foreground).getbbox()
    # Extend before resampling so even the downsampling kernel sees paint.
    interior = ndimage.binary_erosion(foreground, iterations=3)
    paint = Image.fromarray(bleed(rgb, interior)).crop(raw_box)

    alpha = template.getchannel("A")
    x, y, right, bottom = alpha.point(lambda a: 255 if a > 16 else 0).getbbox()
    fitted = Image.new("RGB", template.size)
    fitted.paste(paint.resize((right - x, bottom - y), Image.Resampling.LANCZOS), (x, y))
    rgb = np.asarray(fitted)
    opaque = np.asarray(alpha) >= 240
    inner = ndimage.binary_erosion(opaque)
    # Keep enclosed near-white highlights, but exclude near-white outline donors.
    clean = bleed(rgb, opaque & (inner | (rgb.min(axis=2) < 233)))
    # A white inner highlight can be closer than the nearest coloured outline.
    # Use only coloured donors when extending through the outermost edge.
    edge = ~inner & (clean.min(axis=2) >= 233)
    if edge.any():
        clean[edge] = bleed(clean, opaque & (clean.min(axis=2) < 233))[edge]
    result = Image.fromarray(clean)
    result.putalpha(alpha)
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--raw-dir", type=Path, default=RAW)
    args = parser.parse_args()
    destination = TOOLS / "assets/6592_back"
    destination.mkdir(parents=True, exist_ok=True)
    sheet = Image.new("RGB", (760, 36 + 4 * 185), "#253443")
    draw = ImageDraw.Draw(sheet)
    for x, label in [(160, "Original front"), (460, "Processed back")]:
        draw.text((x, 8), label, font=font(19), fill="white")
    for i, (name, filename) in enumerate(SOURCES.items()):
        with Image.open(BUILD / f"extracted/{name}.png") as template:
            with Image.open(args.raw_dir / filename) as raw:
                repaint = prepare(raw, template)
            repaint.save(destination / f"{name}.png")
            y = 36 + i * 185
            draw.line((0, y, sheet.width, y), fill="#516476")
            draw.text((12, y + 65), name, font=font(16), fill="white")
            draw.text((12, y + 90), f"{template.width} x {template.height}", font=font(15))
            for cx, sprite in [(275, template), (592, repaint)]:
                im = sprite.resize((sprite.width * 4, sprite.height * 4), Image.Resampling.NEAREST)
                sheet.paste(im, (cx - im.width // 2, y + (185 - im.height) // 2), im)
            print(name, repaint.size)
    sheet.save(BUILD / "repainted_check.png")


if __name__ == "__main__":
    main()
