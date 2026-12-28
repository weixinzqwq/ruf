from fractions import Fraction
from unittest import TestCase

from aola_battle import Battle, Command, Rules, Skill, Unit
from aola_battle.content import bonuses, dragon
from aola_battle.replay import record, replay


def member(uid="a", hp=100000, **kwargs):
    return Unit(uid, uid, hp, hp, 100, [Skill(1, "普通", 16, 4, power=100, element=38)],
                element=38, light=True, **kwargs)


def step(b, command):
    b.step({0: command, 1: Command("skip")}, b.request.id)


class BonusTests(TestCase):
    def test_named_presets_and_explicit_empty_account(self):
        for profile in ("E", "BC", "BC_XIHE", "R11", "R11_5225"):
            u = bonuses.equip(member(), profile)
            v = bonuses.equip(member("b"), profile, account={})
            b = Battle([[u], [v]], Rules())
            self.assertEqual(b.current(0).ability_flat, {"attack": 2317, "sp_attack": 2317})
            self.assertEqual(b.current(1).ability_flat, {})
            for side, cd in ((0, Fraction(1, 10)), (1, 0)):
                a, t = b.current(side), b.current(1-side)
                mods = {}
                bonuses.modify_hit(b, a, t, a.skills[0], mods)
                self.assertEqual(mods.get("cd", 0), cd)
            replay(record(b))

    def test_real_hp_panels_and_distinct_rounding(self):
        for base, flat, key, expected in (
            (62730, 642, False, (69017, 73517)), (65621, 642, False, (72168, 76668)),
            (69189, 860, False, (76276, 80776)), (53222, 642, True, (58653, 68475)),
            (54155, 642, True, (59670, 69585)), (63572, 860, True, (70153, 81010)),
        ):
            self.assertEqual(bonuses.rebuild_hp(base, book_pct=9, panel_flat=flat,
                                               combat_flat=4500, life_key=key), expected)
        lead = bonuses.equip(member(hp=65621), "R11_5225", hp_included=False)
        ally = bonuses.equip(member("ally", 53222), keys=(13, 15), hp_included=False)
        observed = member("observed", 68475)
        for _ in range(2):
            bonuses.apply_team([lead, ally, observed])
            self.assertEqual((lead.hp, ally.hp, ally.max_hp, observed.hp), (76668, 68475, 68475, 68475))

    def test_reference_formula_through_engine(self):
        u = bonuses.equip(member(sp_attack=16593, grades={"sp_attack": 6}), "D")
        u.skills = [Skill(400019, "万妖百斩", 16, 4, power=80, special=True, critical=100,
                          multipliers=dict(R=2.8, defense_factor=.85, heaven_sword=True,
                                           cd=2, resistance=.2, Y=1))]
        t = member("b", boss=True, sp_defense=24522, grades={"sp_defense": -6})
        b = Battle([[u], [t]], Rules(rolls=(236,)))
        step(b, Command("skill"))
        trace = next(e["trace"] for e in b.events if e["kind"] == "formula")
        self.assertEqual(Fraction(trace["D"]), Fraction("49763.95"))
        self.assertEqual(Fraction(trace["Qeff"]), Fraction("3.1164"))
        self.assertAlmostEqual(float(Fraction(trace["W"])), 21266.38, places=2)
        self.assertEqual(u.ability_flat, {})
        replay(record(b))

    def test_e_entry_speed_and_live_power(self):
        u = bonuses.equip(dragon.star_dragon(), "E")
        b = Battle([[u, member("ally")], [member("b", boss=True)]], Rules())
        u, t = b.current(0), b.current(1)
        self.assertEqual((u.hp, u.grades["speed"]), (73517, 2))
        self.assertEqual(u.ability_pct["sp_defense"], u.ability_pct.get("attack", 0) + 15)
        self.assertEqual(u.transformation.ability_pct, u.ability_pct)
        mods = {"b": .1}
        bonuses.modify_hit(b, u, t, u.skills[3], mods)
        self.assertEqual(mods["b"], .1)
        self.assertEqual(mods["c"], Fraction(13, 10))
        self.assertEqual(mods["Y"], Fraction(26, 100))
        b.acted.add(t.uid)
        later = {}
        bonuses.modify_hit(b, u, t, u.skills[3], later)
        self.assertEqual(later["Y"], Fraction(14, 100))
        step(b, Command("switch", 1))
        self.assertEqual(b.current(0).grades["speed"], 1)
        replay(record(b))

    def test_bc_auras_stack_with_personal_keys_once(self):
        u = bonuses.equip(member(hp=79719), "BC")
        ally = bonuses.equip(member("ally", hp=1000), keys=(5, 6), hp_included=False)
        for _ in range(2):
            bonuses.apply_team([u, ally])
        self.assertEqual(u.ability_pct, {"sp_attack": 10, "defense": 20, "sp_defense": 5})
        self.assertEqual(ally.ability_pct, {"defense": 5, "sp_defense": 5})
        self.assertEqual((u.hp, ally.hp), (79719, 1240))

    def test_bc_xihe_orb_duration_cap_and_reentry(self):
        u = bonuses.equip(member(), "BC_XIHE")
        u.hp = 10000
        ally = bonuses.equip(member("ally"), "BC")
        b = Battle([[u, ally], [member("b")]], Rules())
        self.assertEqual(b.current(0).effects["cbf_1429"].turns, 4)
        for expected in (20000, 30000, 40000, 49600, 49600):
            step(b, Command("skip"))
            self.assertEqual(b.current(0).hp, expected)
        self.assertNotIn("cbf_1429", b.current(0).effects)
        step(b, Command("switch", 1))
        step(b, Command("switch", 0))
        self.assertEqual(b.current(0).effects["cbf_1429"].turns, 3)
        self.assertEqual(b.current(0).hp, 57664)
        replay(record(b))

    def test_all_stat_keys_add_to_existing_pct_without_crossing_teams(self):
        expected = {7: (10, 0, 0, 0), 8: (0, 0, 10, 0), 9: (0, 15, 0, 0), 10: (0, 0, 0, 15),
                    11: (6, 6, 0, 0), 12: (6, 0, 0, 6), 13: (0, 0, 6, 6), 14: (0, 6, 6, 0),
                    18: (15, 0, 0, 0), 19: (7, 7, 0, 0), 20: (0, 0, 15, 0),
                    21: (0, 0, 7, 7), 22: (15, 0, 0, 0)}
        for key, values in expected.items():
            u = bonuses.equip(member(ability_pct={"attack": 50}), keys=(key,))
            bonuses.apply_team([u, bonuses.equip(member("a1"), keys=(3, 4)),
                                bonuses.equip(member("a2"), keys=(5, 6))])
            self.assertEqual(tuple(u.ability_pct[k] for k in ("attack", "defense", "sp_attack", "sp_defense")),
                             tuple(x+y for x, y in zip(values, (53, 5, 3, 5))))

    def test_r11_two_teams_and_same_element(self):
        u = bonuses.equip(member(), "R11")
        t = bonuses.equip(member("b"), "R11_5225")
        b = Battle([[u, member("ally")], [t]], Rules())
        self.assertEqual(b.teams[0][1].ability_pct, {"sp_attack": 3})
        self.assertEqual(b.current(1).ability_pct, {})
        step(b, Command("skill"))
        trace = next(e["trace"] for e in b.events if e["kind"] == "formula")
        inputs = trace["inputs"]
        self.assertEqual(Fraction(inputs["b"]), 0)
        self.assertEqual(Fraction(inputs["c"]), Fraction("1.15"))
        self.assertEqual(Fraction(inputs["Y"]), Fraction(".165"))
        self.assertEqual(Fraction(inputs["Z"]), Fraction("1.18"))
        self.assertEqual(Fraction(inputs["V"]), Fraction("1.3"))
        mods = {}
        bonuses.modify_hit(b, b.current(1), b.current(0), Skill(2, "异系", 1, 1, element=32), mods)
        self.assertEqual(mods["Z"], Fraction("1.06"))
        self.assertEqual(mods["X"], Fraction(3, 2))
        replay(record(b))

    def test_speed_key_first_action_and_light_key_first_entry(self):
        a, ally = (bonuses.equip(member(code), keys=(2, 17)) for code in ("a", "ally"))
        b = Battle([[a, ally], [member("b")]], Rules())
        self.assertEqual(b.current(0).energy, 3)
        step(b, Command("switch", 1))
        self.assertEqual(b.current(0).energy, 2)
        for first in (True, False):
            if not first:
                b.acted.add("b")
            mods = {}
            bonuses.modify_hit(b, b.current(0), b.current(1), a.skills[0], mods)
            self.assertEqual(mods.get("b", 0), Fraction(1, 5) if first else 0)
        replay(record(b))

    def test_tree_fruit_threshold_and_cap(self):
        target = bonuses.equip(member("b"), "R11")
        actor = member()
        actor.skills = [Skill(1, "两段", 16, 4, hits=2, damage=25000)]
        b = Battle([[actor], [target]], Rules())
        step(b, Command("skill"))
        self.assertEqual(b.current(1).hp, 50000)
        step(b, Command("skill"))
        self.assertEqual(b.current(1).hp, 20000)
        heals = [e["actual"] for e in b.events if e["kind"] == "heal" and e["source"] == "xdwct_31"]
        self.assertEqual(heals, [20000])
        replay(record(b))

    def test_bullying_only_counts_positive_grades(self):
        a = bonuses.equip(member(grades={"attack": 1, "speed": -6}), summoner=(4, 11))
        t = member("b")
        b = Battle([[a], [t]], Rules())
        self.assertEqual(bonuses.critical_rate(b, a, t, 40), 60)
        self.assertEqual(bonuses.critical_rate(b, a, t, 95), 100)
        t.grades["crit"] = 1
        self.assertEqual(bonuses.critical_rate(b, a, t, 40), 40)

    def test_silence_and_disarm_are_typed_and_reset(self):
        for code in (5, 6):
            u = bonuses.equip(member(), summoner=(code, 0))
            b = Battle([[u, member("spare")], [member("b")]], Rules())
            for value in (15, 20, 24, 24):
                for special in (False, True):
                    mods = {}
                    s = Skill(2, "测试", 1, 1, special=special)
                    bonuses.modify_hit(b, b.current(1), b.current(0), s, mods)
                    expected = Fraction(value, 100) if special == (code == 5) else 0
                    self.assertEqual(mods.get("resistance_delta", 0), expected)
                step(b, Command("skip"))
            step(b, Command("switch", 1))
            self.assertNotIn("summoner_resist", b.teams[0][0].gear_state)
            self.assertEqual(b.current(0).gear_state["summoner_resist"], 20)
            replay(record(b))

    def test_dawn_compares_current_hp_live(self):
        a = bonuses.equip(member(hp=999), summoner=(8, 11))
        t = member("b", hp=1000)
        b = Battle([[a], [t]], Rules())
        mods = {}
        bonuses.modify_hit(b, a, t, a.skills[0], mods)
        self.assertEqual(mods["Y"], Fraction(15, 100))
        mods = {}
        bonuses.modify_hit(b, t, a, t.skills[0], mods)
        self.assertEqual(mods["V"], Fraction(85, 100))

    def test_phantom_thunder_rolls_once_per_release_then_stops_next_turn(self):
        u = bonuses.equip(member(), summoner=(0, 11))
        u.skills = [Skill(2, "三段", 16, None, damage=1, hits=3)]
        b = Battle([[u], [member("b")]], Rules(), seed=2)
        for _ in range(2):
            step(b, Command("skill"))
        self.assertEqual(b.current(1).hp, 100000-2*5003)
        self.assertEqual(sum(e.get("purpose") == "summoner_0" for e in b.events), 2)
        self.assertIn("thunder_stop", b.current(1).effects)
        b.step({0: Command("skip"), 1: Command("skill")}, b.request.id)
        self.assertEqual(b.current(1).skills[0].pp, 4)
        self.assertNotIn("thunder_stop", b.current(1).effects)
        replay(record(b))

    def test_phantom_thunder_requires_a_landed_attack(self):
        u = bonuses.equip(member(), summoner=(0, 11))
        u.skills = [Skill(2, "未命中", 16, None, power=10, hits=3, accuracy=0)]
        b = Battle([[u], [member("b")]], Rules(), seed=2)
        step(b, Command("skill"))
        self.assertEqual(b.current(1).hp, 100000)
        self.assertFalse(any(e.get("purpose") == "summoner_0" for e in b.events))
        replay(record(b))

    def test_duel_can_reward_the_opposing_lead(self):
        a = member()
        a.hp = 1000
        t = bonuses.equip(member("b", 1), summoner=(7, 11))
        b = Battle([[a], [t, member("reserve")]], Rules())
        step(b, Command("skill"))
        self.assertEqual(b.current(0).hp, a.max_hp)
        self.assertEqual(b.current(0).effects["fighting_spirit"].charges, 3)
        replay(record(b))

    def test_duel_rewards_winner_and_consumes_one_charge_per_attack(self):
        a = bonuses.equip(member(), summoner=(7, 11))
        a.hp = 1000
        t = member("reserve")
        t.skills = [Skill(2, "连击", 16, None, damage=50, hits=2, combo=3)]
        b = Battle([[a, member("ally")], [member("b", 1), t]], Rules())
        for side in (0, 1):
            self.assertNotIn(Command("switch", 1), b.legal(side))
        step(b, Command("skill"))
        self.assertEqual(b.current(0).hp, a.max_hp)
        self.assertEqual(b.current(0).effects["fighting_spirit"].charges, 3)
        b.step({1: Command("switch", 1)}, b.request.id)
        self.assertIn(Command("switch", 1), b.legal(0))
        b.step({0: Command("skip"), 1: Command("skill")}, b.request.id)
        self.assertNotIn("fighting_spirit", b.current(0).effects)
        self.assertEqual(b.current(0).hp, a.max_hp-100)
        self.assertEqual(sum(e["kind"] == "blocked" for e in b.events), 3)
        replay(record(b))

    def test_counter_rolls_per_segment_after_three_stacks_and_clears_on_switch(self):
        a = bonuses.equip(member(), summoner=(1, 11))
        a.skills = [Skill(2, "四段", 16, None, power=10, hits=4)]
        t = bonuses.equip(member("b"), summoner=(9, 11))
        b = Battle([[a], [t, member("ally")]], Rules(), seed=2)
        for _ in range(2):
            step(b, Command("skill"))
        events = [e for e in b.events if e["kind"] == "summoner_counter"]
        self.assertEqual([e["stacks"] for e in events], [1, 2, 3, 3, 3, 3, 3, 3])
        rates = [Fraction(e["trace"]["inputs"]["X"]) for e in b.events if e["kind"] == "formula"]
        self.assertEqual(rates, [1]*4 + [Fraction(3, 2)]*2 + [1]*2)
        mods = {}
        bonuses.modify_hit(b, b.current(1), b.current(0), b.current(1).skills[0], mods)
        self.assertEqual(mods["Y"], Fraction(45, 100))
        b.step({0: Command("skip"), 1: Command("switch", 1)}, b.request.id)
        self.assertNotIn("counter_stacks", b.teams[1][0].gear_state)
        self.assertNotIn("counter_stacks", b.current(1).gear_state)
        replay(record(b))

    def test_giant_counters_once_for_roster_before_opening_entries(self):
        lead = bonuses.equip(member(), summoner=(2, 11), hp_included=False)
        ally = bonuses.equip(member("ally"), hp_included=False)
        rival = bonuses.equip(member("b"), summoner=(9, 11))
        b = Battle([[lead, ally], [rival]], Rules(), seed=2)
        self.assertEqual([u.max_hp for u in b.teams[0]], [100000, 100000])
        self.assertEqual(b.current(1).gear_state["counter_stacks"], 1)
        step(b, Command("switch", 1))
        step(b, Command("switch", 0))
        self.assertEqual(sum(e["kind"] == "summoner_counter" for e in b.events), 1)
        replay(record(b))

    def test_counter_stacks_survive_dragon_transformation(self):
        a = bonuses.equip(dragon.star_dragon(), summoner=(9, 11))
        t = bonuses.equip(member("target"), summoner=(2, 11), hp_included=False)
        b = Battle([[a, member("ally")], [t]], Rules(), seed=2)
        step(b, Command("skill", next(i for i, s in enumerate(a.skills) if s.transform)))
        self.assertEqual(b.current(0).form, 5673)
        self.assertEqual(b.current(0).gear_state["counter_stacks"], 1)
        replay(record(b))

    def test_reject_conflicting_sources(self):
        with self.assertRaises(ValueError):
            bonuses.apply_team([bonuses.equip(member(), "E"), bonuses.equip(member("b"), "R11_5225")])
        for bad in (dict(keys=(1, 1)), dict(summoner=(1, 12)), dict(summoner=(10, 11)),
                    dict(keys=(23,)), dict(account={"unmapped": 1})):
            with self.assertRaises(ValueError):
                bonuses.equip(member(), **bad)
