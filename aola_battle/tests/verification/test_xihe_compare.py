"""Real sanitized 2411 samples and a separate simulated cross-check."""
import json
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest import TestCase

from aola_battle.__main__ import run
from aola_battle.content.bonuses import EXAMPLE_ACCOUNT
from aola_battle.content.xihe import EXILE, TRACK, practice, xihe
from aola_battle.core import Battle
from aola_battle.domain import Command, Effect, Rules, Skill, Unit
from aola_battle.replay import record, save
from verification.xihe_compare import FIXTURE, compare, compare_replay


class XiheComparisonTests(TestCase):
    def setUp(self):
        self.samples = json.loads(FIXTURE.read_text(encoding="utf-8"))

    def test_actual_conditioned_on_critical_and_hit(self):
        rows = [compare(s) for s in self.samples["observed"]]
        self.assertEqual([(s["line"], s["critical"], s["direct"]) for s in rows],
                         [(23, False, 9941), (25, True, 15033), (67, False, 11378)])
        self.assertEqual([s["model"] for s in rows],
                         [[9752, 10606, 11459], [15599, 16965, 18331], [11701, 12725, 13750]])
        self.assertEqual([s["in_range"] for s in rows], [True, False, False])
        self.assertEqual([s["nearest_delta"] for s in rows], [-10, 566, 323])
        self.assertFalse(any(s["on_grid"] for s in rows))
        self.assertEqual([s["actual_heal"] for s in rows], [0, 0, 11026])
        for s in rows:
            self.assertEqual(s["packet_order"], s["engine_order"])
            self.assertEqual((s["fixed_delta"], s["heal_delta"], s["actual_heal_delta"]),
                             (-1, 1, 0))

    def test_no_account_sensitivity(self):
        rows = [compare(s, {}) for s in self.samples["observed"]]
        self.assertEqual([s["model"] for s in rows],
                         [[8089, 8797, 9505], [12131, 13193, 14255], [9706, 10555, 11405]])
        self.assertEqual([s["nearest_delta"] for s in rows], [-436, -778, -18])
        self.assertEqual({(s["fixed_delta"], s["heal_delta"]) for s in rows}, {(-668, -1204)})

    def test_attack_only_sensitivity(self):
        flat = dict(guild_attack=317, trainer_attack=2000)
        rows = [compare(s, flat) for s in self.samples["observed"]]
        self.assertTrue(all(r["in_range"] and not r["on_grid"] for r in rows))
        self.assertEqual([s["nearest_delta"] for s in rows], [20, 28, -14])
        self.assertEqual([r["model"] for r in rows],
                         [[8859, 9634, 10410], [13285, 14449, 15612], [10629, 11560, 12491]])

    def test_confirmed_account_is_not_fitted_to_damage(self):
        row = self.samples["observed"][0]
        result = compare(row)
        self.assertEqual(result, compare(row, EXAMPLE_ACCOUNT))
        row["hpIncList"][1] -= 100
        row["hpInc"] -= 100
        row["target"]["after"] -= 100
        self.assertEqual(compare(row, EXAMPLE_ACCOUNT)["model"], result["model"])

    def test_single_unit_checkpoint_offers_fate_but_no_exile(self):
        b = Battle([[xihe()], [Unit("du", "渡", 76668, 76668, 1, [], sp_defense=5356)]], Rules())
        for phase in ("normal", "extra"):
            self.assertEqual(b.request.kind, phase)
            ids = [b.current(0).skills[c.index].id for c in b.legal(0) if c.kind == "skill"]
            self.assertNotIn(EXILE, ids)
            if phase == "normal":
                b.step({0: Command("skill"), 1: Command("skip")}, b.request.id)
        self.assertEqual(b.request.source, "fate")

    def test_reject_wrong_order_missing_profile_and_post_action(self):
        row = self.samples["observed"][0]
        with self.assertRaisesRegex(ValueError, "segments"):
            compare(dict(row, hpType=[0, 2]))
        with self.assertRaisesRegex(ValueError, "bonus profile"):
            compare(dict(row, target=dict(row["target"], double_edge=False)))
        with self.assertRaisesRegex(ValueError, "post-action"):
            compare(dict(row, actor=dict(row["actor"], panel_line=row["line"])))

    def test_mark_transfer_and_one_decrement_per_release(self):
        states = self.samples["track"]
        self.assertEqual([row[3] for row in states["R11"]], list(range(12, 4, -1)))
        self.assertEqual(states["BC"][:2], [[3, 4928, 999, 12], [16, 4370, 999, 12]])
        bc = {n: row for n, *row in states["BC"]}
        self.assertEqual(bc[40], [4370, 995, 8])
        self.assertEqual(bc[45], [4370, 995, 7])
        self.assertEqual(bc[47], [5512, 995, 7])
        self.assertEqual((bc[61], bc[63]), ([5512, 993, 3], [5512, 993, 2]))
        # Only the hit count and mark are observed inputs here. Synthetic one-point
        # hits isolate the trigger and transfer without inventing missing panels.
        releases = {row["line"]: row for row in self.samples["missing_panels"]}
        for prior, line, count in ((40, 45, 4), (61, 63, 8)):
            row = releases[line]
            self.assertEqual(sum(k in (0, 1) for k in row["hpType"]), count)
            form, turns, layers = bc[prior]
            self.assertEqual(row["target"], form)
            skill = Skill(row["skill"], "分段", 16, 1, damage=1, hits=count)
            mark = Effect(TRACK, turns, kind="mark", amount=layers)
            hp = 1 if line == 45 else 100
            foe = Unit("target", "目标", hp, 100, 1, [], form=form, effects={TRACK: mark})
            b = Battle([[Unit("actor", "攻击方", 100, 100, 2, [skill])],
                        [foe, Unit("sub", "替补", 100, 100, 1, [], form=5512)]], Rules())
            b.step({0: Command("skill"), 1: Command("skip")}, b.request.id)
            if line == 45:
                b.step({1: Command("switch", 1)}, b.request.id)
            changes = [(e["source"], e["layers"]) for e in b.events if e["kind"] == "track"]
            self.assertEqual([n for src, n in changes if src == "attack"], [bc[line][2]])
            if line == 45:
                self.assertIn(("entry", bc[47][2]), changes)

    def test_bc_never_substitutes_a_panel_or_opponent(self):
        rows = self.samples["missing_panels"]
        self.assertEqual(len(rows), 9)
        self.assertNotIn(5939, {s["target"] for s in rows})
        self.assertEqual(sum(k in (0, 1) for s in rows for k in s["hpType"]), 48)
        for s in rows:
            self.assertEqual(sum(s["hpIncList"]), s["hpInc"])
            self.assertEqual(len(s["hpIncList"]), len(s["hpType"]))

    def test_real_skills_simulated_both_ways_and_replay_tamper(self):
        data = record(run(practice(seed=7)))
        with TemporaryDirectory() as folder:
            path = Path(folder) / "pair.json"
            save(path, data)
            hits = compare_replay(path)
            self.assertEqual([s["skill"] for s in hits], [390111] + [330077] * 4 + [330083] * 4
                             + [390111, 390113] + [330083] * 4)
            self.assertEqual([s["direct"] for s in hits],
                             [12616, 7307, 9650, 7871, 8595, 12046, 15723, 16452, 14869,
                              4890, 6167, 6990, 7054, 7673, 7298])
            x = next(e["trace"]["inputs"] for e in data["events"]
                     if e["kind"] == "formula" and e["uid"] == "xihe")
            self.assertEqual((x["b"], x["c"], x["Z"]), (0, "23/20", "59/50"))
            self.assertTrue(all(s["delta"] == 0 for s in hits))
            next(e for e in data["events"] if e["kind"] == "hit")["direct"] += 1
            save(path, data)
            with self.assertRaisesRegex(ValueError, "divergence"):
                compare_replay(path)

    def test_seed_two_exercises_both_bursts(self):
        with TemporaryDirectory() as folder:
            path = Path(folder) / "pair.json"
            save(path, record(run(practice(seed=2))))
            hits = compare_replay(path)
            self.assertEqual(len(hits), 23)
            self.assertEqual([s["skill"] for s in hits if s["actor"] == "dragon"],
                             [330077] * 4 + [330083] * 8 + [330084] * 8)
            self.assertEqual([(s["round"], s["skill"], s["direct"]) for s in hits
                              if s["actor"] == "xihe"],
                             [(1, 390111, 11574), (2, 390111, 6148), (3, 390113, 8998)])
            self.assertTrue(all(s["delta"] == 0 for s in hits))
