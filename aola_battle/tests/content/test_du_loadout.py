from fractions import Fraction
from unittest import TestCase

from aola_battle.content import bonuses, dragon_gear, du, du_loadout as gear
from aola_battle.core import Battle
from aola_battle.domain import Command, Effect, GRADES, Rules, Unit


def match(profile="R11", guild=None):
    owner = du.du(profile=profile, account={"guild_attack": guild} if guild else None)
    target = Unit("t", "target", hp=50000, max_hp=50000, speed=100, skills=[])
    return Battle([[owner], [target]], Rules())


class DuLoadoutTests(TestCase):
    def test_r11_panel_and_entry(self):
        panel = gear.panel()
        self.assertEqual(bonuses.rebuild_hp(31520 + 10830 + 17152 + 6119, book_pct=9,
                                            panel_flat=642, combat_flat=4500), (72168, 76668))
        self.assertEqual(tuple(panel[k] for k in GRADES[:5]), (1798, 5685, 15837, 5356, 6297))
        self.assertEqual(gear.word_scores("R11"), {})
        self.assertEqual(gear.panel_bonus("R11"), {})
        u = match().current(0)
        self.assertEqual((u.hp, u.max_hp), (76668, 76668))
        self.assertEqual(u.gear_state["mtsk"], [1, 3959, 39592])
        self.assertEqual(tuple(u.grades[k] for k in GRADES), (0, 0, 1, 0, 1, 0, 0, 0))
        self.assertEqual(dragon_gear.stat(u, "sp_attack"), 29314)
        self.assertEqual([u.effects[k].turns for k in ("cbf_1339", "cbf_1161")], [999, 999])
        mods = {}
        gear.modify_power(u, mods)
        dragon_gear.modify_hit(u, mods)
        self.assertEqual(mods, {"penetration": 50})

    def test_real_cards_do_not_stack_static_panel_or_dynamic_bonus(self):
        bases = dict(base_defense=2452, base_sp_defense=2452)
        self.assertEqual(gear.panel_bonus("HK66", **bases),
                         {"defense": 1690, "sp_defense": 1690, "hp": 400})
        for profile in ("L3", "L4"):
            with self.subTest(profile=profile):
                self.assertEqual(gear.word_scores(profile), {4: 20, 5: 15, 66: 1})
                self.assertEqual(gear.panel_bonus(profile, **bases),
                                 {"defense": 2235, "sp_defense": 1690})
                u = match(profile).current(0)
                gear.equip(u, profile)
                self.assertEqual(u.defense, gear.panel(profile)["defense"])
                self.assertEqual(u.ability_pct["sp_attack"], 26)
                speed = 3 if profile == "L3" else 2
                self.assertEqual(tuple(u.grades[k] for k in GRADES), (1, 1, 2, 1, speed, 1, 0, 1))
                mods = {"b": Fraction(1, 2)}
                gear.modify_power(u, mods)
                self.assertEqual(mods["b"], Fraction(3, 5))
                with self.assertRaises(ValueError):
                    gear.equip(u, "R11")

    def test_historical_drain_with_explicit_account_assumption(self):
        # L3 flat bonus is inferred from the observed drain, L4 tests +317.
        for profile, guild, expected in (("L3", 194, 8863), ("L4", 317, 8454)):
            with self.subTest(profile=profile):
                battle = match(profile, guild)
                u, t = battle.current(0), battle.current(1)
                u.hp, t.hp = 100, 0
                gear.on_attack_hit(battle, u, t)
                self.assertEqual((u.hp, t.hp), (100 + expected, 0))

    def test_two_hit_skill_drains_once_after_first_direct_hit(self):
        owner = du.du(optional=(490015, 490000))
        target = Unit("t", "target", hp=500000, max_hp=500000, speed=100,
                      skills=[], sp_defense=10000, element=48)
        battle = Battle([[owner], [target]], Rules(rolls=(255,)))
        battle.step({0: Command("skill", 2), 1: Command("skip")}, battle.request.id)
        events = [e for e in battle.events if e["kind"] in ("hit", "du_drain")]
        self.assertEqual([e["kind"] for e in events], ["hit", "du_drain", "hit"])
        self.assertEqual(events[1]["hp"], 7328)

    def test_drain_limits_and_fixed_shield(self):
        battle = match()
        u, t = battle.current(0), battle.current(1)
        u.hp, u.sp_attack = 1, 80000
        t.shield = t.shield_max = 20000
        t.gear_state["fixed_shield"] = 18000
        gear.on_attack_hit(battle, u, t)
        self.assertEqual((u.shield, u.shield_max, u.gear_state["fixed_shield"]), (20000, 20000, 18000))
        self.assertEqual((t.shield, t.gear_state["fixed_shield"]), (0, 0))
        self.assertEqual((u.hp, t.hp), (15001, 35000))
        battle._damage(u, 100, "direct")
        self.assertEqual((u.shield, u.gear_state["fixed_shield"]), (19900, 18000))
        u.effects["cbf_1176"] = Effect("cbf_1176", 1, amount=40)
        battle._fixed_damage(u, 31000, "fixed")
        self.assertEqual((u.shield, u.gear_state["fixed_shield"]), (19300, 0))

    def test_switch_action_once_per_four_turns(self):
        battle = match()
        for source in ("initial", "exile", "exile_replacement"):
            gear.on_opponent_entry(battle, 1, source)
        self.assertEqual(battle._extras, [])
        gear.on_opponent_entry(battle, 1, "replacement")
        du.to_immortal(battle, 0)
        self.assertEqual(battle._extras.pop(), (0, "du", "du_form"))
        for turn, count in ((1, 1), (4, 1), (5, 2), (8, 2), (9, 3)):
            battle.round = turn
            gear.on_opponent_entry(battle, 1, "switch")
            self.assertEqual(battle._extras, [(0, "du", "du_suit")] * count)

    def test_drain_applies_fixed_resistance_and_remaining_shield(self):
        battle = match()
        u, t = battle.current(0), battle.current(1)
        u.hp = 100
        t.shield = t.shield_max = 30000
        t.effects["cbf_1176"] = Effect("cbf_1176", 1, amount=40)
        gear.on_attack_hit(battle, u, t)
        self.assertEqual((u.shield, t.shield), (14657, 30000 - 14657 - 4396))
        self.assertEqual((u.hp, t.hp), (4496, 50000))
