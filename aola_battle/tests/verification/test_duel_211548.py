import json
from unittest import TestCase

from verification.duel_211548 import SAMPLE, compare, diagnostics


class LiveDuel(TestCase):
    def setUp(self):
        self.data = json.loads(SAMPLE.read_text(encoding="utf-8"))

    def test_original_baseline_discrepancies(self):
        rows = compare(self.data)
        self.assertEqual(len(rows), 20)
        self.assertEqual([r["line"] for r in rows if r["inside"]], [20, 24, 25, 25, 39, 45])
        self.assertFalse(any(r["nearest_delta"] == 0 for r in rows))
        self.assertEqual(sum(r["observed"] for r in rows if r["skill"] == 330084), 110262)
        self.assertEqual(rows[1]["nearest_delta"], 966)
        self.assertTrue(all(r["low"] > r["observed"] for r in rows[-12:]))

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
        self.assertEqual(d["inside_by_stat"], {30092: 10, 30093: 10})
        self.assertEqual([r["whole_cap"] for r in d["echo"]], [22500, 22500])
        self.assertEqual([r["last_only"] for r in d["echo"]], [7343, 5325])
        self.assertEqual([d["first_if_full"], d["second"]], [7343, 5325])
        self.assertEqual(d["lethal_overflow"], 14556)
        self.assertEqual(d["replacement_loss"], 14556)

    def test_bad_target_ledger_is_rejected(self):
        self.data["casts"][0]["target"][5] -= 1
        with self.assertRaisesRegex(ValueError, "target balance"):
            compare(self.data)
