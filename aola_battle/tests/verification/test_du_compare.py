"""Check real observations, including divergences and unsupported releases."""
from copy import deepcopy
import json
from unittest import TestCase

from verification.du_compare import FIXTURE, attacks, compare, opening


class DuComparisonTests(TestCase):
    @classmethod
    def setUpClass(cls):
        cls.samples = json.loads(FIXTURE.read_text("utf8"))
        cls.results = compare(cls.samples)

    def test_2401_configuration_separate_from_derived_effects(self):
        opens = self.results["open"]
        self.assertEqual(set(opens), {"175537", "175641", "175659"})
        for r in opens.values():
            self.assertTrue(r["config"])
            self.assertEqual(r["expected"], r["observed"])
            self.assertEqual(r["expected"]["mtsk"], [1, 3959, 39592])
        sample = deepcopy(self.samples["open"]["175659"])
        sample["entry"]["mtsk"][1] += 1
        self.assertEqual(opening(sample)["expected"], opens["175659"]["expected"])

    def test_390111_defense_and_2423_burn(self):
        incoming = self.results["incoming"]
        self.assertEqual([(r["fixed_delta"], r["nearest_delta"]) for r in incoming],
                         [(-1, -10), (-1, 566), (-1, 323)])
        ends = self.results["end"]
        self.assertEqual(len(ends), 15)
        self.assertTrue(all(r["status"] == "match" for r in ends))
        self.assertEqual([r["expected"][1] for r in ends if r["field"] == "mtsk"],
                         [20880, 37801, 39592, 39592, 39592])

    def test_only_same_instance_2417_switches_are_compared(self):
        changes = self.results["changes"]
        entries = [r for r in changes if r.get("entry")]
        self.assertEqual(len(entries), 5)
        self.assertTrue(all(r["reserve"] and r["grades"] and r["energy"] and r["skills"] for r in entries))
        forms = [r for r in changes if not r.get("entry")]
        self.assertEqual([r["form"] for r in forms].count(5226), 10)
        self.assertEqual([r["form"] for r in forms].count(5225), 8)
        self.assertFalse(any(r["diffs"] for r in forms))
        self.assertNotIn(5755, [r["form"] for r in changes])

    def test_attack_ledger_includes_unresolved_data(self):
        all_rows = self.results["attacks"]
        self.assertEqual(len(all_rows), 34)
        self.assertEqual([r["line"] for r in all_rows if r.get("unsupported")], [30213, 30218, 30223])
        rows = [r for r in all_rows if not r.get("unsupported")]
        self.assertEqual(sum(r["in_range"] for r in rows), 6)
        self.assertFalse(any(r["nearest_delta"] == 0 for r in rows))
        self.assertTrue(all(r["pp_delta"] == r["energy_delta"] == r["hp_delta"] == 0 for r in rows))
        self.assertEqual([(r["line"], r["reserve_delta"]) for r in rows if r["reserve_delta"]],
                         [(23047, -7500)])
        self.assertEqual([r["reserve"] for r in rows if r["skill"] == 500002], [4435, -5565, -15565])
        for r in rows:
            self.assertEqual(r["drain_delta"], -14 if r["log"] == "L3b" else 0)
            self.assertEqual(r["heal_delta"], r["drain_delta"])
        self.assertEqual(sum(r["extras_match"] for r in rows), 23)
        swing, = [r for r in rows if r["skill"] == 490017]
        self.assertEqual(len({tuple(b) for b in swing["bounds"]}), 2)
        self.assertTrue(swing["buff_match"])

    def test_post_release_does_not_drive_the_prediction(self):
        block = deepcopy(self.samples["legacy"]["L3"])
        before = next(attacks("L3", block))
        event = next(e for e in block["events"] if e.get("target"))
        event["damage"][0] -= 25000
        event["after"]["mtsk"][1] += 1
        changed = next(attacks("L3", block))
        self.assertEqual(before["bounds"], changed["bounds"])
        self.assertEqual(changed["reserve_delta"], -1)
        event["target"]["line"] = event["after"]["line"]
        with self.assertRaises(ValueError):
            next(attacks("L3", block))
