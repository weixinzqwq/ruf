"""Extract full-size painting templates and measure the assembled idle pose."""

import argparse
import json
import math
from pathlib import Path, PurePosixPath

import numpy as np
from PIL import Image, ImageDraw
from spine_render import Skeleton, compose, font, frame_sheet, region_key


def template_path(name):
    parts = PurePosixPath(name).parts
    if not parts or any(p in ("/", "..") or ":" in p or "\\" in p for p in parts):
        raise ValueError(f"Unsafe region name: {name}")
    return Path("extracted", *parts[:-1], parts[-1] + ".png")


def footprint(mask, x, y):
    yy, xx = np.nonzero(mask)
    if len(xx) == 0:
        return None, 0
    return [
        int(xx.min() + x),
        int(yy.min() + y),
        int(xx.max() + x + 1),
        int(yy.max() + y + 1),
    ], len(xx)


def measure(model, classification):
    layers = list(model.layers("1", 0))
    idle, (left, top) = compose(layers)
    remaining = np.ones((idle.height, idle.width), np.float32)
    measures = {}
    for slot, (x, y), pixels, blend in reversed(layers):
        alpha = pixels[:, :, 3]
        x, y = x - left, y - top
        transmission = remaining[y : y + alpha.shape[0], x : x + alpha.shape[1]]
        # Quantize contribution to the same 8-bit coverage as the exported PNG.
        box, area = footprint(alpha * 255 >= 0.5, x, y)
        visible_box, visible_area = footprint(alpha * transmission * 255 >= 0.5, x, y)
        measures[slot] = (box, area, visible_box, visible_area)
        if blend == "normal":
            transmission *= 1 - alpha
    rows = []
    for index, (slot, s) in enumerate(model.slots.items()):
        bone = s["bone"]
        path = [bone]
        while "parent" in model.data["bones"][model.indices[path[-1]]]:
            path.append(model.data["bones"][model.indices[path[-1]]]["parent"])
        attachments = {}
        for name, att in model.skin.get(slot, {}).items():
            region_name = region_key(name, att)
            r = model.regions[region_name]
            attachments[name] = {
                "region": region_name,
                "original_px": r.orig,
                "trimmed_px": r.image.size,
                "offset": r.offset,
                "atlas_rotation": r.rotation,
                "page": r.page,
                "file": template_path(region_name).as_posix(),
            }
        box, area, vis_box, vis_area = measures.get(slot, (None, 0, None, 0))
        rows.append(
            {
                "slot": slot,
                "layer": classification[slot],
                "bone": bone,
                "bone_path": path[::-1],
                "setup_index": index,
                "attachment": s.get("attachment"),
                "attachments": attachments,
                "bbox": box,
                "pixel_area": area,
                "visible_bbox": vis_box,
                "visible_pixel_area": vis_area,
            }
        )
    return idle, {
        "animation": "1",
        "time": 0,
        "canvas_px": idle.size,
        "spine_origin_px": [-left, -top],
        "measurement": "One pixel per world unit, Y down. Boxes [left,top,right,bottom) in front_idle.png. "
        "pixel_area counts nonzero 8-bit coverage before occlusion; visible_pixel_area counts "
        "coverage remaining after foreground compositing. Empty slots have null bounds.",
        "slots": rows,
    }


def contact(model, rows, path, title):
    cols = 5
    cw, ch = 224, 192
    sheet = Image.new(
        "RGB", (cols * cw, 56 + math.ceil(len(rows) / cols) * ch), "#182531"
    )
    draw = ImageDraw.Draw(sheet)
    draw.text((14, 12), title, font=font(23), fill="white")
    for i, row in enumerate(rows):
        x, y = i % cols * cw, 56 + i // cols * ch
        draw.rectangle((x + 2, y + 2, x + cw - 3, y + ch - 3), fill="#334758")
        att = row["attachments"][row["attachment"]]
        tile = model.regions[att["region"]].original()
        w, h = tile.size
        scale = min(4, (cw - 22) / w, 99 / h)
        tile = tile.resize(
            (max(1, round(w * scale)), max(1, round(h * scale))),
            Image.Resampling.LANCZOS,
        )
        sheet.paste(
            tile, (x + (cw - tile.width) // 2, y + (104 - tile.height) // 2 + 4), tile
        )
        draw.text(
            (x + 10, y + 106),
            row["slot"] + "   /   " + row["layer"],
            font=font(14),
            fill="#ffffff",
        )
        draw.text(
            (x + 10, y + 132),
            f"{att['region']}    {w} x {h}",
            font=font(14),
            fill="#bbdbe6",
        )
        draw.text(
            (x + 10, y + 155),
            f"{row['bone']}    draw #{row['setup_index']}",
            font=font(14),
            fill="#d6caa8",
        )
    sheet.save(path)


def annotated(model, report, candidates, path):
    rows = {r["slot"]: r for r in report["slots"]}
    zoom = 4
    image, (x, y) = compose(list(model.layers("1", 0, zoom)))
    w, h = image.size
    origin = report["spine_origin_px"]
    left, top = 18, 56
    result = Image.new("RGB", (w + 340, h + 86), "#253443")
    result.paste(image, (left, top), image)
    draw = ImageDraw.Draw(result)
    draw.text(
        (left, 14), "Idle  /  selected slot footprints", font=font(22), fill="white"
    )
    colors = ["#80d9ff", "#ffc27b", "#bfef8c", "#ffabb0", "#d2b4ff"]
    labels = []
    for slot in candidates:
        row = rows[slot]
        if row["bbox"]:
            l, t, r, b = row["bbox"]
            box = (
                (l - origin[0]) * zoom - x + left,
                (t - origin[1]) * zoom - y + top,
                (r - origin[0]) * zoom - x + left - 1,
                (b - origin[1]) * zoom - y + top - 1,
            )
            labels.append((box, row))
    for i, (box, row) in enumerate(sorted(labels, key=lambda item: item[0][1])):
        stroke = colors[i % len(colors)]
        draw.rectangle(box, outline=stroke, width=2)
        xx, yy = left + w + 15, top + i * max(43, min(73, h // len(labels)))
        draw.line([(box[2], box[1]), (xx - 6, yy + 8)], fill=stroke)
        draw.text(
            (xx, yy), row["slot"] + "   " + row["bone"], font=font(17), fill=stroke
        )
        draw.text((xx, yy + 21), row["layer"], font=font(14), fill="white")
    result.save(path)


def inspect(src, out, recipe):
    model = Skeleton(src)
    config = json.loads(recipe.read_bytes())
    groups = config["layers"]
    classes = {s: layer for layer, slots in groups.items() for s in slots}
    if set(classes) != set(model.slots) or sum(map(len, groups.values())) != len(
        classes
    ):
        raise ValueError("Recipe must classify each source slot exactly once")
    out.mkdir(parents=True, exist_ok=True)
    for name, region in model.regions.items():
        dest = out / template_path(name)
        dest.parent.mkdir(parents=True, exist_ok=True)
        region.original().save(dest)
    for name in ("dz0003", "dz0004"):
        model.regions["texiao/dz/" + name].original().save(
            out / "extracted" / (name + ".png")
        )
    idle, report = measure(model, classes)
    idle.save(out / "front_idle.png")
    report["regions"] = len(model.regions)
    report["classification_note"] = config["classification_note"]
    report["hide_slots"] = config["hide_slots"]
    report["candidate_replace_slots"] = config["candidate_replace_slots"]
    (out / "parts_report.json").write_text(
        json.dumps(report, indent=2), encoding="utf-8"
    )
    body = [r for r in report["slots"] if classes[r["slot"]] != "fx"]
    main_layers = {
        "face_feature",
        "front_hair",
        "back_hair",
        "head_base",
        "crown",
        "front_torso",
        "back_torso",
    }
    focus = [
        r
        for r in body
        if r["layer"] in main_layers
        or max(r["attachments"][r["attachment"]]["original_px"]) >= 90
    ]
    rank = {layer: i for i, layer in enumerate(groups)}
    contact(
        model,
        sorted(focus, key=lambda r: rank[r["layer"]]),
        out / "contact_head_torso.png",
        "Head, torso and principal costume pieces",
    )
    contact(
        model,
        body,
        out / "contact_all_parts.png",
        "Body parts in front setup draw order",
    )
    annotated(
        model,
        report,
        ["nsk_30", *config["candidate_replace_slots"]],
        out / "front_idle_annotated.png",
    )
    frame_sheet(
        model,
        [
            ("1   Idle   /   0.00 s", "1", 0),
            ("2   Hit   /   0.10 s", "2", 0.1),
            ("3   dz0003   /   0.17 s", "3", 0.17),
            ("3   dz0004   /   0.24 s", "3", 0.24),
            ("3   Mesh pose   /   0.50 s", "3", 0.5),
            ("4   Opening   /   0.10 s", "4", 0.1),
        ],
        out / "source_action_frames.png",
    )
    print(
        f"{len(report['slots'])} slots; {len(model.regions)} regions; {len(body)} body cells"
    )


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--src", required=True, type=Path)
    p.add_argument("--out", required=True, type=Path)
    p.add_argument(
        "--recipe", type=Path, default=Path(__file__).with_name("recipe_6592.json")
    )
    args = p.parse_args()
    inspect(args.src, args.out, args.recipe)
