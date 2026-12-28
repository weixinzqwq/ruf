from copy import deepcopy
import json
from pathlib import Path
import unittest

from verification.differential import compare


def read(alias):
    return json.loads((Path(__file__).parents[1] / "fixtures/real" / (alias+".json")).read_text(encoding="utf8"))


class TestComparison(unittest.TestCase):
    def test_damage_and_prefix(self):
        a = read("A")
        p = deepcopy(a)
        p[0]["segments"][0]["hpIncList"][2] += 1
        p[-1]["segments"][0]["hpInc"] += 10
        r = compare(a, p)
        self.assertEqual(r["first"]["field"], "segments[0].hpIncList[2]")
        self.assertEqual(r["first"]["line"], 26)
        self.assertEqual(r["first"]["actual_prefix"], a[:1])
        self.assertEqual(r["counts"]["different"], 2)

    def test_missing_swap_replacement_and_identity(self):
        bc = read("BC")
        for line in (44, 47):
            pred = [e for e in bc if e["source_line"] != line]
            self.assertEqual(compare(bc, pred)["first"]["line"], line)
        p = deepcopy(bc)
        p[5], p[6] = p[6], p[5]
        self.assertEqual(compare(bc, p)["first"]["line"], 43)
        p = deepcopy(bc)
        p[-1]["targets"][0]["entity"] = "B"
        self.assertEqual(compare(bc, p)["first"]["line"], 48)
        self.assertTrue(compare(bc, bc)["counts"]["missing"])

    def test_injection_intervals_and_stop(self):
        a = read("A")
        p = deepcopy(a)
        p[0]["segments"][0]["hpInc"] = 123
        p[-1]["segments"][0]["hpInc"] = 1
        key = 26, "segments[0].hpInc"
        r = compare(a, p, injected={key}, stop=40)
        self.assertIsNone(r["first"])
        self.assertEqual(r["counts"]["injected"], 1)
        self.assertEqual(r["counts"]["excluded"], 1)
        self.assertEqual(compare(a, p, intervals={key: (-90000, -88000)})["counts"]["inside"], 1)
        self.assertEqual(compare(a, p, intervals={key: (1, 2)})["first"]["status"], "outside")
        self.assertIsNone(compare([], [])["field_match_rate"])
