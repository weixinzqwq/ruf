"""Bake complete Spine model groups and publish them for the desktop navigator."""

import argparse
import json
import math
import os
from pathlib import Path
import sys
from tempfile import TemporaryDirectory
from uuid import uuid4

from pack_swf import pack_group
from render_spine import MissingSpineInput, load_input, render_frames


PRESETS = Path(__file__).with_name("presets.json")
GROUPS = ("backpack", "battle-1", "battle-2")


def part_names(pet_id, group):
    if group == "backpack":
        return [f"petmovie{pet_id}_{part}.swf" for part in range(4)]
    face = group.removeprefix("battle-")
    return [f"pet{pet_id}_{face}_{part}.swf" for part in range(3)]


def publish_group(manifest, output, pet_id, group, *, backpack_jpeg3_444=False):
    output = output.resolve()
    output.mkdir(parents=True, exist_ok=True)
    stem = f"{pet_id}-{group}"
    generation = output / f".{stem}-{uuid4().hex}"
    with TemporaryDirectory(prefix=f".tmp-{stem}-", dir=output) as temporary:
        stage = Path(temporary)
        shards = stage / "shards"
        shards.mkdir()
        paths = pack_group(manifest, shards, backpack_jpeg3_444=backpack_jpeg3_444)
        expected = [shards / name for name in part_names(pet_id, group)]
        if set(paths) != set(expected) or set(shards.iterdir()) != set(expected):
            raise ValueError(f"Unexpected SWF shard set for {group}")
        for path in expected:
            with path.open("rb") as source:
                header = source.read(8)
                size = source.seek(0, os.SEEK_END)
            if size <= 8 or header[:3] not in (b"CWS", b"FWS", b"ZWS"):
                raise ValueError(f"Invalid SWF header in {path.name}")

        pointer = stage / "current"
        pointer.write_text(generation.name + "\n", encoding="ascii")
        # Readers pin a generation. The pointer is the only visible commit step.
        shards.rename(generation)
        try:
            os.replace(pointer, output / f".{stem}.current")
        except OSError:
            # The destination is a newly created, direct child of output.
            for path in expected:
                (generation / path.name).unlink()
            generation.rmdir()
            raise
    return [generation / path.name for path in expected]


def pet_id_arg(value):
    pet_id = int(value)
    if not 0 < pet_id <= 0xFFFF_FFFF:
        raise argparse.ArgumentTypeError("pet ID must be a positive u32")
    return pet_id


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--pet-id", type=pet_id_arg, required=True)
    parser.add_argument("--backpack-spine", type=Path)
    parser.add_argument("--battle-spine", type=Path)
    parser.add_argument("--ssaa", type=int, choices=(2, 4), default=2)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--presets", type=Path, default=PRESETS)
    parser.add_argument("--scale", type=float)
    parser.add_argument("--offset-x", type=float)
    parser.add_argument("--offset-y", type=float)
    parser.add_argument("--runtime", type=Path, help="Local Spine 3.7 WebGL runtime bundle")
    parser.add_argument("--browser", type=Path, help="Path to Edge or Chromium")
    parser.add_argument("--backpack-jpeg3-444", action="store_true")
    args = parser.parse_args(argv)
    sources = {
        "backpack": args.backpack_spine,
        "battle-1": args.battle_spine,
        "battle-2": args.battle_spine,
    }
    overrides = {key: value for key, value in (
        ("scale", args.scale), ("offset_x", args.offset_x), ("offset_y", args.offset_y)
    ) if value is not None}

    failures = False
    for group, directory in sources.items():
        if directory is None:
            print(f"Skip {group}: no Spine directory supplied")
            continue
        try:
            spine = load_input(directory, args.pet_id, group)
            preset = json.loads(args.presets.read_text(encoding="utf-8"))[group] | overrides
            values = [preset["scale"], preset["offset_x"], preset["offset_y"]]
            if not all(math.isfinite(value) for value in values) or values[0] <= 0:
                raise ValueError("expected finite offsets and a positive scale")
            with TemporaryDirectory(prefix=f"aola-spine-{args.pet_id}-{group}-") as temp:
                manifest = render_frames(
                    spine, preset, args.ssaa, Path(temp), runtime=args.runtime, browser=args.browser,
                )
                paths = publish_group(
                    manifest, args.output, args.pet_id, group,
                    backpack_jpeg3_444=args.backpack_jpeg3_444,
                )
            print(f"Published {group}: {len(paths)} SWFs in {paths[0].parent}")
        except MissingSpineInput as error:
            print(f"Skip {group}: {error}")
        except (OSError, ValueError, KeyError, RuntimeError) as error:
            print(f"Failed {group}: {error}", file=sys.stderr)
            failures = True
    return int(failures)


if __name__ == "__main__":
    raise SystemExit(main())
