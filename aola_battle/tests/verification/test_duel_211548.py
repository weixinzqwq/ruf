import json
from unittest import TestCase

from verification.duel_211548 import SAMPLE, compare, diagnostics


class LiveDuel(TestCase):
    def setUp(self):
        self.data = json.loads(SAMPLE.read_text(encoding="utf-8"))

    def test_confirmed_transformation_without_fitting_damage(self):
        rows = compare(self.data)
        self.assertEqual(len(rows), 20)
        self.assertEqual([(r["line"], r["segment"], r["nearest_delta"])
                          for r in rows if not r["inside"]],
                         [(23, 1, 966), (24, 1, 17), (46, 1, 460), (46, 3, 8)])
        self.assertFalse(any(r["nearest_delta"] == 0 for r in rows))
        self.assertEqual(sum(r["observed"] for r in rows if r["skill"] == 330084), 110262)
        self.assertTrue(all(r["trace"]["inputs"]["attack"] == 15045 for r in rows[-12:]))
        self.data["panels"]["5673"][0] = "15047"
        with self.assertRaisesRegex(ValueError, "unknown star base"):
            compare(self.data)

    def test_conditioning_is_explicit_and_does_not_fit_current_hit(self):
        rows = compare(self.data)
        frozen = compare(self.data, freeze=True)
        self.assertEqual([r["hp"] for r in rows[8:12]], [81313, 67052, 48904, 53080])
        self.assertEqual([r["hp"] for r in rows[12:]], [36391, 22414, 3064, 0, 0, 0, 0, 0])
        self.assertEqual([r["trace"] for r in rows if r["segment"] == 1],
                         [r["trace"] for r in frozen if r["segment"] == 1])
        self.data["casts"][0]["amounts"][1] -= 100
        self.data["casts"][0]["target"][5] -= 100
        self.assertEqual(rows[0]["trace"], compare(self.data)[0]["trace"])

    def test_sacrifice_and_secondary_hp_deltas(self):
        self.assertEqual(self.data["sacrifice"], [33747, 69707, 103454, 138071])
        d = diagnostics(self.data)
        self.assertEqual(d["entry_attack"], [30092, 30093])
        self.assertEqual(d["star_attack"], 30090)
        self.assertEqual(d["predicted"], [5416, 6018, 6920, 9327, 9327])
        self.assertEqual(d["observed"], [5416, 6018, 6921, 9328, 9328])
        self.assertEqual([r["whole_cap"] for r in d["echo"]], [22500, 22500])
        self.assertEqual([r["last_only"] for r in d["echo"]], [7343, 5325])
        self.assertEqual([d["first_if_full"], d["second"]], [7343, 5325])
        self.assertEqual(d["lethal_overflow"], 14556)
        self.assertEqual(d["replacement_loss"], 14556)

    def test_bad_target_ledger_is_rejected(self):
        self.data["casts"][0]["target"][5] -= 1
        with self.assertRaisesRegex(ValueError, "target balance"):
            compare(self.data)

    def test_hp_bonus_bounds_separate_the_burst_control(self):
        rows = compare(self.data)
        scaled = [r for r in rows if r["hp_bonus"] is not None]
        self.assertEqual([r["skill"] for r in scaled], [330077]*4 + [330083]*4)
        self.assertEqual(sum(r["inside"] for r in scaled), 5)
        self.assertTrue(all(r["inside"] and r["hp_bonus"] is None for r in rows[-8:]))
        self.assertTrue(all(r["trace"]["inputs"]["Y"] == "19/25" for r in rows[-8:]))
        self.assertEqual(scaled[4]["hp_bonus"]["hp_pct"], 87.535)
        self.assertEqual(scaled[4]["hp_bonus"]["upper_pct"], 76.526)
        self.assertEqual(scaled[1]["hp_bonus"]["upper_pct"], 100)
        self.assertGreater(scaled[1]["hp_bonus"]["lower_pct"] / scaled[1]["hp_bonus"]["hp_pct"],
                           scaled[4]["hp_bonus"]["upper_pct"] / scaled[4]["hp_bonus"]["hp_pct"])
        for r in scaled:
            bonus = r["hp_bonus"]
            self.assertEqual(bonus["lower_pct"] <= bonus["hp_pct"] < bonus["upper_pct"],
                             r["inside"])
