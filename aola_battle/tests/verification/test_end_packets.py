import json
from unittest import TestCase

from verification.end_packets import SAMPLE, windows
from verification.records import decode, parse


def battle(hp, partial=False):
    def view(slot, health):
        panel = dict(m=123456789+slot, uqi=987654321, r=5225, c0=health,
                     st="private_text,cbf_1176_999,mtsk_1_20_100", gqsn=2)
        return dict(battleView=dict(slotId=slot, pmList=[dict(pmSView=panel)]))

    rows = [
        ("2401", dict(pvp=True, pmmList=[view(0, 90), view(11, 80)])),
        ("2402", dict(desc="0-0-0-0-0-0-2-6")),
        ("2423", dict(pmmList=[view(11, 72)] if partial else [view(11, 72), view(0, hp)])),
        ("2423", dict(pmmList=[dict(view(11, 72), hpInc=-8, hpIncList="-8", hpType="2")])),
        ("2402", dict(desc="0-0-0-0-0-0-4-6")),
    ]
    lines = [json.dumps(dict(direction="recv", cmd=c, param=p)) for c, p in rows]
    return parse(lines, "case")["battles"][0]


class EndPackets(TestCase):
    def test_adjacent_packets_share_one_pre_state(self):
        row, = windows(battle(88), "case")
        self.assertEqual(row["lines"], [3, 4])
        self.assertEqual(row["next_energy"], dict(line=5, entity="p1", value=4, raw7=6))
        other, = windows(battle(12), "case")
        self.assertEqual([u["before"] for u in row["units"]], [u["before"] for u in other["units"]])
        by_id = {u["entity"]: u for u in row["units"]}
        self.assertEqual(by_id["p1"]["before"]["c0"], 90)
        self.assertTrue(by_id["p1"]["gqsn_before_decision"])
        self.assertEqual(by_id["p1"]["after"]["c0"], 88)
        self.assertEqual(by_id["p1"]["after_sources"]["c0"], 3)
        self.assertEqual(by_id["p2"]["after_sources"]["c0"], 4)
        self.assertEqual(by_id["p2"]["after"]["mtsk"], [1, 20, 100])
        self.assertNotRegex(json.dumps(row), "123456789|987654321|private_text|local_only|uqi")

    def test_missing_pair_or_audit_gap_is_rejected(self):
        with self.assertRaisesRegex(ValueError, "active pair"):
            list(windows(battle(88, partial=True), "case"))
        with self.assertRaisesRegex(ValueError, "gaps"):
            list(windows(dict(battle(88), gaps=[4]), "case"))

    def test_exile_needs_a_matching_cast_and_status(self):
        data = battle(88)
        events = data["events"]
        for e in events[2:]:
            e["source_line"] += 2
        aliases = {(123456789, 987654321): "p1"}
        for index, cmd in enumerate(("2411", "2413"), 3):
            pet = dict(m=123456789, uqi=987654321, c0=0, st="skfzzt")
            param = dict(id=390115, battleView=dict(slotId=0, pmList=[pet]))
            events.insert(index-1, decode(dict(direction="recv", cmd=cmd, param=param),
                                          index, data["id"], index, aliases))

        def subject():
            row, = windows(data, "case")
            return next(u for u in row["units"] if u["entity"] == "p1")

        self.assertEqual(subject()["exile"], dict(hp=90, line=1, roster=False, turns=3))
        events[2]["skill_id"] = 390111
        self.assertNotIn("exile", subject())
        events[2]["skill_id"] = 390115
        events[2]["observed_fields"][0]["fields"]["st"] = "skfzcs_1"
        self.assertNotIn("exile", subject())

    def test_live_samples_have_separate_input_and_result_sources(self):
        rows = json.loads(SAMPLE.read_text(encoding="utf8"))
        self.assertEqual((len(rows), sum(len(w["packets"]) for w in rows)), (12, 13))
        self.assertEqual([w["lines"] for w in rows if len(w["lines"]) > 1], [[46, 47]])
        self.assertEqual({u["entity"]: u["exile"] for w in rows for u in w["units"] if "exile" in u},
                         {"p7": dict(hp=80776, line=25, roster=False, turns=1),
                          "p6": dict(hp=70935, line=6, roster=True, turns=1)})
        roster = {}
        for w in rows:
            for u in w["units"]:
                for name, lines in (("sources", range(1, w["lines"][0])), ("after_sources", w["lines"])):
                    for src in u[name].values():
                        for line in src.values() if isinstance(src, dict) else [src]:
                            self.assertIn(line, lines)
                if u["before_is_roster"]:
                    self.assertEqual((w["log"], w["lines"]), ("175659", [31]))
                    roster[u["entity"]] = u["before"]
        self.assertEqual(len(roster), 8)
        self.assertEqual(roster["p2"]["hp_base"], 53222)
        self.assertTrue(roster["p2"]["life_key"])
        self.assertFalse(roster["p12"]["light_book"])
