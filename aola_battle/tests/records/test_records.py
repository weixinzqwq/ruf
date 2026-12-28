import json
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest

from verification.records import History, before_actions, double_edge, excerpt, load, parse, resistance


def fixture(alias):
    path = Path(__file__).parents[1] / "fixtures/real" / (alias + ".json")
    return {e["source_line"]: e for e in json.loads(path.read_text(encoding="utf8"))}


def packet(cmd, **param):
    return json.dumps(dict(cmd=cmd, direction="recv", param=param))


class TestRecords(unittest.TestCase):
    def test_a(self):
        a = fixture("A")
        self.assertEqual(a[26]["skill_id"], 410021)
        first, second = a[26]["segments"]
        self.assertNotEqual(first["entity"], second["entity"])
        self.assertEqual(first["hpType"], [0, 2, 1, 0])
        self.assertEqual(first["hpIncList"], [-16910, -7165, -38033, -26176])
        self.assertEqual(sum(first["hpIncList"]), -88284)
        self.assertEqual(first["hpInc"], -88284)
        self.assertEqual(second["hpIncList"], [14621])
        self.assertEqual([a[n]["kind"] for n in (34, 35, 36)], ["ack", "sent", "sent"])
        self.assertIsNone(a[34]["skill_id"])
        self.assertEqual(a[40]["skill_id"], 370141)

    def test_h07_and_c(self):
        events = fixture("BC")
        h, history = History(), {}
        for line, e in events.items():
            h.apply(e)
            history[line] = {entity: {k: v for k, (v, _) in h.snapshot(entity).items()} for entity in "BC"}
        self.assertEqual([events[n]["cmd"] for n in (43, 44, 45)], ["2411", "2417", "2411"])
        self.assertEqual([events[n]["skill_id"] for n in (43, 45)], [330082, 330083])
        for n, species, hp, limit, first, pp, pos in (
            (38, 5672, 79719, 79719, 330078, "4/4", 2), (40, 5672, 79719, 79719, 330078, "4/4", 2),
            (43, 5673, 156402, 163238, 330083, "6/6", 3), (44, 5673, 156402, 163238, 330083, "6/6", 3),
            (45, 5673, 163238, 163238, 330083, "5/6", 3)):
            b = history[n]["B"]
            self.assertEqual((b["r"], b["c0"], b["s0"]), (species, hp, limit))
            self.assertEqual((b["skills"][pos], b["pp:330076"]), (330076, "2/2"))
            self.assertEqual((b["skills"][0], b[f"pp:{first}"]), (first, pp))
        self.assertNotIn("pp:330078", history[43]["B"])
        for n in (47, 48):
            self.assertEqual(history[n]["C"], dict(c0=72303, s0=72303, r=5512))
        target = events[48]["segments"][0]
        self.assertEqual(target["entity"], "C")
        self.assertEqual(sum(target["hpIncList"]), -4793)

    def test_v08(self):
        events = fixture("R11")
        h, seen = History(), {}
        for line, e in events.items():
            h.apply(e)
            seen[line] = {key: h.snapshot(key) for key in "XWLY"}
        self.assertEqual([events[n]["bench_count"] for n in (31, 38, 46, 54)], [8, 8, 10, 10])
        self.assertEqual([events[n]["bench_sizes"] for n in (31, 38, 46, 54)],
                         [[4, 4], [4, 4], [5, 5], [5, 5]])
        for who, values in (("L", [72910, 64810, 56710, 48610]), ("Y", [61629, 54783, 47937, 41091])):
            self.assertEqual([seen[n][who]["c0"][0] for n in (31, 38, 46, 54)], values)
        self.assertEqual(seen[38]["X"]["c0"], (0, 29))
        self.assertIn("skfzzt", seen[29]["X"]["st"][0])
        for n, hp, line in ((48, 80776, 46), (55, 72700, 54)):
            x = seen[n]["X"]
            self.assertEqual(x["c0"], (hp, line))
            self.assertEqual(x["s0"], (80776, line))
            self.assertEqual(x["bal"], ("1#2#2#2#2#2#0#1", 29))
            self.assertEqual(x["pp:390111"], ("5/6", 29))
            self.assertNotIn("skfzzt", x["st"][0])
            self.assertEqual(x["st"][1], line)
        self.assertEqual(seen[60]["X"]["c0"], (69750, 60))
        self.assertEqual(events[60]["segments"][0]["hpIncList"], [-1454, -1496])
        self.assertEqual(seen[60]["W"]["c0"], (59273, 60))
        self.assertEqual(seen[70]["W"]["c0"], (52689, 69))
        self.assertEqual(seen[70]["W"]["s0"], (65857, 69))
        self.assertEqual(events[57]["kind"], "ack")
        self.assertEqual(events[58]["kind"], "sent")

    def test_incremental_identity_order_gaps_and_prefix(self):
        def view(uid, **fields):
            return dict(pmmId=9, slotId=1, pmList=[dict(pmSView=dict(m=9, uqi=uid, **fields))])
        rows = [packet("2401", battleView=view(1, c0=12)),
                packet("2411", battleView=view(1, c0=10), id=7,
                       pmmList=[dict(battleView=view(2, c0=1), hpType="0,2", hpIncList="-2")]),
                packet("9999"), "{", packet("2404"), packet("2303")]
        data = parse(rows, "local")
        self.assertEqual(data["failures"], [4])
        one, two = data["battles"]
        self.assertEqual((one["start"], one["end"], two["end"]), (1, 5, None))
        self.assertEqual(one["gaps"], [4])
        self.assertEqual(one["events"][2]["kind"], "unknown")
        e = one["events"][1]
        self.assertTrue(e["missing_fields"])
        self.assertEqual(e["segments"][0]["hpType"], [0, 2])
        self.assertEqual(list(before_actions(one["events"])), [(2, {"p1": {"c0": (12, 1)}, "p2": {}})])
        h = History()
        h.apply(e)
        with self.assertRaises(ValueError):
            h.apply(one["events"][0])
        h.apply(two["events"][0])
        self.assertFalse(h.snapshot("p1"))
        with TemporaryDirectory() as tmp:
            log = Path(tmp) / "aola-recv-sample.jsonl"
            log.write_text("\n".join(rows))
            log.with_name("aola-audit-sample.jsonl").write_text('{"gaps":1}')
            self.assertIn("audit: interval unknown", load(log, "local")["battles"][1]["gaps"])
        e["source_line"] = 26
        e["local_only"]["nick"] = "private"
        sanitized = json.dumps(excerpt([e], "A"))
        for label in ("uqi", "pmmId", "local_only", "private", "nick"):
            self.assertNotIn(label, sanitized)

    def test_v09_v10(self):
        h = History()
        def apply(line, **updates):
            h.apply(dict(source_line=line, battle_id="a", observed_fields=[
                dict(entity=who, role="bench", fields=fields) for who, fields in updates.items()]))
        apply(1, x=dict(r=1, c0=4, st="a"), y=dict(r=1, c0=5))
        apply(2, y=dict(c0=6), x=dict(c0=0))
        prior = h.snapshot("x")
        apply(3, x=dict(st=""))
        self.assertEqual(prior["st"], ("a", 1))
        self.assertEqual(h.snapshot("x"), dict(r=(1, 1), c0=(0, 2), st=("", 3)))
        self.assertEqual(h.snapshot("y")["c0"], (6, 2))
        self.assertNotIn("energy", h.snapshot("x"))

    def test_example_sources(self):
        row = dict(cmd="54_22", direction="send", param=dict(handler="TP230818"))
        self.assertIsNone(resistance(row))
        row["param"]["ddr"] = 0
        self.assertEqual(resistance(row), 0)
        row["direction"] = "recv"
        self.assertIsNone(resistance(row))
        self.assertEqual(double_edge(dict(st="summonerBuffId_1:11", st2="Summoner_1")), 1)
