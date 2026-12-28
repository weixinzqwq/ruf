from unittest import TestCase

from aola_battle import Battle, Command, Effect, Rules, Skill, Unit
from aola_battle.content.catalog import holy_sacrifice
from aola_battle.replay import record, replay


def start(effects=None, ally_effects=None, *, speed=100, foe_priority=1):
    form = Unit("new", "new", 1, 1, speed, [Skill(330083, "new", 2, 6, damage=1),
                                           Skill(7, "other", 1, 4, heal=1)], form=5673)
    lead = Unit("lead", "lead", 60, 100, 200, [holy_sacrifice(300, 1)],
                transformation=form, effects=effects or {}, form=5672)
    reserve = Unit("reserve", "reserve", 80, 100, 10, [], effects=ally_effects or {})
    foe = Unit("foe", "foe", 100, 100, 90, [Skill(8, "test", foe_priority, 4, damage=1)])
    b = Battle([[lead, reserve], [foe]], Rules())
    b.step({0: Command("skill"), 1: Command("skill")}, 1)
    return b


class FormTests(TestCase):
    def test_h05_h06_decision_and_live_speed(self):
        for speed, priority, first in [(80, 249, "lead"), (110, 251, "foe"),
                                       (80, 250, "foe"), (110, 250, "lead")]:
            b = start(speed=speed, foe_priority=priority)
            self.assertEqual((b.round, b.request.kind, b.request.sides), (1, "extra", (0,)))
            for choice in (0, 1):
                g = b.clone()
                g.step({0: Command("skill", choice)}, 2)
                actions = [e for e in g.events if e["kind"] == "action"]
                self.assertEqual(len(actions), 3)
                self.assertEqual(actions[1]["uid"], first)
                self.assertEqual([e["priority"] for e in actions if e["source"] == "extra"], [250])
                self.assertEqual([s.pp for s in g.current(0).skills], [5, 4] if choice == 0 else [6, 3])
                replay(record(g))
            self.assertEqual([s.pp for s in b.current(0).skills], [6, 4])
            self.assertEqual(b.current(1).skills[0].pp, 4)

    def test_h17_h19_h21_refresh_is_not_inheritance(self):
        for own, other in [(2, 5), (5, 2)]:
            for kind in ("buff", "debuff", "control"):
                for remaining in (10, 11):
                    for reverse in (True, False):
                        effects = [Effect("x", own), Effect("own", remaining, kind)]
                        ally = [Effect("x", other), Effect("ally", remaining, kind)]
                        if reverse:
                            effects.reverse()
                            ally.reverse()
                        b = start({e.id: e for e in effects}, {e.id: e for e in ally})
                        expected = {"x": own}
                        if remaining == 10:
                            expected.update(ally=10, own=10)
                        self.assertEqual({k: e.turns for k, e in b.current(0).effects.items()}, expected)
                        replay(record(b))
