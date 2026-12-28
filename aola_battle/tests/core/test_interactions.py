"""Scenarios that require more than one release or a decision in the same turn."""
from unittest import TestCase

from aola_battle import Battle, Command, Effect, Rules, Skill, Unit
from aola_battle.domain import GRADES
from aola_battle.replay import record, replay


def unit(uid, *skills, speed=900, **kwargs):
    return Unit(uid, uid, 1000, 1000, speed, list(skills), **kwargs)


def play(a, b, seed=0, *, both=False):
    game = Battle([[a], [b]], Rules(), seed)
    game.step({0: Command("skill"), 1: Command("skill" if both else "skip")}, 1)
    replay(record(game))
    return game


def entries(b, kind):
    return [e for e in b.events if e["kind"] == kind]


class Interactions(TestCase):
    def test_l01_l05_grade_bounds_and_all(self):
        for name in GRADES:
            for sign in (-1, 1):
                a = unit("a", Skill(1, "up", 1, 1, self_grade={name: 3*sign}),
                         Skill(2, "down", 1, 1, self_grade={name: -sign}), grades={name: 5*sign})
                b = play(a, unit("b"))
                self.assertEqual(b.current(0).grades[name], 6*sign)
                self.assertEqual(entries(b, "grade")[0]["actual"][name], sign)
                copy = b.clone()
                copy.step({0: Command("skill", 1), 1: Command("skip")}, 2)
                self.assertEqual(copy.current(0).grades, a.grades)
                replay(record(copy))
        a = unit("a", Skill(1, "up", 1, 1, self_grade={"all": 1}), grades={"attack": 6, "accuracy": 5})
        b = play(a, unit("b"))
        self.assertEqual(b.current(0).grades, {**dict.fromkeys(GRADES, 1), "attack": 6, "accuracy": 6})

    def test_l03_o03_m05_dynamic_reorder(self):
        for delta, expected in [(0, "counter"), (3, "combo")]:
            a = unit("a", Skill(1, "a", 10, 1, damage=1, combo=1, self_grade={"speed": delta}))
            t = unit("b", Skill(2, "b", 10, 1, damage=1), speed=1700, counter=0, counter_limit=1)
            game = play(a, t)
            actions = entries(game, "action")
            self.assertEqual(actions[1]["source"], expected)
            self.assertEqual([e["priority"] for e in actions[1:3]], [250, 250])
            self.assertEqual(actions[1]["speed"], 1800 if delta else 1700)
            self.assertEqual(game.current(0).skills[0].pp, 0)
            self.assertFalse([e for e in entries(game, "random") if e["purpose"] == "tie"])

    def test_l04_speed_tie(self):
        s = Skill(1, "hit", 10, 1, damage=1)
        for speed in (1000, 1001):
            first = set()
            for seed in range(8):
                game = play(unit("a", s, speed=speed, grades={"speed": -6}),
                            unit("b", s, speed=333), seed, both=True)
                actions = entries(game, "action")
                self.assertEqual([e["speed"] for e in actions], [333, 333])
                first.add(actions[0]["uid"])
            self.assertEqual(first, {"a", "b"})

    def test_l06_temporary_grade(self):
        a = unit("a", Skill(1, "temp", 10, 1, power=30, target_attack_grade=6),
                 Skill(2, "normal", 10, 1, power=30), grades={"attack": -2})
        game = play(a, unit("b"))
        game.step({0: Command("skill", 1), 1: Command("skip")}, 2)
        trace = [e["trace"] for e in entries(game, "formula")]
        self.assertEqual([e["used_attack_grade"] for e in trace], [6, -2])
        self.assertEqual(game.current(0).grades["attack"], -2)
        self.assertFalse(entries(game, "grade"))
        replay(record(game))

    def test_b16_independent_equipment_retention(self):
        a = unit("a", effects={"a": Effect("a", 999, retain=True), "b": Effect("b", 999)})
        game = Battle([[a, unit("c")], [unit("b")]], Rules())
        game.step({0: Command("switch", 1), 1: Command("skip")}, 1)
        self.assertEqual(game.teams[0][0].effects, {"a": Effect("a", 999, retain=True)})
        replay(record(game))

    def test_d03_late_heal_does_not_spend_revive(self):
        game = play(unit("a", Skill(1, "a", 3, 1, damage=1000, hits=2)),
                    unit("b", revive=1, heal_on_hits={2: 5}))
        self.assertEqual((game.current(1).hp, game.current(1).revive), (5, 1))
        self.assertEqual(game.request.kind, "normal")
        self.assertFalse(entries(game, "faint") + entries(game, "revive"))

    def test_m01_m02_m04_one_counter_per_release(self):
        for accuracy, hits in [(0, 0), (100, 3)]:
            game = play(unit("a", Skill(1, "a", 10, 2, hits=3, power=5, accuracy=accuracy,
                                       hit_grade={"defense": -1}, combo=1)),
                        unit("b", Skill(2, "b", 1, 2, damage=1), speed=800, counter=0))
            self.assertEqual(len(entries(game, "formula")), 2*hits)
            self.assertEqual(len([e for e in entries(game, "accuracy") if e["uid"] == "a"]),
                             2*max(1, hits))
            self.assertEqual(len([e for e in entries(game, "action") if e["source"] == "counter"]),
                             2 if hits else 0)
            self.assertEqual(game.current(0).skills[0].pp, 1)
            self.assertEqual(game.current(1).grades["defense"], -2*hits)
            self.assertEqual([e["trace"]["inputs"]["defense_grade"] for e in entries(game, "formula")],
                             [-i for i in range(2*hits)])
