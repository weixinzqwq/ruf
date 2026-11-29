"""Check SWF linkage and model-group publication against the 6044 assets."""

from contextlib import redirect_stderr, redirect_stdout
from io import BytesIO, StringIO
import json
import os
from pathlib import Path
import struct
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch
import zlib

from PIL import Image, JpegImagePlugin

from convert_spine_to_swf import main, part_names, publish_group
from pack_swf import pack_group, read_movie, symbol_classes


ROOT = Path(__file__).resolve().parents[3]
GROUPS = ("backpack", "battle-1", "battle-2")
FRAME_COUNTS = {"1": 35, "2": 10, "4": 30, "6": 30, "9": 30, "11": 40}


def config_frames(text):
    if text.startswith("3$"):
        animations = [item.split(":", 1) for item in text[2:].split("#")]
    else:
        animations = [("0", text)]
    results = {}
    for action, value in animations:
        frames = [part.split(",") for part in value.split(";")]
        results[action] = [(int(frame[0]), frame[3] if len(frame) == 4 else None)
                           for frame in frames]
    return results


def reference_tags(group, name):
    subdir = "backpack" if group == "backpack" else "battle"
    target = ROOT / "6044/flash" / subdir / name.replace(".swf", "~1210.swf")
    return read_movie(target)


class ModelPackingTest(unittest.TestCase):
    def setUp(self):
        temporary = TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.work = Path(temporary.name)
        self.bitmap = self.work / "frame.png"
        Image.new("RGBA", (2, 1), (200, 100, 50, 128)).save(self.bitmap)

    def manifest(self, group, *, sample=False):
        frame = {"path": self.bitmap.name, "offset_x": -15, "offset_y": -21.6}
        animations = {"0" if group == "backpack" else "1": [frame] * 5}
        if sample and group == "backpack":
            animations = {"0": [frame] * 50}
        if sample and group != "backpack":
            spine = json.loads((ROOT / "6044/h5/battle/pet6044.json").read_text(encoding="utf-8"))
            fps = spine["skeleton"]["fps"]
            animations = {action: [dict(frame) for _ in range(count)]
                          for action, count in FRAME_COUNTS.items()}
            for action, sequence in animations.items():
                animation = spine["animations"][f"{group[-1]}_{action}"]
                for event in animation.get("events", []):
                    number = max(0, round(event["time"] * fps) - 1)
                    sequence[number]["event"] = event["name"]
        path = self.work / f"{group}-frames.json"
        path.write_text(json.dumps({"pet_id": 6044, "group": group, "animations": animations}),
                        encoding="utf-8")
        return path

    def check_reference_group(self, group, paths):
        self.assertEqual([path.name for path in paths], part_names(6044, group))
        for part, path in enumerate(paths):
            with self.subTest(shard=path.name):
                version, swf_rect, rate, actual = read_movie(path)
                ref_version, ref_rect, ref_rate, reference = reference_tags(group, path.name)
                self.assertEqual((version, swf_rect, rate), (ref_version, ref_rect, ref_rate))

                symbols = symbol_classes(actual)
                self.assertEqual(set(symbols.values()), set(symbol_classes(reference).values()))
                char_ids = []
                for code, payload in actual:
                    if code in (36, 39, 87):
                        char_ids.append(struct.unpack_from("<H", payload)[0])
                    if code == 36:
                        _, fmt, width, height = struct.unpack_from("<HBHH", payload)
                        self.assertEqual(fmt, 5)
                        self.assertGreater(width, 0)
                        self.assertGreater(height, 0)
                        self.assertEqual(len(zlib.decompress(payload[7:])), width * height * 4)
                    if code in (6, 20, 21, 35, 90):
                        self.fail(f"Unexpected bitmap tag {code}")
                self.assertEqual(sorted(char_ids), sorted(symbols))
                self.assertEqual(sum(code == 82 for code, _ in actual), 1)

                configs = [payload[6:].decode("utf-8") for code, payload in actual if code == 87]
                self.assertEqual(len(configs), int(part == 0))
                if configs:
                    raw = next(payload[6:] for code, payload in reference if code == 87)
                    self.assertEqual(config_frames(configs[0]), config_frames(raw.decode("utf-8")))

    def test_reference_contract_of_all_ten_shards(self):
        for group in GROUPS:
            paths = pack_group(self.manifest(group, sample=True), self.work / "packed")
            self.check_reference_group(group, paths)

    def test_lossless_argb_is_premultiplied(self):
        path = pack_group(self.manifest("backpack"), self.work / "pack")[0]
        bitmap = next(payload for code, payload in read_movie(path)[-1] if code == 36)
        self.assertEqual(zlib.decompress(bitmap[7:]), bytes((128, 100, 50, 25)) * 2)

    def test_optional_backpack_jpeg_keeps_alpha_and_444_sampling(self):
        paths = pack_group(self.manifest("backpack"), self.work / "pack", backpack_jpeg3_444=True)
        jpeg = next(payload for code, payload in read_movie(paths[0])[-1] if code == 35)
        jpeg_end = 6 + struct.unpack_from("<I", jpeg, 2)[0]
        with Image.open(BytesIO(jpeg[6:jpeg_end])) as image:
            self.assertEqual(JpegImagePlugin.get_sampling(image), 0)
        self.assertEqual(zlib.decompress(jpeg[jpeg_end:]), bytes((128,)) * 2)

    def test_cli_skips_missing_directories_and_missing_atlas_page(self):
        partial = self.work / "backpack"
        partial.mkdir()
        (partial / "petmovie6044.json").write_text(
            '{"skeleton":{"spine":"3.7.89"},"animations":{"0":{}}}', encoding="utf-8")
        (partial / "petmovie6044.atlas").write_text("petmovie6044.png\nsize: 2,1\n", encoding="utf-8")
        output = self.work / "models"
        messages = StringIO()
        with redirect_stdout(messages), patch("convert_spine_to_swf.render_frames") as render:
            self.assertEqual(main(["--pet-id", "6044", "--output", str(output)]), 0)
            self.assertEqual(main(["--pet-id", "6044", "--output", str(output),
                                  "--backpack-spine", str(partial),
                                  "--battle-spine", str(self.work / "missing")]), 0)
        render.assert_not_called()
        self.assertIn("petmovie6044.png", messages.getvalue())
        self.assertIn("Skip battle-1", messages.getvalue())
        self.assertIn("Skip battle-2", messages.getvalue())
        self.assertFalse(output.exists())

    def test_cli_can_publish_one_face_when_other_face_is_missing(self):
        battle = self.work / "battle"
        battle.mkdir()
        (battle / "pet6044.json").write_text(
            '{"skeleton":{"spine":"3.7.89"},"animations":{"1_1":{}}}', encoding="utf-8")
        (battle / "pet6044.atlas").write_text("page.png\nsize: 2,1\n", encoding="utf-8")
        Image.new("RGBA", (2, 1), "white").save(battle / "page.png")
        presets = self.work / "presets.json"
        presets.write_text('{"battle-1":{"scale":1,"offset_x":0,"offset_y":0}}', encoding="utf-8")
        manifest = self.manifest("battle-1")
        output = self.work / "output"
        messages = StringIO()
        with redirect_stdout(messages), redirect_stderr(messages), patch(
                "convert_spine_to_swf.render_frames", return_value=manifest) as render:
            result = main(["--pet-id", "6044", "--output", str(output),
                           "--battle-spine", str(battle), "--presets", str(presets)])
        self.assertEqual(result, 0, messages.getvalue())
        self.assertEqual(render.call_count, 1)
        pointer = output / ".6044-battle-1.current"
        generation = output / pointer.read_text(encoding="ascii").strip()
        self.assertEqual(sorted(path.name for path in generation.iterdir()), part_names(6044, "battle-1"))
        self.assertFalse((output / ".6044-battle-2.current").exists())
        self.assertEqual(list(output.glob(".tmp-*")), [])

    def test_republish_keeps_committed_group_on_both_failure_paths(self):
        output = self.work / "models"
        manifest = self.manifest("backpack")
        first = publish_group(manifest, output, 6044, "backpack")
        pointer = output / ".6044-backpack.current"
        before = pointer.read_text(encoding="ascii")
        entries_before = set(output.iterdir())

        def pack_failure(_, directory, **_options):
            (directory / "petmovie6044_0.swf").write_bytes(b"FWS\x12partial")
            raise OSError("interrupted pack")

        with patch("convert_spine_to_swf.pack_group", side_effect=pack_failure):
            with self.assertRaisesRegex(OSError, "interrupted pack"):
                publish_group(manifest, output, 6044, "backpack")
        self.assertEqual(pointer.read_text(encoding="ascii"), before)
        self.assertEqual(set(output.iterdir()), entries_before)

        with patch("convert_spine_to_swf.os.replace", side_effect=OSError("pointer busy")):
            with self.assertRaisesRegex(OSError, "pointer busy"):
                publish_group(manifest, output, 6044, "backpack")
        self.assertEqual(pointer.read_text(encoding="ascii"), before)
        self.assertEqual(set(output.iterdir()), entries_before)

        second = publish_group(manifest, output, 6044, "backpack")
        self.assertNotEqual(second[0].parent, first[0].parent)
        self.assertEqual(pointer.read_text(encoding="ascii").strip(), second[0].parent.name)
        self.assertTrue(all(path.is_file() for path in first + second))
        self.assertEqual(list(output.glob(".tmp-*")), [])

    @unittest.skipUnless(os.environ.get("SPINE_SWF_CONVERTED_DIR"), "set SPINE_SWF_CONVERTED_DIR to check baked art")
    def test_converted_6044_artifacts(self):
        root = Path(os.environ["SPINE_SWF_CONVERTED_DIR"])
        for group in GROUPS:
            pointer = root / f".6044-{group}.current"
            directory = root / pointer.read_text(encoding="ascii").strip() if pointer.is_file() else root
            self.check_reference_group(group, [directory / name for name in part_names(6044, group)])


if __name__ == "__main__":
    unittest.main()
