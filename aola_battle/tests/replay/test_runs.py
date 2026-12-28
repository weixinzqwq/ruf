import json
import random
from fractions import Fraction
from unittest import TestCase

from aola_battle import Battle, Command, Rules, Skill, Unit, demo, ResolutionError
from aola_battle.content import example_teams
from aola_battle.formula import UnresolvedRule
from aola_battle.replay import record, replay, snapshot


class ReplayTests(TestCase):
    def test_100_seeds_same_state_draws_and_result(self):
        for seed in range(100):
            selector = random.Random(seed)
            match = demo(seed, max_rounds=18)
            compact = Battle(example_teams(), Rules(max_rounds=18, compact=True, rolls=(217,236,255)), seed)
            while match.request:
                self.assertEqual(compact.request, match.request)
                picks = {s:selector.choice(match.legal(s)) for s in match.request.sides}
                for game in (compact, match):
                    game.step(picks, game.request.id)
                self.assertEqual(compact.teams,match.teams)
                self.assertEqual(compact.active,match.active)
                self.assertEqual(compact.items,match.items)
                self.assertEqual(compact.random.getstate(),match.random.getstate())
                self.assertEqual(compact.draws,match.draws)
            self.assertEqual(snapshot(compact),snapshot(match))
            if seed < 3:
                replay(record(match))
                replay(record(compact))

    def test_tamper_and_ledger(self):
        b = demo(23)
        b.step({0:Command("skill"),1:Command("skill")},1)
        data = record(b)
        data["events"][1]["uid"] = "different"
        with self.assertRaisesRegex(ValueError,"event 2"):
            replay(data)
        b.current(0).hp -= 1
        with self.assertRaisesRegex(AssertionError,"unaccounted"):
            b.audit()

    def test_shared_template_and_fraction_round_trip(self):
        s = Skill(1,"s",3,3,power=10,multipliers={"resistance":Fraction(1,3)})
        b = Battle([[Unit(i,i,100,100,80,[s])] for i in "ab"],Rules())
        b.step({0:Command("skill"),1:Command("skip")},1)
        self.assertEqual([u[0].skills[0].pp for u in b.teams],[2,3])
        self.assertEqual(s.pp,3)
        replay(json.loads(json.dumps(record(b))))

    def test_fault_does_not_turn_into_result(self):
        b = Battle([[Unit("a","a",10,10,1,[Skill(1,"s",3,1,damage=3,lifesteal_pct=50)])],
                    [Unit("b","b",10,10,2,[])]],Rules())
        with self.assertRaises(UnresolvedRule):
            b.step({0:Command("skill"),1:Command("skip")},1)
        self.assertIsNone(b.result)
        with self.assertRaises(ResolutionError):
            b.run_until_pause()

    def test_extra_loop_budget_and_invalid_types(self):
        b = Battle([[Unit("a","a",10,10,1,[Skill(1,"s",3,None,extra=True)])],
                    [Unit("b","b",10,10,2,[])]],Rules(chain_limit=2))
        with self.assertRaises(ValueError):
            b.step({0:Command("skill",0.0),1:Command("skip")},1)
        self.assertEqual(b.history,[])
        b.step({0:Command("skill"),1:Command("skip")},1)
        b.step({0:Command("skill")},2)
        with self.assertRaises(ResolutionError):
            b.step({0:Command("skill")},3)

    def test_s09_truncate_only_completed_rounds(self):
        for count in (1,2):
            b = demo(max_rounds=count)
            for n in range(count):
                b.step({0:Command("skip"),1:Command("skip")},b.request.id)
            self.assertEqual((b.result,b.truncated,b.completed),((0,0),True,count))
            replay(record(b))
            with self.assertRaises(ValueError):
                b.step({},3)
