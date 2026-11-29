"""Align the 6044 Spine first poses to the official Flash model coordinates."""

import argparse
from io import BytesIO
import json
from pathlib import Path
import struct
from tempfile import TemporaryDirectory
import zlib

import numpy as np
from PIL import Image

from pack_swf import read_movie, symbol_classes
from render_spine import load_input, render_frames


ROOT = Path(__file__).resolve().parents[3]
GROUPS = ("backpack", "battle-1", "battle-2")
ALPHA_THRESHOLD = 16


def straight_rgba(premultiplied):
    rgba = premultiplied.astype(np.uint32)
    alpha = rgba[:, :, 3:4]
    rgba[:, :, :3] = np.minimum(255, (rgba[:, :, :3] * 255 + alpha // 2) // np.maximum(1, alpha))
    return Image.fromarray(rgba.astype(np.uint8))


def official_frame(sample, group):
    backpack = group == "backpack"
    face = group[-1]
    lane = "backpack" if backpack else "battle"
    filename = "petmovie6044_0" if backpack else f"pet6044_{face}_0"
    files = list((sample / "flash" / lane).glob(f"{filename}~*.swf"))
    if len(files) != 1:
        raise ValueError(f"Expected one official shard matching {filename}~*.swf")
    _, _, _, tags = read_movie(files[0])
    suffix = ".PetMovie6044_0" if backpack else f".pet6044_{face}_1_0"
    character, = (key for key, name in symbol_classes(tags).items() if name.endswith(suffix))
    kind, payload = next((kind, payload) for kind, payload in tags
                         if kind in (35, 36) and int.from_bytes(payload[:2], "little") == character)
    config, = (payload[6:].decode("utf-8-sig") for kind, payload in tags if kind == 87)
    frame = config.split(";", 1)[0] if backpack else config.split("1:", 1)[1].split(";", 1)[0]
    x, y = (float(value) for value in frame.split(",")[1:3])

    if kind == 35:
        length, = struct.unpack_from("<I", payload, 2)
        rgb = Image.open(BytesIO(payload[6:6 + length])).convert("RGBA")
        alpha = Image.frombytes("L", rgb.size, zlib.decompress(payload[6 + length:]))
        rgb.putalpha(alpha)
        return rgb, (x, y)

    fmt, width, height, palette_end = struct.unpack_from("<BHHB", payload, 2)
    if fmt != 3:
        raise ValueError(f"Expected fmt=3 in {files[0]}")
    pixels = zlib.decompress(payload[8:])
    palette_bytes = (palette_end + 1) * 4
    palette = np.frombuffer(pixels[:palette_bytes], dtype=np.uint8).reshape(-1, 4)
    stride = (width + 3) & ~3
    indices = np.frombuffer(pixels[palette_bytes:], dtype=np.uint8).reshape(height, stride)[:, :width]
    return straight_rgba(palette[indices]), (x, y)


def visible_box(image, offset):
    box = image.getchannel("A").point(lambda value: 255 if value >= ALPHA_THRESHOLD else 0).getbbox()
    if box is None:
        raise ValueError("Reference frame is fully transparent")
    return tuple(edge + offset[index % 2] for index, edge in enumerate(box))


def dimensions(box):
    return box[2] - box[0], box[3] - box[1]


def sample_frame(spine, preset, path, args):
    manifest = render_frames(
        spine, preset, args.ssaa, path, runtime=args.runtime, browser=args.browser, frame_limit=1,
    )
    action = "0" if spine.group == "backpack" else "1"
    frame = json.loads(manifest.read_text(encoding="utf-8"))["animations"][action][0]
    with Image.open(manifest.parent / frame["path"]) as image:
        return image.convert("RGBA"), (frame["offset_x"], frame["offset_y"])


def compare_images(reference, candidate, reference_offset, candidate_offset, destination):
    left, top = (int(np.floor(min(a, b))) for a, b in zip(reference_offset, candidate_offset))
    right, bottom = (int(np.ceil(max(a + u, b + v))) for a, b, u, v in zip(
        reference_offset, candidate_offset, reference.size, candidate.size,
    ))
    panel_size = right - left + 12, bottom - top + 12
    panels = Image.new("RGB", (panel_size[0] * 2 + 4, panel_size[1]), (155, 161, 169))
    for index, (image, offset) in enumerate(((reference, reference_offset), (candidate, candidate_offset))):
        panel = Image.new("RGBA", panel_size, (42, 47, 58, 255))
        panel.alpha_composite(image, (round(offset[0] - left) + 6, round(offset[1] - top) + 6))
        panels.paste(panel.convert("RGB"), (index * (panel_size[0] + 4), 0))
    panels.save(destination)


def calibrate(group, args):
    reference, reference_offset = official_frame(args.sample, group)
    reference_box = visible_box(reference, reference_offset)
    lane = "backpack" if group == "backpack" else "battle"
    spine = load_input(args.sample / "h5" / lane, 6044, group)
    zero = {"scale": 1.0, "offset_x": 0.0, "offset_y": 0.0}
    with TemporaryDirectory(prefix=f"aola-6044-{group}-") as temporary:
        work = Path(temporary)
        raw, raw_offset = sample_frame(spine, zero, work / "unit", args)
        raw_box = visible_box(raw, raw_offset)
        rw, rh = dimensions(reference_box)
        sw, sh = dimensions(raw_box)
        scale = round((rw * sw + rh * sh) / (sw * sw + sh * sh), 8)
        rendered, offset = sample_frame(spine, zero | {"scale": scale}, work / "scaled", args)
    box = visible_box(rendered, offset)
    dx = round((reference_box[0] + reference_box[2] - box[0] - box[2]) / 2, 4)
    dy = round((reference_box[1] + reference_box[3] - box[1] - box[3]) / 2, 4)
    aligned = (offset[0] + dx, offset[1] + dy)
    aligned_box = visible_box(rendered, aligned)
    error = max(abs(a - b) for a, b in zip(reference_box, aligned_box))
    size_error = max(abs(a - b) for a, b in zip(dimensions(reference_box), dimensions(aligned_box)))
    reference.save(args.report_dir / f"{group}-official.png")
    rendered.save(args.report_dir / f"{group}-converted.png")
    compare_images(reference, rendered, reference_offset, aligned, args.report_dir / f"{group}-comparison.png")
    return {
        "preset": {"scale": scale, "offset_x": dx, "offset_y": dy},
        "reference_bitmap_size": reference.size, "reference_offset": reference_offset,
        "source_visible_box": raw_box, "reference_visible_box": reference_box,
        "converted_visible_box": aligned_box, "edge_error_px": round(error, 4),
        "size_error_px": round(size_error, 4),
    }


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--sample", type=Path, default=ROOT / "6044")
    parser.add_argument("--report-dir", type=Path, default=ROOT / "build" / "spine-swf" / "calibration-6044")
    parser.add_argument("--write-presets", type=Path, help="Write reusable presets when all groups meet 2 px tolerance")
    parser.add_argument("--ssaa", type=int, choices=(2, 4), default=2)
    parser.add_argument("--runtime", type=Path)
    parser.add_argument("--browser", type=Path)
    args = parser.parse_args(argv)
    args.report_dir.mkdir(parents=True, exist_ok=True)
    results = {}
    for group in GROUPS:
        results[group] = calibrate(group, args)
        print(group, json.dumps(results[group]), flush=True)
    (args.report_dir / "report.json").write_text(json.dumps(results, indent=2) + "\n", encoding="utf-8")
    if args.write_presets:
        if any(max(result["edge_error_px"], result["size_error_px"]) > 2 for result in results.values()):
            parser.exit(1, "First-pose alignment exceeds 2 px; see report.json and comparison images\n")
        presets = {group: result["preset"] for group, result in results.items()}
        args.write_presets.write_text(json.dumps(presets, indent=2) + "\n", encoding="utf-8")


if __name__ == "__main__":
    main()
