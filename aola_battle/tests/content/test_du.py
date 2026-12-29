"""6v6 singles, Du's two pools and interleaving action sources."""
from fractions import Fraction
from unittest import TestCase

from aola_battle import Battle, Command, Rules, Skill, Unit
from aola_battle.__main__ import run
from aola_battle.content import du
from aola_battle.replay import record, replay


def target(uid="t", hp=500000, skills=()):
    return Unit(uid, uid, hp, hp, 100, list(skills), sp_defense=12000, light=True)


def battle(reserve=12000, opponents=None, profile="R11"):
    u = du.du(profile=profile)
    u.gear_state["mtsk"][1] = reserve
    return Battle([[u, target("ally")], opponents or [target()]], Rules(item_count=3))


def turn(b, us, them=Command("skip")):
    return b.step({0: us, 1: them}, b.request.id)


def submit(b, cmd):
    return b.step({b.request.sides[0]: cmd}, b.request.id)


CORE = Command("skill", 5)
ITEM = Command("item")


class DuForms(TestCase):
    def test_arm_requires_one_affordable_skill_and_still_needs_action(self):
        self.assertNotIn(CORE, battle(7499).legal(0))
        b = battle(7500)
        turn(b, CORE)
        self.assertEqual(b.request.sides, (0,))
        self.assertIn(ITEM, b.legal(0))
        for c in (CORE, Command("switch", 1), Command("skip")):
            self.assertNotIn(c, b.legal(0))
        submit(b, ITEM)
        self.assertEqual(b.request.source, "du_form")
        self.assertIn(Command("skill", 3), b.legal(0))
        submit(b, Command("skill", 1))
        self.assertEqual([e["remaining"] for e in b.events if e["kind"] == "du_cost"], [-2500])
        self.assertEqual(b.current(0).form, 5225)
        self.assertEqual(b.current(0).transformation.skills[1].pp, 6)
        self.assertEqual([e["priority"] for e in b.events if e["kind"] == "action"
                          and e["uid"] == "du"], [109, 15, 250])
        replay(record(b))

    def test_two_forms_keep_the_same_instance_and_restore_moves(self):
        b = battle(profile="L3")
        u = b.current(0)
        turn(b, CORE)
        submit(b, Command("skill", 2))
        self.assertIs(u, b.current(0))
        self.assertEqual((u.form, u.energy, u.entries), (5226, 2, 1))
        self.assertEqual(u.gear_state["mtsk"][1], 12000)
        self.assertIn("cbf_1394", u.effects)
        self.assertEqual(u.transformation.skills[2].pp, 5)
        self.assertGreaterEqual(u.grades["speed"], 4)
        grades = u.grades.copy()
        submit(b, ITEM)
        self.assertEqual((u.form, u.skills[2].pp, u.entries, u.energy), (5225, 5, 1, 4))
        self.assertTrue(all(u.grades[k] >= v for k, v in grades.items()))
        self.assertIn(CORE, b.legal(0))
        turn(b, Command("skill", 0))
        releases = [e for e in b.events if e["kind"] == "use" and e["skill"] == 490002]
        self.assertEqual([e["source"] for e in releases], ["normal", "shadow"])
        self.assertEqual(u.skills[0].pp, 5)
        self.assertNotIn("cbf_1394", u.effects)
        replay(record(b))

    def test_body_falls_cancels_old_action_and_never_spills_same_release(self):
        hit = Skill(10, "attack", 50, 2, damage=200000, hits=3)
        b = battle(opponents=[target(skills=[hit])])
        turn(b, CORE, Command("skill", 0))
        submit(b, Command("skill", 0))
        u = b.current(0)
        self.assertEqual((u.form, u.hp, u.max_hp), (5226, 12000, 39592))
        self.assertEqual(u.entries, 1)
        self.assertFalse(any(e["kind"] == "use" and e["uid"] == u.uid for e in b.events))
        self.assertEqual(len([e for e in b.events if e["kind"] == "du_survive"]), 1)
        turn(b, Command("skip"), Command("skill", 0))
        self.assertEqual(b.request.kind, "replace")
        self.assertEqual(b.fallen[0], ["du"])
        replay(record(b))

    def test_immortal_combo_waits_for_replacement_no_second_cost(self):
        b = battle(35000, [target(hp=100), target("second", 100), target("third")])
        turn(b, CORE)
        submit(b, ITEM)
        submit(b, Command("skill", 3))
        self.assertEqual(b.request.kind, "replace")
        self.assertEqual(b.current(0).form, 5226)
        submit(b, Command("switch", 1))
        self.assertEqual(b.request.source, "du_suit")
        submit(b, ITEM)
        self.assertEqual(b.request.kind, "replace")
        submit(b, Command("switch", 2))
        self.assertEqual(b.current(0).form, 5225)
        self.assertEqual([e["remaining"] for e in b.events if e["kind"] == "du_cost"], [5000])
        self.assertEqual([e["source"] for e in b.events if e["kind"] == "action" and e["uid"] == "du"],
                         ["life_core", "normal", "du_form", "du_suit", "combo", "combo"])
        self.assertEqual(sum(e["kind"] == "du_form" for e in b.events), 2)
        replay(record(b))

    def test_enemy_switch_priority_and_exile_exception(self):
        b = battle(opponents=[target(), target("second")])
        turn(b, Command("skill"), Command("switch", 1))
        self.assertEqual(b.request.source, "du_suit")
        submit(b, ITEM)
        self.assertEqual([e["priority"] for e in b.events if e["kind"] == "action"], [30, 300, 16])
        self.assertEqual(b.current(0).gear_state["du_suit_ready"], 5)
        replay(record(b))
        b = battle(opponents=[target(), target("second")])
        b.request = None
        b._leave(1, "exile")
        b._enter(1, 1, "replacement")
        self.assertFalse(b._extras)
        b.audit()

    def test_du_vs_xihe_round_trip(self):
        b = run(du.practice())
        self.assertTrue(any(e["kind"] == "du_cost" for e in b.events))
        self.assertEqual(replay(record(b)).events, b.events)

    def test_legacy_totes_apply_on_switch_and_once_per_attack(self):
        b = Battle([[target("ally"), du.du(profile="L3")], [target()]], Rules())
        turn(b, Command("switch", 1))
        self.assertEqual(b.current(0).energy, 5)
        turn(b, Command("skill"))
        trace = next(e["trace"] for e in b.events if e["kind"] == "formula")
        self.assertEqual(Fraction(trace["inputs"]["Y"]), Fraction(67, 100))
        replay(record(b))
        hit = Skill(10, "attack", 50, 2, damage=10000, hits=3)
        b = battle(opponents=[target(skills=[hit])], profile="L4")
        turn(b, Command("skip"), Command("skill"))
        self.assertEqual([e["actual"] for e in b.events if e["kind"] == "heal"
                          and e["source"] == "xdwct_60"], [4500])
        replay(record(b))

    def test_shadow_uses_immortal_skill_before_restoring_body(self):
        b = battle(profile="L3")
        turn(b, CORE)
        submit(b, Command("skill", 2))
        submit(b, Command("skill", 0))
        self.assertEqual([(e["source"], e["skill"]) for e in b.events if e["kind"] == "use"],
                         [("normal", 460077), ("du_form", 500001), ("shadow", 500001)])
        self.assertEqual(b.current(0).form, 5225)
        replay(record(b))

    def test_low_hp_burn_converts_in_full(self):
        b = Battle([[du.du()], [target(hp=2500), target("bench", hp=10000)]], Rules())
        turn(b, Command("skip"))
        self.assertEqual(b.current(0).gear_state["mtsk"][1], 3959 + 2500 + (7666 + 1000)//4)
        self.assertEqual(b.request.kind, "replace")
        replay(record(b))

    def test_faster_extra_hits_body_before_immortal_can_attack(self):
        counter = Skill(9, "counter", 16, 5, damage=4000)
        opponent = target(skills=[counter])
        opponent.speed, opponent.counter = 50000, 0
        b = battle(opponents=[opponent])
        turn(b, CORE)
        submit(b, Command("skill"))
        self.assertEqual(b.request.source, "du_form")
        submit(b, Command("skill"))
        actions = [e for e in b.events if e["kind"] == "action" and e["priority"] == 250]
        self.assertEqual([e["source"] for e in actions[:2]], ["counter", "du_form"])
        hit = next(e for e in b.events if e["kind"] == "damage" and e["uid"] == "du")
        self.assertEqual(hit["hp_after"], 76668 - 4000)
        self.assertEqual(next(e["remaining"] for e in b.events if e["kind"] == "du_cost"), 4500)
        replay(record(b))

    def test_unavailable_followup_cannot_leave_empty_decision(self):
        u = du.du()
        u.gear_state["mtsk"][1] = 10000
        for s in u.skills:
            if s.pp is not None:
                s.pp = 0
        b = Battle([[u], [target()]], Rules(item_count=0))
        self.assertEqual(b.legal(0), [Command("skip")])
