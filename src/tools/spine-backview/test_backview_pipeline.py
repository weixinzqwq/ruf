"""Run offline as a script. ACTION6592_SRC may point to another copy of the fixture."""

import itertools
import json
import os
import tempfile
import unittest
from pathlib import Path

import numpy as np
from build_backview_spine import compile_spine, encode_order, mirror, pack_page
from PIL import Image
from scipy import ndimage
from prepare_repaints import prepare
from spine_render import (
    Region,
    Skeleton,
    atlas_regions,
    compose,
    decode_order,
    rasterize,
    sample,
)

RECIPE = Path(__file__).with_name("recipe_6592.json")
PLAN_A = Path(__file__).with_name("recipe_6592_plan_a.json")
SOURCE = Path(os.environ.get("ACTION6592_SRC", r"D:\game\aoqi_test\models\action6592"))


class LibraryStageTest(unittest.TestCase):
    def test_static_and_spine_posters(self):
        from stage_model_library import stage
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            src = root / "input"
            src.mkdir()
            im = Image.new("RGBA", (5, 2), (23, 81, 153, 127))
            im.save(src / "body.png")
            (src / "body.atlas").write_text("body.png\nsize: 5,2\nregion\n  bounds: 0,0,5,2\n")
            data = {"animations":{"animation":{}}}
            (src / "body.json").write_text(json.dumps(data))
            models = root / "models"
            dest, _ = stage(models, "aoqi", "7600", "poster", src)
            self.assertEqual(json.loads((dest/"model.json").read_bytes()), data)
            self.assertTrue((dest/"model.png").is_file())
            image = root / "sample.webp"
            im.save(image, lossless=True)
            dest, _ = stage(models, "aoqi", "7600", "poster", image, "static", "Test", True, poster_fit="contain")
            self.assertEqual(dest.name, "poster@static.png")
            with Image.open(dest) as result:
                self.assertEqual(result.tobytes(), im.tobytes())
            self.assertEqual(json.loads((dest.parent/"meta.json").read_bytes())["defaultPosterVariant"], "static")
            self.assertEqual(json.loads(dest.with_suffix(".meta.json").read_bytes())["posterFit"], "contain")

    def test_stages_hd_pages_actions_and_default_variant(self):
        from stage_model_library import stage

        with tempfile.TemporaryDirectory() as tmp:
            models = Path(tmp) / "models"
            action, icon = Path(tmp) / "action", Path(tmp) / "peticon"
            for folder, regions in [(action, ("2_7", "nsk1_5")), (icon, ("jd_7", "nsk_5"))]:
                folder.mkdir()
                Image.new("RGBA", (1, 1), "white").save(folder / "actual.png")
                atlas = "old-name.png\nsize: 1,1\n"
                for region in regions:
                    atlas += region + "\n  bounds: 0,0,1,1\n"
                (folder / "input.atlas").write_text(atlas)
            model = {"bones": [{"name": "root"}], "animations": {str(i): {} for i in range(1, 5)},
                     "skins": {"default": {"body": {"2_7": {}, "nsk1_5": {"type": "mesh"}}}}}
            (action / "input.json").write_text(json.dumps(model))
            dest, count = stage(models, "aoqi", "sample", "battle", action, variant="hd",
                                name="Sample", default=True, hd_peticon=icon)
            self.assertEqual(count, 2)
            self.assertEqual(dest, models / "aoqi/sample/battle@hd")
            installed = json.loads((dest / "model.json").read_bytes())
            self.assertEqual(set(installed["animations"]), {f"{side}_{i}" for side in (1, 2) for i in range(16)})
            self.assertEqual(installed["skins"]["default"]["body"]["2_7"]["path"], "hd/jd_7")
            self.assertEqual(installed["skins"]["default"]["body"]["nsk1_5"]["path"], "hd/nsk_5")
            atlas = (dest / "model.atlas").read_text()
            self.assertTrue(atlas.startswith("model.png\n"))
            self.assertIn("\n\nhd.png\n", atlas)
            for page in ["model.png", "hd.png"]:
                self.assertEqual((dest / page).read_bytes(), (icon / "actual.png").read_bytes())
            stage(models, "aoqi", "sample", "backpack", action)
            self.assertEqual(json.loads((dest.parent / "meta.json").read_bytes()),
                             {"name": "Sample", "defaultBattleVariant": "hd"})
            self.assertEqual(json.loads((action / "input.json").read_bytes()), model)


class RendererTest(unittest.TestCase):
    def test_white_matte_margins_and_enclosed_highlight(self):
        raw = Image.new("RGB", (150, 130), "white")
        raw.paste("#aa5020", (51, 19, 111, 79))
        raw.paste("white", (68, 36, 94, 62))
        template = Image.new("RGBA", (16, 18))
        template.paste((0, 0, 0, 255), (1, 4, 13, 16))
        result = prepare(raw, template)
        aligned = raw.crop((51, 19, 111, 79)).resize((12, 12), Image.Resampling.LANCZOS)
        self.assertEqual(result.getpixel((7, 10)), (*aligned.getpixel((6, 6)), 255))
        self.assertEqual(result.getpixel((0, 0)), (170, 80, 32, 0))
        self.assertEqual(result.getpixel((12, 15)), (170, 80, 32, 255))
        np.testing.assert_equal(np.asarray(result.getchannel("A")), np.asarray(template.getchannel("A")))

    def test_rust_offset_backfill(self):
        setup = list("abcdef")
        # Entries sorted by setup index, not destination. Slots b,d keep their order.
        self.assertEqual(
            decode_order(
                setup, [{"slot": "a", "offset": 3}, {"slot": "c", "offset": -2}]
            ),
            list("cbdaef"),
        )
        for order in itertools.permutations(setup):
            self.assertEqual(
                decode_order(setup, encode_order(setup, order)), list(order)
            )
        for offsets in [
            [{"slot": "f", "offset": 1}],
            [{"slot": "c", "offset": 1}, {"slot": "a", "offset": 2}],
            [{"slot": "a", "offset": 1}, {"slot": "b", "offset": 0}],
        ]:
            with self.assertRaises(ValueError):
                decode_order(setup, offsets)

    def test_curves_mirroring(self):
        values = lambda k: k["angle"]
        a, b = {"angle": 175}, {"time": 1, "angle": -175}
        self.assertEqual(sample([a, b], 0.5, values, True), 180)
        self.assertEqual(sample([dict(a, curve="stepped"), b], 0.5, values, True), 175)
        self.assertIsNone(sample([b], 0.5, values))
        for curve in [
            {"curve": [0.25, 0, 0.75, 0]},
            {"curve": 0.25, "c3": 0.75, "c4": 0},
        ]:
            self.assertAlmostEqual(
                sample([dict(a, **curve), b], 0.5, values, True), 176.25
            )
        anim = {
            "bones": {
                "root": {
                    "rotate": [a.copy()],
                    "translate": [{"x": 7, "y": 2}],
                    "scale": [{"time": 1, "x": 2, "y": 3}],
                }
            }
        }
        mirror(anim, "root")
        root = anim["bones"]["root"]
        self.assertEqual(root["rotate"][0]["angle"], -175)
        self.assertEqual(root["translate"][0], {"x": -7, "y": 2})
        self.assertEqual([(k["x"], k["y"]) for k in root["scale"]], [(-1, 1), (-2, 3)])
        self.assertEqual(root["scale"][0]["curve"], "stepped")

    def test_trim_rotation_and_page_packing(self):
        pixels = np.arange(6 * 4, dtype=np.uint8).reshape(2, 3, 4)
        pixels[:, :, 3] = 255
        upright = Image.fromarray(pixels)
        with tempfile.TemporaryDirectory() as tmp:
            out = Path(tmp)
            upright.transpose(Image.Transpose.ROTATE_90).save(out / "a.png")
            atlas = "a.png\nsize: 2,3\nimage\n rotate: true\n xy: 0,0\n size: 3,2\n orig: 7,6\n offset: 1,3"
            path = out / "file.atlas"
            path.write_text(atlas)
            original = atlas_regions(path)["image"]
            self.assertEqual(original.box(), (1, 1, 4, 3))
            np.testing.assert_equal(np.asarray(original.image), pixels)
            page, second = pack_page(
                "b.png",
                [
                    ("back/image", original.image, original),
                    ("back/other", original.image, original),
                ],
            )
            page.save(out / "b.png")
            path.write_text(atlas + "\n\n" + second)
            packed = atlas_regions(path)
            for name in ("back/image", "back/other"):
                self.assertEqual(packed[name].page, "b.png")
                self.assertEqual(packed[name].rotation, 0)
                np.testing.assert_equal(
                    np.asarray(packed[name].original()), np.asarray(original.original())
                )

    def test_region_and_weighted_vertices(self):
        model = Skeleton.__new__(Skeleton)
        region = Region(Image.new("RGBA", (2, 2)), (4, 4), (1, 1), "a.png", 0)
        identity = np.eye(3)
        shift = np.array([[1, 0, 4], [0, 1, 6], [0, 0, 1]])
        pts, uv, _ = model.geometry(
            {"x": 2, "width": 8, "height": 8}, region, identity, []
        )
        np.testing.assert_allclose(pts, [[0, -2], [0, 2], [4, 2], [4, -2]], atol=1e-8)
        np.testing.assert_equal(uv, [[0, 2], [0, 0], [2, 0], [2, 2]])
        mesh = {
            "type": "mesh",
            "uvs": [0.25, 0.25, 0.75, 0.25, 0.25, 0.75],
            "triangles": [0, 1, 2],
            "vertices": [2, 0, 0, 0, 0.25, 1, 0, 0, 0.75, 1, 0, 2, 0, 1, 1, 1, 0, 2, 1],
        }
        pts, uv, _ = model.geometry(mesh, region, identity, [identity, shift])
        np.testing.assert_equal(pts, [[3, 4.5], [2, 0], [4, 8]])
        np.testing.assert_equal(uv, [[0, 0], [2, 0], [0, 2]])

    def test_triangle_coverage_and_blend(self):
        verts = np.array([[0, 0], [0, 2], [2, 2], [2, 0]])
        tex = np.ones((2, 2, 4), np.float32) * [0.5, 0, 0, 0.5]
        xy, pix = rasterize(verts, verts, [(0, 1, 2), (0, 2, 3)], tex)
        base = np.ones_like(pix) * [0, 0, 1, 1]
        for blend, rgb in [
            ("normal", [128, 0, 128, 255]),
            ("additive", [128, 0, 255, 255]),
        ]:
            im, _ = compose([("blue", xy, base, "normal"), ("red", xy, pix, blend)])
            self.assertEqual(list(im.getpixel((0, 0))), rgb)
            self.assertEqual(im.getbbox(), (0, 0, 2, 2))


class Action6592Test(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.tmp = tempfile.TemporaryDirectory()
        cls.addClassCleanup(cls.tmp.cleanup)
        cls.out = Path(cls.tmp.name)
        cls.source = Skeleton(SOURCE)
        cls.recipe = json.loads(RECIPE.read_bytes())
        bundle = os.environ.get("ACTION6592_BUNDLE")
        cls.file = (Path(bundle) if bundle else
                    compile_spine(SOURCE, RECIPE, cls.out / "compiled", "pet5512"))
        cls.model = Skeleton(cls.file)

    def test_bones_geometry_aliases_and_budget(self):
        model, src = self.model, self.source
        self.assertEqual(model.data["bones"], src.data["bones"])
        self.assertEqual(model.data["slots"], src.data["slots"])
        for slot, attachments in src.skin.items():
            self.assertEqual({k: model.skin[slot][k] for k in attachments}, attachments)
        self.assertEqual(len(model.slots), 141)
        self.assertEqual(
            set(model.data["animations"]),
            {f"{v}_{i}" for v in (1, 2) for i in range(16)},
        )
        self.assertLess(self.file.stat().st_size, 8 * 1024 * 1024)
        stem = self.file.stem
        self.assertEqual({r.page for r in model.regions.values()}, {stem + ".png", stem + "_back.png"})
        for suffix, action in self.recipe["action_map"].items():
            a = model.data["animations"]["1_" + suffix]
            self.assertEqual(a, src.data["animations"][action])
            b = model.data["animations"]["2_" + suffix]
            for slot in self.recipe["hide_slots"]:
                self.assertEqual(
                    b["slots"][slot]["attachment"], [{"time": 0, "name": None}]
                )
            self.assertEqual(b["bones"]["root"]["scale"][0]["x"], -1)

    def test_four_repaints_and_template_edges(self):
        expected = {"nsk_112": (36, 44), "nsk_113": (31, 39),
                    "nsk_146": (74, 39), "nsk_91": (22, 25)}
        self.assertEqual(expected.keys(), self.recipe["replace_slots"].keys())
        for slot, size in expected.items():
            name = self.source.slots[slot]["attachment"]
            region = self.source.regions[name]
            with Image.open(RECIPE.parent / self.recipe["replace_slots"][slot]) as im:
                self.assertEqual((im.mode, im.size), ("RGBA", size))
                rgba = np.asarray(im)
                np.testing.assert_equal(rgba[:, :, 3], np.asarray(region.original())[:, :, 3])
                edge = ~ndimage.binary_erosion(rgba[:, :, 3] >= 240)
                self.assertFalse((rgba[:, :, :3].min(axis=2)[edge] >= 233).any())
                back = "back/" + name
                packed = self.model.regions[back]
                self.assertEqual((packed.page, packed.box()), (self.file.stem + "_back.png", region.box()))
                np.testing.assert_equal(np.asarray(packed.image), np.asarray(im.crop(region.box())))
            self.assertEqual(self.model.skin[slot][back], dict(self.source.skin[slot][name], path=back))
            for suffix in self.recipe["action_map"]:
                keys = self.model.data["animations"]["2_" + suffix]["slots"][slot]["attachment"]
                self.assertIn(back, [key.get("name") for key in keys])
                self.assertNotIn(name, [key.get("name") for key in keys])

    def test_empty_replacements_preserve_single_page(self):
        recipe = self.out / "structural.json"
        recipe.write_text(json.dumps(dict(self.recipe, replace_slots={})))
        file = compile_spine(SOURCE, recipe, self.out / "single", "pet5512")
        model = Skeleton(file)
        self.assertEqual(model.data["skins"], self.source.data["skins"])
        self.assertEqual({r.page for r in model.regions.values()}, {"pet5512.png"})

    def test_plan_a_single_page_face_and_animated_order(self):
        recipe = json.loads(PLAN_A.read_bytes())
        self.assertEqual((recipe["replace_slots"], recipe["hide_slots"]), ({}, []))
        file = compile_spine(SOURCE, PLAN_A, self.out / "plan-a", "pet5512")
        model = Skeleton(file)
        self.assertEqual({r.page for r in model.regions.values()}, {"pet5512.png"})
        self.assertEqual(file.with_suffix(".png").read_bytes(), self.source.file.with_suffix(".png").read_bytes())
        for key in ("bones", "slots", "skins"):
            self.assertEqual(model.data[key], self.source.data[key])
        self.assertEqual(recipe["action_map"], self.recipe["action_map"])
        for suffix, original in recipe["action_map"].items():
            src = self.source.data["animations"][original]
            self.assertEqual(model.data["animations"]["1_" + suffix], src)
            anim = model.data["animations"]["2_" + suffix]
            self.assertEqual(anim.get("slots"), src.get("slots"))
            self.assertEqual(anim.get("deform"), src.get("deform"))
            self.assertEqual(anim["bones"]["root"]["scale"][0]["x"], -1)
            keys = anim["drawOrder"]
            src_times = [k.get("time", 0) for k in src.get("drawOrder", [])]
            self.assertEqual([k["time"] for k in keys], sorted(set([0, *src_times])))
            for key in keys:
                order = decode_order(model.order, key["offsets"])
                # The orb, train, sleeve, ribbon and glow sit behind the bodice,
                # face base and eyes, even after an authored hit/reset key.
                for slot in ("nsk_19", "nsk_115", "nsk_109", "nsk_32", "texiao/jn1/hq/hq1"):
                    self.assertLess(order.index(slot), min(order.index(s) for s in ("nsk_112", "nsk_91", "nsk_30")))
                self.assertLess(order.index("nsk_91"), order.index("nsk_30"))

    def test_plan_a_per_side_root_transform(self):
        # Compare sampled world matrices, including child bones, after a mirror.
        recipe = json.loads(PLAN_A.read_bytes())
        plan = self.out / "tuned.json"
        recipe["side_transform"] = {"2": {"scale": 1.25, "tx": 8, "ty": -3}}
        plan.write_text(json.dumps(recipe))
        model = Skeleton(compile_spine(SOURCE, plan, self.out / "tuned", "pet5547"))
        self.assertEqual(model.data["bones"], self.source.data["bones"])
        affine = np.array([[-1.25, 0, 8], [0, 1.25, -3], [0, 0, 1]])
        for suffix in ("1", "2", "4", "11"):
            src = self.source.data["animations"][recipe["action_map"][suffix]]
            self.assertEqual(model.data["animations"]["1_" + suffix], src)
            side = model.data["animations"]["2_" + suffix]
            for time in (0, 0.10, 0.50):
                original = self.source.world(src["bones"], time)
                actual = model.world(side["bones"], time)
                np.testing.assert_allclose(actual, affine @ np.array(original), atol=1e-5)

    def test_real_hit_and_reset_frames(self):
        setup = self.model.order
        layers = self.recipe["layers"]
        rank = self.recipe["back_draw_order"]
        anims = self.model.data["animations"]
        for source_name, alias, time in [("2", "2_2", 0.0333), ("4", "2_11", 6.3)]:
            keys = anims[alias]["drawOrder"]
            self.assertEqual([k["time"] for k in keys], [0, time])
            src_key = self.source.data["animations"][source_name]["drawOrder"][0]
            for back_key, source_offsets in zip(keys, [[], src_key.get("offsets", [])]):
                source = decode_order(setup, source_offsets)
                back = decode_order(setup, back_key["offsets"])
                expected_body = [
                    s for layer in rank for s in source if s in layers[layer]
                ]
                self.assertEqual(
                    [s for s in back if s not in layers["fx"]], expected_body
                )
                for s in layers["fx"]:
                    self.assertEqual(back.index(s), source.index(s))
            self.assertEqual(
                keys[0]["offsets"] == keys[1]["offsets"], source_name == "4"
            )
        self.assertEqual(
            len(self.source.data["animations"]["2"]["drawOrder"][0]["offsets"]), 17
        )

    def test_real_second_page_repaint(self):
        # Exercise mesh cloning, relative recipe paths and source attachment swaps.
        slot = next(
            s
            for s in self.recipe["candidate_replace_slots"]
            if s not in self.recipe["hide_slots"] and self.is_weighted(s)
        )
        old = self.source.slots[slot]["attachment"]
        sprite = self.source.regions[old].original()
        # Keep coverage, change colour to prove page selection during rendering.
        sprite.paste((255, 0, 255), [0, 0, *sprite.size])
        sprite.putalpha(self.source.regions[old].original().getchannel("A"))
        sprite.save(self.out / "paint.png")
        cfg = dict(self.recipe, replace_slots={slot: "paint.png"})
        recipe = self.out / "repaint.json"
        recipe.write_text(json.dumps(cfg))
        file = compile_spine(SOURCE, recipe, self.out / "two", "pet5512")
        model = Skeleton(file)
        self.assertIn(
            "\n\npet5512_back.png\nsize:", file.with_suffix(".atlas").read_text()
        )
        self.assertEqual(model.data["bones"], self.source.data["bones"])
        self.assertLess(file.stat().st_size, 8 * 1024 * 1024)
        new = "back/" + old
        self.assertEqual(
            model.skin[slot][new], dict(self.source.skin[slot][old], path=new)
        )
        np.testing.assert_equal(
            np.asarray(sprite), np.asarray(model.regions[new].original())
        )

        def get_layer(m, view):
            return next(p for s, xy, p, b in m.layers(view + "_1", 0) if s == slot)

        for view in ("1", "2"):
            self.assertEqual(
                np.array_equal(get_layer(model, view), get_layer(self.model, view)),
                view == "1",
            )
        keys = model.data["animations"]["2_4"]["slots"][slot]["attachment"]
        self.assertEqual(
            [(k["time"], k["name"]) for k in keys],
            [(0, new), (0.0667, None), (0.3667, new)],
        )
        # Reject a wrong-size replacement before emitting any compiled assets.
        sprite.resize((1, 1)).save(self.out / "paint.png")
        with self.assertRaisesRegex(ValueError, "untrimmed"):
            compile_spine(SOURCE, recipe, self.out / "invalid", "pet5512")
        self.assertFalse((self.out / "invalid").exists())

    def is_weighted(self, slot):
        mesh = self.source.skin[slot][self.source.slots[slot]["attachment"]]
        return len(mesh["vertices"]) != len(mesh["uvs"])


if __name__ == "__main__":
    unittest.main(verbosity=2)
