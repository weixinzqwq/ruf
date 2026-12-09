"""Compile independent front/back animation aliases and optional repainted attachments."""

import argparse
import json
import math
import re
import shutil
from copy import deepcopy
from pathlib import Path

import numpy as np
from PIL import Image, ImageDraw
from spine_render import Skeleton, compose, decode_order, font, frame_sheet, region_key


def encode_order(setup, order):
    positions = {s: i for i, s in enumerate(order)}
    if len(order) != len(setup) or positions.keys() != set(setup):
        raise ValueError("drawOrder must be a permutation of all slots")
    return [
        {"slot": s, "offset": positions[s] - i}
        for i, s in enumerate(setup)
        if positions[s] != i
    ]


def rebase_order(anim, setup, back_order):
    # Rank by anatomical layer. Keep the author's sampled order inside each
    # layer, including sleeve/hand movement, and preserve every reset key.
    ranks = {s: i for i, group in enumerate(back_order) for s in group}
    if set(ranks) - set(setup) or sum(map(len, back_order)) != len(ranks):
        raise ValueError("Unknown or duplicate slot in back layers")
    keys = anim.pop("drawOrder", None)
    if keys is None:
        keys = anim.pop("draworder", [])
    if not keys or keys[0].get("time", 0) > 0:
        keys = [{"time": 0}, *keys]
    result = []
    for key in keys:
        source = decode_order(setup, key.get("offsets", []))
        ranked = iter(sorted((s for s in source if s in ranks), key=ranks.__getitem__))
        order = [next(ranked) if s in ranks else s for s in source]
        result.append(
            {"time": key.get("time", 0), "offsets": encode_order(setup, order)}
        )
    anim["drawOrder"] = result


def mirror(anim, root):
    tracks = anim.setdefault("bones", {}).setdefault(root, {})
    keys = tracks.setdefault("scale", [])
    if not keys or keys[0].get("time", 0) > 0:
        keys.insert(0, {"time": 0, "x": 1, "y": 1, "curve": "stepped"})
    for key in keys:
        key["x"] = -key.get("x", 1)
    for track, field in (("translate", "x"), ("rotate", "angle")):
        for key in tracks.get(track, []):
            key[field] = -key.get(field, 0)


def apply_side_transform(anim, root, settings):
    scale = settings.get("scale", 1.0)
    tx, ty = settings.get("tx", 0.0), settings.get("ty", 0.0)
    if scale == 1 and tx == 0 and ty == 0:
        return
    tracks = anim.setdefault("bones", {}).setdefault(root, {})
    for track, default in (("scale", 1), ("translate", 0)):
        if track == "scale" and scale == 1:
            continue
        keys = tracks.setdefault(track, [])
        if not keys or keys[0].get("time", 0) > 0:
            keys.insert(0, {"time": 0, "curve": "stepped"})
        for key in keys:
            key["x"] = scale * key.get("x", default)
            key["y"] = scale * key.get("y", default)
            if track == "translate":
                key["x"] += tx
                key["y"] += ty


def pack_page(filename, items):
    # One extruded texel around each tile keeps GPU linear filtering inside
    # its own sprite. Preserve source trim/offset even when copying rotated art.
    width = max(
        max(im.width + 2 for _, im, _ in items),
        math.ceil(
            math.sqrt(sum((im.width + 2) * (im.height + 2) for _, im, _ in items))
        ),
    )
    positions = []
    x = y = row = used = 0
    for name, im, region in sorted(items, key=lambda item: -item[1].height):
        if x and x + im.width + 2 > width:
            x, y, row = 0, y + row, 0
        positions.append((x + 1, y + 1, name, im, region))
        x += im.width + 2
        used = max(used, x)
        row = max(row, im.height + 2)
    page = Image.new("RGBA", (used, y + row))
    atlas = [
        filename,
        f"size: {used},{y + row}",
        "format: RGBA8888",
        "filter: Linear,Linear",
        "repeat: none",
    ]
    for x, y, name, im, region in positions:
        w, h = im.size
        # Nearest-neighbour edge extension, including the four corners.
        padded = Image.fromarray(
            np.pad(np.asarray(im), ((1, 1), (1, 1), (0, 0)), mode="edge")
        )
        page.paste(padded, (x - 1, y - 1))
        ow, oh = region.orig
        ox, oy = region.offset
        atlas.extend(
            [
                name,
                "  rotate: false",
                f"  xy: {x}, {y}",
                f"  size: {w}, {h}",
                f"  orig: {ow}, {oh}",
                f"  offset: {ox}, {oy}",
                "  index: -1",
            ]
        )
    return page, "\n".join(atlas)


def replacements(model, mapping, directory):
    items = []
    switches = {}
    names = set(model.regions)
    for slot, file in mapping.items():
        old = model.slots[slot]["attachment"]
        att = model.skin[slot][old]
        region = model.regions[region_key(old, att)]
        with Image.open(directory / file) as im:
            original = im.convert("RGBA")
        if original.size != region.orig:
            raise ValueError(
                f"{slot} needs an untrimmed {region.orig} PNG, got {original.size}"
            )
        box = region.box()
        cropped = original.crop(box)
        coverage = original.getchannel("A")
        coverage.paste(0, box)
        if coverage.getbbox():
            raise ValueError(f"{slot} has paint outside the source trim rectangle")
        name = "back/" + old
        if name in names:
            name = f"back/{slot}/{old}"
        if name in names or name in model.skin[slot]:
            raise ValueError(f"Replacement name collision: {name}")
        names.add(name)
        model.skin[slot][name] = dict(deepcopy(att), path=name)
        items.append((name, cropped, region))
        switches[slot] = (old, name)
    return items, switches


def switch_attachments(anim, hidden, switches):
    slots = anim.setdefault("slots", {})
    for slot in hidden:
        slots.setdefault(slot, {})["attachment"] = [{"time": 0, "name": None}]
    for slot, (old, new) in switches.items():
        keys = slots.setdefault(slot, {}).setdefault("attachment", [])
        if not keys or keys[0].get("time", 0) > 0:
            keys.insert(0, {"time": 0, "name": old})
        for key in keys:
            if key.get("name") == old:
                key["name"] = new
        deforms = anim.get("deform", {}).get("default", {}).get(slot, {})
        if old in deforms:
            deforms[new] = deepcopy(deforms[old])


def compile_spine(src, recipe_path, out, stem):
    if not re.fullmatch(r"[A-Za-z0-9_-]{1,185}", stem) or re.fullmatch(
        r"con|prn|aux|nul|(?:com|lpt)[1-9]", stem, re.IGNORECASE
    ):
        raise ValueError(f"Invalid output stem: {stem}")
    model = Skeleton(src)
    if out.resolve() == model.file.parent.resolve():
        raise ValueError("Use a separate compiled output directory")
    recipe = json.loads(recipe_path.read_bytes())
    side = recipe["mirror_side"]
    if side not in ("1", "2"):
        raise ValueError("mirror_side must be 1 or 2")
    by_layer = recipe["layers"]
    back_order = [by_layer[layer] for layer in recipe["back_draw_order"]]
    hidden = set(recipe["hide_slots"])
    if not hidden <= model.slots.keys() or hidden & recipe["replace_slots"].keys():
        raise ValueError("Unknown hidden slot, or slot both hidden and replaced")
    items, switches = replacements(model, recipe["replace_slots"], recipe_path.parent)
    source = model.data["animations"]
    actions = recipe["action_map"]
    if set(actions) != {str(i) for i in range(16)}:
        raise ValueError("action_map must define suffixes 0 through 15")
    model.data["animations"] = {}
    root = model.data["bones"][0]["name"]
    for view in ("1", "2"):
        for suffix, original in actions.items():
            anim = deepcopy(source[original])
            if view == side:
                mirror(anim, root)
            apply_side_transform(anim, root, recipe.get("side_transform", {}).get(view, {}))
            if view == "2":
                if hidden or switches:
                    switch_attachments(anim, hidden, switches)
                rebase_order(anim, model.order, back_order)
            model.data["animations"][view + "_" + suffix] = anim

    data = json.dumps(model.data, separators=(",", ":"), ensure_ascii=False).encode(
        "utf-8"
    )
    if len(data) >= 8 * 1024 * 1024:
        raise ValueError(f"Skeleton exceeds navigator JSON limit: {len(data)} bytes")
    atlas = (
        model.file.with_suffix(".atlas")
        .read_text(encoding="utf-8-sig")
        .strip()
        .splitlines()
    )
    pages = {r.page for r in model.regions.values()}
    if pages != {atlas[0]}:
        raise ValueError("Compiler expects one source atlas page")
    original_page = model.file.parent / atlas[0]
    atlas[0] = stem + ".png"
    atlas = "\n".join(atlas)
    out.mkdir(parents=True, exist_ok=True)
    second = out / (stem + "_back.png")
    if items:
        page, section = pack_page(second.name, items)
        page.save(second)
        atlas += "\n\n" + section
    elif second.exists():
        second.unlink()
    shutil.copyfile(original_page, out / (stem + ".png"))
    (out / (stem + ".atlas")).write_text(atlas + "\n", encoding="utf-8", newline="\n")
    result = out / (stem + ".json")
    result.write_bytes(data)
    return result


def final_idle_preview(model, path):
    front, _ = compose(list(model.layers("1_1", 0, scale=2)))
    layers = list(model.layers("2_1", 0, scale=2))
    back, (left, top) = compose(layers)
    # Measure the four animated meshes in world space, then crop the fully
    # composited pose so the close-up includes everything crossing their seams.
    focus = {"nsk_91", "nsk_112", "nsk_113", "nsk_146"}
    parts, (px, py) = compose([layer for layer in layers if layer[0] in focus])
    x0, y0, x1, y1 = parts.getbbox()
    dx, dy = px - left, py - top
    detail = back.crop((dx + x0 - 18, dy + y0 - 25, dx + x1 + 18, dy + y1 + 15))
    detail = detail.resize((detail.width * 3, detail.height * 3), Image.Resampling.NEAREST)
    front = front.crop(front.getbbox())
    back = back.crop(back.getbbox())
    official = model.regions["texiao/dz/dz0004"].original()
    official = official.crop(official.getbbox())
    official = official.resize((round(official.width * back.height / official.height), back.height),
                               Image.Resampling.LANCZOS)
    pictures = [("Front  1_1", front), ("Final back  2_1", back), ("Official  dz0004", official)]
    width = max(im.width for _, im in pictures) + 32
    row = max(im.height for _, im in pictures) + 58
    sheet = Image.new("RGB", (3 * width, row + detail.height + 64), "#253443")
    draw = ImageDraw.Draw(sheet)
    for i, (title, im) in enumerate(pictures):
        draw.text((i * width + 16, 12), title, font=font(20), fill="white")
        sheet.paste(im, (i * width + (width - im.width) // 2, row - im.height - 8), im)
    draw.line((0, row, sheet.width, row), fill="#516476")
    draw.text((16, row + 12), "Final back  /  Head, upper back and waist  /  3x detail",
              font=font(20), fill="white")
    sheet.paste(detail, ((sheet.width - detail.width) // 2, row + 46), detail)
    sheet.save(path)


def main():
    p = argparse.ArgumentParser(description=__doc__)
    for option in ("src", "recipe", "out", "preview"):
        p.add_argument("--" + option, type=Path, required=option != "preview")
    p.add_argument("--stem", required=True)
    args = p.parse_args()
    file = compile_spine(args.src, args.recipe, args.out, args.stem)
    if args.preview:
        model = Skeleton(file)
        args.preview.parent.mkdir(parents=True, exist_ok=True)
        final_regions = {"back/nsk1_91", "back/nsk1_112", "back/nsk1_113", "back/nsk1_146",
                         "texiao/dz/dz0004"}
        recipe = json.loads(args.recipe.read_bytes())
        side_label = "Back" if recipe["hide_slots"] or recipe["replace_slots"] else "Plan A Side-Back"
        if final_regions <= model.regions.keys():
            final_idle_preview(model, args.preview)
        else:
            frame_sheet(
                model, [("Front  1_1", "1_1", 0), (f"{side_label}  2_1", "2_1", 0)], args.preview
            )
        frames = [
            (f"{'Front' if view == '1' else side_label}  {view}_{suffix}    {action}  /  {time:.2f} s",
             f"{view}_{suffix}", time)
            for suffix, action, time in [(2, "Hurt", 0.10), (4, "Skill", 0.50), (11, "Ultimate", 0.10)]
            for view in ("1", "2")
        ]
        frame_sheet(
            model, frames, args.preview.with_name(args.preview.stem + "_actions.png")
        )
    print(f"{file}  {file.stat().st_size:,} bytes")


if __name__ == "__main__":
    main()
