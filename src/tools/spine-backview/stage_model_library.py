"""Install a Spine model or static poster into a local model library. Run with --help for arguments."""

import argparse
from copy import deepcopy
import json
import re
import shutil
import tempfile
from pathlib import Path

RESERVED = re.compile(r"con|prn|aux|nul|com[1-9]|lpt[1-9]", re.I)


def component(value, pattern):
    if not re.fullmatch(pattern, value) or RESERVED.fullmatch(value):
        raise ValueError(f"Invalid library path component: {value!r}")
    return value


def unique(paths, label):
    paths = list(paths)
    if len(paths) != 1:
        raise ValueError(f"Expected one {label}, found {len(paths)}")
    return paths[0]


def files(directory, suffix):
    return [p for p in directory.iterdir() if p.is_file() and p.suffix.lower() == suffix]


def copy_atlas(atlas, out, prefix):
    """Normalize page headers. Namespace HD regions so the two atlases can coexist."""
    sections = re.split(r"\n\s*\n", atlas.read_text(encoding="utf-8-sig").strip())
    regions = set()
    pages = []
    for i, section in enumerate(sections):
        lines = section.splitlines()
        if not lines:
            raise ValueError(f"Empty atlas: {atlas}")
        name = lines[0].strip()
        if not re.fullmatch(r"[\w ()-][\w. ()-]*\.png", name, re.I) or RESERVED.fullmatch(name.split(".")[0]):
            raise ValueError(f"Invalid atlas page: {name!r}")
        page = atlas.parent / name
        if not page.is_file() and len(sections) == 1:
            page = unique(files(atlas.parent, ".png"), "PNG for stale atlas header")
        lines[0] = prefix + (f"-{i + 1}" if i else "") + ".png"
        shutil.copyfile(page, out / lines[0])
        for j in range(1, len(lines)):
            region = lines[j].strip()
            if ":" not in region:
                regions.add(region)
                if prefix == "hd":
                    lines[j] = "hd/" + region
        pages.append("\n".join(lines))
    return pages, regions


def use_hd(data, regions):
    aliases = {"2": "jd", "jd": "2", "nsk1": "nsk", "nsk": "nsk1"}
    skins = data["skins"]
    attachments = (s.get("attachments", {}) for s in skins) if isinstance(skins, list) else skins.values()
    count = 0
    for skin in attachments:
        for slot in skin.values():
            for name, attachment in slot.items():
                if attachment.get("type", "region") not in {"region", "mesh", "linkedmesh"}:
                    continue
                region = attachment.get("path", attachment.get("name", name))
                match = re.fullmatch(r"(2|jd|nsk1|nsk)_([0-9]+)", region)
                if match:
                    hd = aliases[match[1]] + "_" + match[2]
                    if hd in regions:
                        attachment["path"] = "hd/" + hd
                        count += 1
    if not count:
        raise ValueError("No corresponding HD peticon regions")
    return count


def adapt_aoqi_actions(data):
    animations = data["animations"]
    if any(re.fullmatch(r"[12]_\d+", key) for key in animations):
        return  # Already prepared for Aola, including authored back/scene variants.
    recipe = json.loads(Path(__file__).with_name("recipe_6592_plan_a.json").read_bytes())
    actions = recipe["action_map"]
    if not set(actions.values()) <= animations.keys():
        return  # Custom action names are preserved for prepared or partial assets.
    from build_backview_spine import mirror

    result = {}
    for suffix, key in actions.items():
        result[f"1_{suffix}"] = animations[key]
        back = deepcopy(animations[key])
        mirror(back, data["bones"][0]["name"])
        result[f"2_{suffix}"] = back
    data["animations"] = result


def prepare_spine(src, new, dest, source, slot, hd_peticon):
    skeleton = src / "model.json"
    if not (skeleton.is_file() and skeleton.with_suffix(".atlas").is_file()):
        skeleton = unique((p for p in files(src, ".json") if p.name.lower() != "meta.json"), "Spine JSON")
    atlas = skeleton.with_suffix(".atlas")
    if not atlas.is_file():
        atlas = unique(files(src, ".atlas"), "Spine atlas")

    new.mkdir()
    pages, _ = copy_atlas(atlas, new, "model")
    data = json.loads(skeleton.read_text(encoding="utf-8-sig"))
    if source == "aoqi" and slot == "battle":
        adapt_aoqi_actions(data)
    upgraded = 0
    if hd_peticon:
        hd_pages, regions = copy_atlas(unique(files(hd_peticon, ".atlas"), "HD atlas"), new, "hd")
        upgraded = use_hd(data, regions)
        pages.extend(hd_pages)
    (new / "model.atlas").write_text("\n\n".join(pages) + "\n", encoding="utf-8")
    (new / "model.json").write_text(json.dumps(data, ensure_ascii=False, separators=(",", ":")), encoding="utf-8")
    limits = {".json": 8 << 20, ".atlas": 512 << 10, ".png": 32 << 20}
    sizes = [(p.suffix, p.stat().st_size) for p in new.iterdir()]
    if (len(pages) > 64 or sum(n for _, n in sizes) > 128 << 20
            or any(n > limits[ext] for ext, n in sizes)):
        raise ValueError("Model exceeds native Spine resource limits")
    for settings in (src / "meta.json", dest / "meta.json"):
        if settings.is_file():
            shutil.copyfile(settings, new / "meta.json")
    return upgraded


def stage(models_root, source, model_id, slot, src, variant=None, name=None, default=False, hd_peticon=None, poster_fit=None):
    component(source, r"[a-z][a-z0-9_-]{1,15}")
    component(model_id, r"[a-zA-Z0-9_-]{1,64}")
    if source == "aola" or slot not in {"battle", "backpack", "poster"}:
        raise ValueError("Expected an external source and a valid model slot")
    if default and not variant or hd_peticon and slot != "battle":
        raise ValueError("--default requires --variant and --hd-peticon requires --slot battle")
    if poster_fit and (slot != "poster" or poster_fit not in {"cover", "contain"}):
        raise ValueError("--poster-fit requires a poster and cover or contain")
    image = slot == "poster" and src.is_file()
    if image and src.suffix.lower() not in {".png", ".jpg", ".jpeg", ".webp"}:
        raise ValueError("Unsupported poster format")
    folder = slot if variant is None else slot + "@" + component(variant, r"[A-Za-z0-9_-]{1,32}")
    root = models_root / source / model_id
    dest = root / folder
    if image:
        dest = dest.with_suffix(".png" if src.suffix.lower() == ".webp" else src.suffix.lower())
    inputs = [src] if hd_peticon is None else [src, hd_peticon]
    if any(dest.resolve().is_relative_to(i.resolve()) or i.resolve().is_relative_to(dest.resolve()) for i in inputs):
        raise ValueError("Input and installed slot must be separate directories")
    root.mkdir(parents=True, exist_ok=True)
    # Serialize updates to the shared root metadata, including different slots.
    lock = root / ".stage-lock"
    lock.mkdir()
    try:
        with tempfile.TemporaryDirectory(dir=root) as work:
            work = Path(work)
            new = work / "new"
            upgraded = 0
            updates = {}
            if image:
                if (root / folder).is_dir() and files(root / folder, ".atlas"):
                    raise ValueError("This target contains a Spine poster. Choose another variant.")
                if any(src.resolve() == (root / (folder + ext)).resolve() for ext in (".png", ".jpg", ".jpeg")):
                    raise ValueError("Input must be separate from the installed poster")
                if src.suffix.lower() == ".webp":
                    from PIL import Image
                    with Image.open(src) as im:
                        im.convert("RGBA").save(new, format="PNG")
                else:
                    shutil.copyfile(src, new)
                if new.stat().st_size > 32 << 20:
                    raise ValueError("Poster exceeds 32 MiB")
                if poster_fit:
                    sidecar = root / (folder + ".meta.json")
                    settings = json.loads(sidecar.read_bytes()) if sidecar.exists() else {}
                    settings["posterFit"] = poster_fit
                    side = work / "poster-meta"
                    side.write_text(json.dumps(settings, ensure_ascii=False), encoding="utf-8")
                    updates[sidecar] = side
            else:
                upgraded = prepare_spine(src, new, dest, source, slot, hd_peticon)
                if poster_fit:
                    side = new / "meta.json"
                    settings = json.loads(side.read_bytes()) if side.exists() else {}
                    settings["posterFit"] = poster_fit
                    side.write_text(json.dumps(settings, ensure_ascii=False), encoding="utf-8")
            meta_file = root / "meta.json"
            meta = json.loads(meta_file.read_text(encoding="utf-8-sig")) if meta_file.exists() else {}
            if not isinstance(meta, dict):
                raise ValueError("Model meta.json must contain an object")
            if name is not None:
                meta["name"] = name
            if default:
                meta[f"default{slot.title()}Variant"] = variant
            updated = work / "meta.json"
            updated.write_text(json.dumps(meta, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
            updates[dest] = new
            updates[meta_file] = updated
            if image:
                for ext in (".png", ".jpeg", ".jpg"):
                    updates.setdefault(root / (folder + ext), None)
            # Keep every previous representation until the complete slot and metadata are installed.
            backups = {}
            installed = []
            try:
                for i, (path, replacement) in enumerate(updates.items()):
                    if path.exists():
                        backup = work / f"previous-{i}"
                        path.rename(backup)
                        backups[path] = backup
                    if replacement is not None:
                        replacement.rename(path)
                        installed.append((path, replacement))
            except OSError:
                for path, replacement in reversed(installed):
                    path.rename(replacement)
                for path, backup in backups.items():
                    backup.rename(path)
                raise
    finally:
        lock.rmdir()
    return dest, upgraded


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--models-root", type=Path, required=True)
    parser.add_argument("--source", required=True)
    parser.add_argument("--id", dest="model_id", required=True)
    parser.add_argument("--slot", choices=["backpack", "battle", "poster"], required=True)
    parser.add_argument("--input", dest="src", type=Path, required=True)
    parser.add_argument("--variant")
    parser.add_argument("--poster-fit", choices=["cover", "contain"])
    parser.add_argument("--name")
    parser.add_argument("--default", action="store_true", help="Make this variant the fallback for a missing bare slot")
    parser.add_argument("--hd-peticon", type=Path, help="Use matching peticon regions for battle attachments")
    try:
        dest, upgraded = stage(**vars(parser.parse_args()))
    except (OSError, ValueError) as error:
        parser.exit(1, f"{error}\n")
    print(f"Installed {dest} ({upgraded} HD attachments)")


if __name__ == "__main__":
    main()
