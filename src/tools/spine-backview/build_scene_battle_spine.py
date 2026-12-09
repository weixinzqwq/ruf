"""Merge full animated peticon scene + HD character textures into a Plan A battle Spine."""

import argparse
import json
import re
import shutil
from copy import deepcopy
from pathlib import Path

from build_backview_spine import (
    apply_side_transform,
    encode_order,
    mirror,
    rebase_order,
    switch_attachments,
)
from spine_render import Skeleton, decode_order, frame_sheet


def remap_weighted_mesh(attachment, bone_idx_map):
    if attachment.get("type") != "mesh":
        return attachment
    uvs = attachment.get("uvs", [])
    verts = attachment.get("vertices", [])
    if len(verts) <= len(uvs):
        return attachment
    remapped = list(verts)
    i = 0
    n = len(remapped)
    while i < n:
        count = int(remapped[i])
        i += 1
        for _ in range(count):
            old_idx = int(remapped[i])
            remapped[i] = bone_idx_map[old_idx]
            i += 4
    out = deepcopy(attachment)
    out["vertices"] = remapped
    return out


def insert_scene_slots_into_order(order, blocks):
    """Insert each (anchor_slot, before_or_after, slot_names) block into a slot order list."""
    result = list(order)
    for anchor, position, names in blocks:
        idx = result.index(anchor)
        at = idx if position == "before" else idx + 1
        result[at:at] = names
    return result


def build_scene_fade_color(fade_out_start, fade_out_end, fade_in_start=None, fade_in_end=None):
    keys = [
        {"time": fade_out_start, "color": "ffffffff"},
        {"time": fade_out_end, "color": "ffffff00", "curve": "stepped"},
    ]
    if fade_in_start is not None and fade_in_end is not None:
        keys.append({"time": fade_in_start, "color": "ffffff00"})
        keys.append({"time": fade_in_end, "color": "ffffffff"})
    return keys


def compile_scene_battle_spine(
    action_src,
    peticon_src,
    recipe_path,
    out,
    stem,
    upgrade_hd=True,
    fit_mode="full-scene",
):
    if not re.fullmatch(r"[A-Za-z0-9_-]{1,185}", stem) or re.fullmatch(
        r"con|prn|aux|nul|(?:com|lpt)[1-9]", stem, re.IGNORECASE
    ):
        raise ValueError(f"Invalid output stem: {stem}")

    action_model = Skeleton(action_src)
    peticon_model = Skeleton(peticon_src)
    if out.resolve() in (action_model.file.parent.resolve(), peticon_model.file.parent.resolve()):
        raise ValueError("Use a separate compiled output directory")

    recipe = json.loads(recipe_path.read_bytes())
    side = recipe["mirror_side"]
    if side not in ("1", "2"):
        raise ValueError("mirror_side must be 1 or 2")
    by_layer = recipe["layers"]
    back_order = [by_layer[layer] for layer in recipe["back_draw_order"]]
    hidden = set(recipe["hide_slots"])
    if recipe["replace_slots"]:
        raise ValueError("Scene compiler expects empty replace_slots (Plan A)")

    a_data = deepcopy(action_model.data)
    p_data = peticon_model.data

    # 1. Merge bones: create static sibling 'scene_all' under 'root' with exact same setup
    #    transform as action's 'all', so scene stays anchored during hurt knockback (anim 2)
    #    while aligning with 0.000 px error in idle (anim 1).
    a_bones = a_data["bones"]
    a_bone_names = {b["name"] for b in a_bones}
    all_idx = next(i for i, b in enumerate(a_bones) if b["name"] == "all")
    scene_all = deepcopy(a_bones[all_idx])
    scene_all["name"] = "scene_all"
    a_bones.insert(all_idx + 1, scene_all)
    a_bone_names.add("scene_all")

    # Wait: inserting scene_all at all_idx + 1 shifts existing action bone indices > all_idx by +1!
    # Instead, append scene_all and all peticon-only bones AFTER action's existing bones so
    # ZERO existing action weighted-mesh bone indices need shifting!
    a_bones.pop(all_idx + 1)
    a_bones.append(scene_all)

    peticon_only_bones = []
    for b in p_data["bones"]:
        if b["name"] not in a_bone_names:
            nb = deepcopy(b)
            if nb.get("parent") == "all":
                nb["parent"] = "scene_all"
            peticon_only_bones.append(nb)
            a_bone_names.add(nb["name"])
    a_bones.extend(peticon_only_bones)

    merged_bone_index = {b["name"]: i for i, b in enumerate(a_bones)}
    peticon_bone_idx_map = {}
    for i, b in enumerate(p_data["bones"]):
        target_name = "scene_all" if b["name"] == "all" else b["name"]
        if target_name not in merged_bone_index:
            raise ValueError(f"Missing bone in merged skeleton: {target_name}")
        peticon_bone_idx_map[i] = merged_bone_index[target_name]

    # 2. Identify contiguous blocks of peticon-only scene slots and insert at matching anchors.
    orig_action_order = [s["name"] for s in a_data["slots"]]
    orig_action_set = set(orig_action_order)
    p_slots = p_data["slots"]

    blocks = []  # list of (anchor_slot, "before"|"after", [slot_dicts])
    i = 0
    while i < len(p_slots):
        if p_slots[i]["name"] in orig_action_set:
            i += 1
            continue
        start = i
        while i < len(p_slots) and p_slots[i]["name"] not in orig_action_set:
            i += 1
        group = []
        for s in p_slots[start:i]:
            ns = deepcopy(s)
            if ns["bone"] == "all":
                ns["bone"] = "scene_all"
            group.append(ns)
        if start > 0 and p_slots[start - 1]["name"] in orig_action_set:
            blocks.append((p_slots[start - 1]["name"], "after", group))
        elif i < len(p_slots) and p_slots[i]["name"] in orig_action_set:
            blocks.append((p_slots[i]["name"], "before", group))
        else:
            blocks.append((orig_action_order[0], "before", group))

    scene_slot_names = [s["name"] for _, _, grp in blocks for s in grp]
    merged_slots = list(a_data["slots"])
    for anchor, pos, grp in blocks:
        idx = next(j for j, s in enumerate(merged_slots) if s["name"] == anchor)
        at = idx if pos == "before" else idx + 1
        merged_slots[at:at] = grp
    a_data["slots"] = merged_slots
    merged_order = [s["name"] for s in merged_slots]
    block_name_specs = [(anchor, pos, [s["name"] for s in grp]) for anchor, pos, grp in blocks]

    # 3. Copy scene attachments (remapping bone indices) & optionally upgrade character meshes
    #    from action's low-res nsk1_<N> to peticon's 2.8x HD nsk_<N> on the scene atlas page.
    a_skin = a_data["skins"][0]["attachments"] if isinstance(a_data["skins"], list) else a_data["skins"]["default"]
    p_skin = p_data["skins"][0]["attachments"] if isinstance(p_data["skins"], list) else p_data["skins"]["default"]
    p_region_names = set(peticon_model.regions.keys())

    for sname in scene_slot_names:
        amap = {}
        for aname, aval in p_skin.get(sname, {}).items():
            remapped = remap_weighted_mesh(aval, peticon_bone_idx_map)
            if "path" not in remapped:
                remapped["path"] = aname
            amap[aname] = remapped
        a_skin[sname] = amap

    hd_upgraded = 0
    if upgrade_hd:
        for sname, amap in a_skin.items():
            if sname not in orig_action_set:
                continue
            for aname, aval in amap.items():
                if aname.startswith("nsk1_") and aval.get("type") == "mesh":
                    hd_region = "nsk_" + aname[5:]
                    if hd_region in p_region_names:
                        aval["path"] = hd_region
                        hd_upgraded += 1

    # 4. Rebase existing drawOrder tracks in source animations to merged_order BEFORE cloning.
    scene_bone_names = {b["name"] for b in peticon_only_bones}
    peticon_idle_bones = {
        bname: deepcopy(track)
        for bname, track in p_data["animations"]["1"].get("bones", {}).items()
        if bname in scene_bone_names
    }

    source_anims = {}
    for aname, anim in a_data["animations"].items():
        cur = deepcopy(anim)
        keys = cur.pop("drawOrder", None)
        if keys is None:
            keys = cur.pop("draworder", None)
        if keys is not None:
            rebuilt = []
            for key in keys:
                old_ord = decode_order(orig_action_order, key.get("offsets", []))
                new_ord = insert_scene_slots_into_order(old_ord, block_name_specs)
                rebuilt.append(
                    {"time": key.get("time", 0), "offsets": encode_order(merged_order, new_ord)}
                )
            cur["drawOrder"] = rebuilt
        source_anims[aname] = cur

    # 5. Compile 1_0..1_15 and 2_0..2_15 animations:
    #    - Suffix '0' (1_0 / 2_0): hide all 55 scene slots so engine registration::pose_bounds
    #      measures exact character-only bounds (character stays full Plan A size, zero shrink!).
    #    - Idle ('1'): attach full 2.667s animated dragon/screen/water/swallows from peticon6592.
    #    - Hurt ('2', 0.50s): scene stays anchored on scene_all at setup pose.
    #    - Skill ('3', 1.833s): smoothly fade scene out at 0.00s -> 0.15s during turnaround/cast,
    #      then fade back in 1.50s -> 1.833s.
    #    - Ultimate ('4', 2.667s): hide scene at 0.1667s in sync with character disappearance.
    actions = recipe["action_map"]
    if set(actions) != {str(i) for i in range(16)}:
        raise ValueError("action_map must define suffixes 0 through 15")

    a_data["animations"] = {}
    root = a_data["bones"][0]["name"]
    for view in ("1", "2"):
        for suffix, original in actions.items():
            anim = deepcopy(source_anims[original])
            slots_tl = anim.setdefault("slots", {})
            bones_tl = anim.setdefault("bones", {})

            if suffix == "0" and fit_mode == "character-only":
                for sname in scene_slot_names:
                    slots_tl.setdefault(sname, {})["attachment"] = [{"time": 0, "name": None}]
            elif original == "1":
                for bname, track in peticon_idle_bones.items():
                    bones_tl[bname] = deepcopy(track)
            elif original == "3":
                fade = build_scene_fade_color(0.0, 0.15, 1.50, 1.8333)
                for sname in scene_slot_names:
                    slots_tl.setdefault(sname, {})["color"] = deepcopy(fade)
            elif original == "4":
                fade = build_scene_fade_color(0.0, 0.1667)
                for sname in scene_slot_names:
                    st = slots_tl.setdefault(sname, {})
                    st["color"] = deepcopy(fade)
                    st["attachment"] = [{"time": 0.1667, "name": None}]

            if view == side:
                mirror(anim, root)
            apply_side_transform(anim, root, recipe.get("side_transform", {}).get(view, {}))
            if view == "2":
                if hidden:
                    switch_attachments(anim, hidden, {})
                rebase_order(anim, merged_order, back_order)
            a_data["animations"][f"{view}_{suffix}"] = anim

    # 6. Write JSON + 2-page Atlas + PNGs
    data = json.dumps(a_data, separators=(",", ":"), ensure_ascii=False).encode("utf-8")
    if len(data) >= 8 * 1024 * 1024:
        raise ValueError(f"Skeleton exceeds navigator 8 MiB JSON limit: {len(data)} bytes")

    a_atlas_lines = (
        action_model.file.with_suffix(".atlas")
        .read_text(encoding="utf-8-sig")
        .strip()
        .splitlines()
    )
    p_atlas_lines = (
        peticon_model.file.with_suffix(".atlas")
        .read_text(encoding="utf-8-sig")
        .strip()
        .splitlines()
    )
    a_page_src = action_model.file.parent / a_atlas_lines[0]
    p_page_src = peticon_model.file.parent / p_atlas_lines[0]

    a_atlas_lines[0] = f"{stem}.png"
    p_atlas_lines[0] = f"{stem}_scene.png"
    combined_atlas = "\n".join(a_atlas_lines) + "\n\n" + "\n".join(p_atlas_lines) + "\n"

    out.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(a_page_src, out / f"{stem}.png")
    shutil.copyfile(p_page_src, out / f"{stem}_scene.png")
    back_png = out / f"{stem}_back.png"
    if back_png.exists():
        back_png.unlink()
    (out / f"{stem}.atlas").write_text(combined_atlas, encoding="utf-8", newline="\n")
    result = out / f"{stem}.json"
    result.write_bytes(data)
    print(
        f"{result}  {result.stat().st_size:,} bytes  "
        f"(bones={len(a_bones)}, slots={len(merged_slots)}, scene_slots={len(scene_slot_names)}, hd_char_meshes={hd_upgraded})"
    )
    return result


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--src", type=Path, required=True, help="Battle action Spine dir (e.g. action6592)")
    p.add_argument("--peticon", type=Path, required=True, help="Backpack peticon Spine dir (e.g. peticon6592)")
    p.add_argument("--recipe", type=Path, required=True, help="Plan A recipe JSON")
    p.add_argument("--out", type=Path, required=True, help="Output bundle directory")
    p.add_argument("--stem", required=True, help="Output file stem (e.g. pet5512)")
    p.add_argument("--preview", type=Path, help="Optional idle + actions preview PNG path")
    p.add_argument("--no-hd-upgrade", action="store_true", help="Keep low-res battle character textures")
    p.add_argument(
        "--fit-mode",
        choices=("full-scene", "character-only"),
        default="full-scene",
        help="Registration bounds mode: full-scene (match official 5507 fit) or character-only",
    )
    args = p.parse_args()

    file = compile_scene_battle_spine(
        args.src,
        args.peticon,
        args.recipe,
        args.out,
        args.stem,
        upgrade_hd=not args.no_hd_upgrade,
        fit_mode=args.fit_mode,
    )
    if args.preview:
        model = Skeleton(file)
        args.preview.parent.mkdir(parents=True, exist_ok=True)
        frame_sheet(
            model,
            [
                ("Reg 1_0 (char-only)", "1_0", 0),
                ("Front 1_1 (full scene)", "1_1", 0),
                ("Plan A Scene 2_1 (full scene)", "2_1", 0),
            ],
            args.preview,
        )
        frames = [
            (f"{'Front' if view == '1' else 'Plan A Scene'}  {view}_{suffix}  {label} / {t:.2f}s", f"{view}_{suffix}", t)
            for suffix, label, t in [
                (2, "Hurt", 0.10),
                (4, "Skill faded", 0.50),
                (11, "Ult start", 0.05),
                (11, "Ult hidden", 0.25),
            ]
            for view in ("1", "2")
        ]
        frame_sheet(model, frames, args.preview.with_name(args.preview.stem + "_actions.png"))


if __name__ == "__main__":
    main()
