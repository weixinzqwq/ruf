import json
from pathlib import Path
from unittest import TestCase

from rl.observation import PublicEvent, excludes_switch, infer_cd, read_unit
from verification.records import History


class PacketViews(TestCase):
    def test_v08_real_r11(self):
        events = json.loads((Path(__file__).parents[2] / "fixtures/real/R11.json").read_text(encoding="utf-8"))
        h = History()
        snapshots = {}
        for event in events:
            h.apply(event)
            if event["source_line"] in (48, 55, 60, 70):
                line = event["source_line"]
                snapshots[line] = read_unit(h, "W" if line == 70 else "X", 6)
        for line, hp, source in ((48, 80776, 46), (55, 72700, 54)):
            unit = snapshots[line]
            self.assertEqual((unit.hp, unit.max_hp), (hp, 80776))
            self.assertNotIn("skfzzt", unit.st)
            self.assertEqual(dict(unit.unplaced_pp)[390111], "5/6")
            self.assertEqual(unit.bal, "1#2#2#2#2#2#0#1")
            origins = dict(unit.sources)
            self.assertEqual([origins[k] for k in ("c0", "st", "pp:390111", "bal")],
                             [source, source, 29, 29])
        self.assertEqual(snapshots[60].hp, 69750)
        self.assertEqual((snapshots[70].hp, snapshots[70].max_hp), (52689, 65857))

    def test_v09_reordered_omitted_zero_cleared_unknown(self):
        h = History()
        for line, batch in enumerate((
            [("one", {"r": 1, "c0": 10, "st": "buff"}), ("two", {"r": 1, "c0": 20})],
            [("two", {"c0": 5}), ("one", {"c0": 0})],
            [("one", {"st": ""})],
        ), 1):
            h.apply({"battle_id": "x", "source_line": line,
                     "observed_fields": [{"entity": u, "fields": f} for u, f in batch]})
        one, two = (read_unit(h, uid, 2) for uid in ("one", "two"))
        self.assertEqual((one.hp, one.st, two.hp, two.st), (0, "", 5, None))
        self.assertEqual(dict(one.sources), {"c0": 2, "st": 3})
        self.assertIsNone(one.energy)

    def test_v05_v07_public_inferences(self):
        self.assertEqual([infer_cd(2, (False,), bench_cd=x) for x in (False, True)], [2, 1])
        self.assertIsNone(infer_cd(2, None, bench_cd=True))
        events = (PublicEvent(3, "use", (0, 0), 300),)
        for p, known, expected in [(31, True, True), (30, True, False),
                                   (1, True, False), (31, False, False)]:
            self.assertEqual(excludes_switch(events, 3, p, 30, order_certain=known), expected)
        other = events + (PublicEvent(3, "switch", (1, 1)),)
        self.assertFalse(excludes_switch(other, 3, 31, 30, order_certain=True))
