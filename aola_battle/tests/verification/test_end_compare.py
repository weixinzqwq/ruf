import json
from collections import Counter
from unittest import TestCase

from verification.end_compare import SAMPLE, compare, predict


class EndCompare(TestCase):
    def setUp(self):
        self.windows = json.loads(SAMPLE.read_text(encoding="utf8"))

    def test_checkpoint_counts_and_unresolved_cd(self):
        rows = [row for w in self.windows for row in compare(w)]
        self.assertEqual([(r["log"], r["lines"], r["field"]) for r in rows if r["status"] == "diff"],
                         [("211548", "40", "cd")])
        self.assertEqual(Counter(r["field"] for r in rows if r["status"] != "match"),
                         {"shield": 24, "shield_max": 24, "cd": 1})
        hp = [r for r in rows if r["field"] == "c0"]
        self.assertEqual(Counter((r["role"], r["group"]) for r in hp),
                         {("active", "engine"): 24, ("bench", "engine"): 37, ("bench", "roster"): 9})
        self.assertEqual(sum(r["field"] == "track" for r in rows), 9)
        self.assertEqual([r["expected"] for r in rows if r["field"] == "next_energy"],
                         [2, 4, 6, 3, 4, 6, 6, 6, 6, 4, 5, 5])
        self.assertEqual([r["expected"][1] for r in rows if r["field"] == "mtsk"],
                         [20880, 37801, 39592, 39592, 39592])

    def test_prediction_needs_no_result_or_packet_order(self):
        for w in self.windows:
            expected = predict(w, (1, 0))
            for u in w["units"]:
                for key in ("after", "after_role", "after_sources", "role"):
                    del u[key]
            w["units"].reverse()
            del w["next_energy"], w["packets"]
            self.assertEqual(predict(w, (1, 0)), expected)

    def test_tampering_and_missing_are_distinct(self):
        w = self.windows[4]
        du = next(u for u in w["units"] if u["before"]["r"] == 5225)
        du["after"]["c0"] += 7
        du["after"]["buffs"]["cbf_1557"][1] += 1
        du["after"]["bal"][0] -= 1
        du["after"]["mtsk"][1] -= 1
        del du["after"]["pp"]
        w["next_energy"]["value"] += 1
        rows = compare(w)
        self.assertEqual({r["field"] for r in rows if r["status"] == "diff"},
                         {"c0", "track", "transfer", "mtsk", "next_energy"})
        self.assertEqual(next(r["status"] for r in rows if r["field"] == "pp"
                              and r["entity"] == du["entity"]), "missing")

    def test_adjacent_reports_once_and_segment_order(self):
        w = self.windows[6]
        units, detail = predict(w, (0, 1))
        self.assertEqual(detail["p1"], [-4600])
        self.assertEqual((units["p6"].hp, units["p7"].hp), (75435, 80776))
        segment = next(s for s in w["packets"][1]["segments"] if s["entity"] == "p1")
        segment["hpIncList"] = [-4500, -100]
        self.assertEqual([r["field"] for r in compare(w) if r["status"] == "diff"], ["hpIncList"])

    def test_stale_energy_does_not_confirm_recovery(self):
        window = self.windows[0]
        next(u for u in window["units"] if u["entity"] == "p1")["gqsn_before_decision"] = True
        self.assertEqual(next(r["status"] for r in compare(window) if r["field"] == "next_energy"),
                         "missing")
