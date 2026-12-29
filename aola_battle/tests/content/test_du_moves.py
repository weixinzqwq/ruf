"""Du moves, using controlled panels to isolate a single release from end ticks."""
from fractions import Fraction
from unittest import TestCase

from aola_battle import Battle, Command, Effect, Rules, Unit
from aola_battle.content import dragon_gear, du_moves
from aola_battle.domain import Action
from aola_battle.replay import record, replay


def release(code, *, hp=100000, target_hp=500000, effects=(), grade=0, allies=(),
            block=0, accuracy=100, seed=0, sp_attack=10000):
    star = code >= 500001
    table = du_moves.skills(star, (code, 490000 if code != 490000 else 460001)
                            if code not in (490002, 490003) else (490018, 490000))
    skill = next(s for s in table if s.id == code)
    skill.accuracy = accuracy
    u = Unit("a", "a", hp, 100000, 100, [skill], form=5226 if star else 5225,
             passive_id=500005 if star else 490004, sp_attack=sp_attack, energy=6,
             gear_state={"mtsk": [1, 40000, 40000] if star else [1, 1000, 100000]})
    t = Unit("b", "b", target_hp, 500000, 50, [], sp_defense=10000, light=True,
             effects={e.id: e for e in effects}, block=block, grades={"sp_defense": grade})
    b = Battle([[u, *allies], [t]], Rules(), seed)
    u, t = b.current(0), b.current(1)
    b._use(Action(0, u.uid, Command("skill")))
    b._drain()
    b.audit()
    return b, u, t


def amounts(b, source="additional"):
    return [e["amount"] for e in b.events if e["kind"] == "damage" and e["source"] == source]


def traces(b):
    return [e["trace"] for e in b.events if e["kind"] == "formula"]


class DuMoves(TestCase):
    def test_skill_ids_pp_and_exclusions(self):
        moves = du_moves.skills(False)
        self.assertEqual([s.id for s in moves], [490002, 490004, 490018, 490003, 490000, 500000, 390039])
        self.assertEqual([s.pp for s in moves], [6, None, 6, None, 6, None, None])
        self.assertEqual([s.id for s in moves if s.passive], [490004, 390039])
        for bad in [(490000,), (490000, 490000), (490002, 490016), (500004, 490015), (460075, 460077)]:
            with self.assertRaises(ValueError):
                du_moves.skills(False, bad)
        self.assertEqual([s.id for s in du_moves.skills(True)], list(range(500001, 500006)))

    def test_exclusive_power_and_reserve_before_resistance(self):
        b, u, _ = release(490002, hp=50000, sp_attack=50000)
        self.assertEqual(Fraction(traces(b)[0]["P"]), 3000)
        self.assertEqual(amounts(b), [22500])
        b, u, _ = release(490003, effects=[Effect("cbf_1176", 2, amount=50)])
        raw = min(20000, dragon_gear.stat(u, "sp_attack") * 60 // 100)
        self.assertEqual((Fraction(traces(b)[0]["P"]), u.energy), (3250, 1))
        self.assertEqual(amounts(b), [raw // 2])
        self.assertEqual(u.gear_state["mtsk"][1], 1000 + raw * 30 // 100)
        self.assertGreaterEqual(min(u.grades.values()), 1)

    def test_ammunition_load_increases_grades_and_grants_two_different_clocks(self):
        for code, pct, levels in [(460075, 35.6, 10), (460076, 45, 11), (460077, 54, 11)]:
            with self.subTest(code=code):
                b, u, _ = release(code)
                self.assertEqual(sum(u.grades.values()), levels)
                self.assertEqual("speed" in u.skills[0].self_grade, code != 460075)
                self.assertEqual((u.effects["cbf_1394"].amount, u.effects["cbf_1394"].turns), (1, 2))
                self.assertEqual((u.effects["du_reduce"].amount, u.effects["du_reduce"].turns), (pct, 1))
                self.assertFalse(traces(b))

    def test_shadow_consumes_one_charge_and_skips_second_payment(self):
        for code, taken in [(460075, "0.644"), (460076, "0.55"), (460077, "0.46")]:
            with self.subTest(code=code):
                u = Unit("a", "a", 100000, 100000, 100, du_moves.skills(False, (code, 490000)),
                         form=5225, passive_id=490004, sp_attack=10000, sp_defense=10000,
                         gear_state={"mtsk": [1, 1000, 100000]})
                t = Unit("b", "b", 500000, 500000, 50, [du_moves.skills(False)[0]],
                         sp_attack=1000, sp_defense=10000)
                b = Battle([[u], [t]], Rules())
                b._use(Action(0, u.uid, Command("skill", 2)))
                b._use(Action(1, t.uid, Command("skill")))
                self.assertEqual(Fraction(traces(b)[0]["inputs"]["V"]), Fraction(taken))
                b._use(Action(0, u.uid, Command("skill")))
                shadow = b._next_action()
                self.assertEqual((shadow.source, b._key(shadow)[0]), ("shadow", 250))
                b._use(shadow)
                self.assertFalse(b._actions)
                self.assertEqual(b.current(0).skills[0].pp, 5)
                self.assertNotIn("cbf_1394", b.current(0).effects)
                regular, combo = [Fraction(v["inputs"]["Y"]) for v in traces(b)[1:]]
                self.assertEqual(combo - regular, Fraction(1, 10) if code == 460077 else 0)
                b.audit()

    def test_universal_moves(self):
        for code, pct in [(490000, 28), (460001, 33), (380001, 33), (490014, 33)]:
            with self.subTest(code=code):
                b, u, t = release(code, grade=3)
                trace, = traces(b)
                self.assertEqual(amounts(b), [dragon_gear.stat(u, "sp_attack") * pct // 100])
                if code in (460001, 380001):
                    self.assertEqual(trace["used_attack_grade"], trace["inputs"]["attack_grade"] + 2)
                if code == 460001:
                    wind = u.effects["speed_up"]
                    self.assertEqual((wind.amount, wind.turns), (25, 3))
                if code == 490014:
                    self.assertTrue(trace["inputs"]["critical"])
                    self.assertEqual(trace["inputs"]["defense_grade"], 0)
        b, _, _ = release(490014, grade=-2)
        self.assertEqual(traces(b)[0]["inputs"]["defense_grade"], -2)

    def test_double_hit_dispel_before_direct_and_grade_change(self):
        b, u, t = release(490015, effects=[Effect("long", 10), Effect("protect", 2), Effect("other", 3),
                                         Effect("cannot", 1, removable=False),
                                         Effect("bad", 1, kind="debuff")])
        self.assertEqual(set(t.effects), {"long", "cannot", "bad", "other"})
        self.assertEqual(len(amounts(b)), 1)
        self.assertEqual(sum(t.grades.values()), -6)
        self.assertEqual(len(traces(b)), 2)
        self.assertLess(traces(b)[1]["inputs"]["defense_grade"], 0)
        self.assertEqual(sum(e["kind"] == "use" for e in b.events), 1)

    def test_split_only_across_living_available_allies(self):
        allies = [Unit(str(i), "bench", hp, 30000, 1, [], exile_turns=int(i == 3))
                  for i, hp in enumerate((100, 100, 0, 0))]
        b, u, _ = release(490016, hp=50000, allies=allies)
        amount = dragon_gear.stat(u, "sp_attack") * 40 // 100
        self.assertEqual(u.hp, 45000)
        self.assertEqual(amounts(b), [2*amount])
        self.assertEqual([x.hp for x in b.teams[0][1:]], [100 + amount, 100 + amount, 0, 0])

    def test_random_coefficient_and_temporary_stat(self):
        factors = set()
        for seed in range(8):
            b, u, _ = release(490017, seed=seed)
            factors.add(Fraction(traces(b)[0]["inputs"]["b"]))
            buff = u.effects["sp_attack_up"]
            self.assertEqual((buff.amount, buff.turns), (30, 3))
        self.assertEqual(factors, {Fraction(-2, 5), Fraction(2, 5)})

    def test_evil_fire_and_on_hit_payment(self):
        b, u, _ = release(490018, hp=30000, target_hp=200000)
        self.assertEqual((u.hp, amounts(b), amounts(b, "490018")), (26400, [6000], [10000]))
        b, u, _ = release(490018, hp=89219, target_hp=200000)
        self.assertEqual((u.hp, amounts(b, "490018_self"), amounts(b)), (83219, [6000], [10000]))
        for code in (490016, 490018):
            for params in ({"accuracy": 0}, {"block": 1}):
                b, u, _ = release(code, **params)
                self.assertEqual((u.hp, u.skills[0].pp), (100000, 5))
                self.assertFalse(amounts(b))
                self.assertFalse(amounts(b, "490018"))

    def test_immortal_attacks_spend_reserve_without_body_cost(self):
        b, u, _ = release(500001)
        self.assertEqual((u.hp, u.gear_state["mtsk"][1], amounts(b)), (100000, 32500, [2500]))
        b, _, _ = release(500001, target_hp=80000)
        self.assertFalse(amounts(b))
        b, u, _ = release(500002, hp=40000)
        self.assertEqual((u.hp, u.gear_state["mtsk"][1]), (40000, 30000))
        self.assertEqual(Fraction(traces(b)[0]["inputs"]["Y"]), Fraction(3, 5))
        self.assertEqual(traces(b)[0]["used_attack_grade"], 2)

    def test_nine_deaths_bands_and_refund(self):
        b, _, _ = release(500003, hp=33000, target_hp=1000, sp_attack=1000000)
        self.assertEqual(b.pending_overflow[1], ("a", 50000))
        self.assertEqual(Fraction(traces(b)[0]["inputs"]["Y"]), Fraction(67, 100))
        b, _, t = release(500003, hp=66000, target_hp=90000)
        self.assertEqual(t.hp, 0)
        self.assertTrue(any(e["kind"] == "execute" for e in b.events))
        b, u, t = release(500003, hp=80000, target_hp=300000)
        self.assertEqual(u.hp, 60000)
        self.assertGreater(t.hp, 0)
        self.assertEqual(Fraction(traces(b)[0]["inputs"]["Y"]), Fraction(7, 5))
        b, u, t = release(500003, hp=80000, target_hp=1000)
        self.assertEqual((u.hp, t.hp), (80000, 0))
        self.assertEqual(Fraction(traces(b)[0]["inputs"]["Y"]), 2)
        self.assertNotIn("500003_band", u.gear_state)

    def test_immortal_burst_stops_after_five_free_chains(self):
        u = Unit("a", "a", 100000, 100000, 100, du_moves.skills(True), form=5226,
                 passive_id=500005, sp_attack=10000, gear_state={"mtsk": [1, 40000, 40000]})
        # A seventh dummy lets us distinguish the chain limit from team elimination.
        opponents = [Unit(str(i), "target", 1000, 1000, 20, [], sp_defense=5000)
                     for i in range(7)]
        b = Battle([[u], opponents], Rules())
        b.step({0: Command("skill", 3), 1: Command("skip")}, b.request.id)
        for index in range(1, 7):
            self.assertEqual(b.request.kind, "replace")
            b.step({1: Command("switch", index)}, b.request.id)
        self.assertEqual([e["source"] for e in b.events if e["kind"] == "use"], ["normal"] + ["combo"] * 5)
        self.assertEqual(b.current(0).gear_state["mtsk"][1], 10000)
        self.assertEqual(b.current(1).hp, 1000)
        replay(record(b))

    def test_enemy_body_loss_does_not_trigger_a_kill(self):
        from aola_battle.content.du import du
        for code in (500003, 500004):
            with self.subTest(code=code):
                u = Unit("a", "a", 30000, 100000, 100, du_moves.skills(True), form=5226,
                         passive_id=500005, sp_attack=100000, gear_state={"mtsk": [1, 40000, 40000]})
                target = du()
                target.hp = 1
                b = Battle([[u], [target]], Rules())
                b._use(Action(0, u.uid, Command("skill", code - 500001)))
                self.assertEqual(b.current(1).hp, 0)
                self.assertFalse(b.pending_overflow)
                self.assertFalse(b._actions)
                b._settle()
                self.assertEqual(b.current(1).form, 5226)
                self.assertGreater(b.current(1).hp, 0)
