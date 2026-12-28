from fractions import Fraction
from unittest import TestCase

from aola_battle import Battle, Rules, Unit
from aola_battle.content import dragon_gear
from aola_battle.content import xihe_loadout as gear
from aola_battle.content.xihe import xihe
from aola_battle.domain import GRADES, Effect
from aola_battle.replay import record, replay


def subject():
    return Unit("lead", "羲和", skills=[], form=5939, **gear.panel())


def setup_entry(profile="R11"):
    # Attach after construction to test just the suit/card hook, apart from skill 390114.
    battle = Battle([[subject()], [Unit("target", "target", 1, 1, 1, [])]], Rules())
    return battle, gear.equip(battle.current(0), profile)


class XiheLoadoutTests(TestCase):
    def test_xihe_r11_suit_passive_and_replay(self):
        game = Battle([[xihe()], [Unit("target", "target", 1, 1, 1, [])]], Rules())
        u = game.current(0)
        self.assertEqual(u.grades, {**dict.fromkeys(GRADES, 1), "evasion": 0})
        self.assertEqual(dragon_gear.stat(u, "speed"), 5858 * 193 // 100)
        self.assertEqual(dragon_gear.stat(u, "sp_attack"), 14923 * 153 // 100 + 1500 + 2317)
        mods = {}
        dragon_gear.modify_hit(u, mods)
        self.assertEqual(mods["penetration"], 50)
        replay(record(game))

    def test_r11_ea_panel_and_empty_slots(self):
        rows = ("50#1#1550#1#1#1#1#1#1#1#1",
                "2764#696#1200#1#1#1#1#1#1#1#1614",
                "6650#5600#2665#1#1#1#1#1#1#1#1",
                "2772#615#1200#1#1#1#1#1#1#1#1",
                "2750#1626#1200#1#1#275#1#1#1#1#1")
        u = gear.equip(subject())
        self.assertEqual((u.hp, u.max_hp, u.level), (76276 + 4500, 80776, 100))
        self.assertEqual([getattr(u, k) for k in GRADES[:5]],
                         [sum(map(int, row.split("#"))) for row in rows])
        self.assertEqual(u.equipment, ("30259", "30267", "30255", "30263"))
        self.assertEqual("#".join(u.cards), "1:0#3:0#5:0#3:0#1:0")
        self.assertEqual(gear.panel_bonus("R11"), {})
        mods = {}
        gear.modify_power(u, mods)
        self.assertEqual((u.ability_pct, mods), ({}, {}))

    def test_bc_only_unlocked_words_and_no_double_bonuses(self):
        u = subject()
        u.ability_pct["defense"] = 5
        gear.equip(u, "BC")
        self.assertEqual("#".join(u.cards), "1:246#3:286#5:322#3:286#1:246")
        self.assertEqual(gear.word_scores("BC"), {2: 6, 4: 5, 5: 20, 66: 1})
        self.assertEqual(gear.panel_bonus("BC", base_sp_defense=2772),
                         {"sp_attack": 1200, "defense": 600, "sp_defense": 2331})
        with self.assertRaises(ValueError):
            gear.panel_bonus("BC")
        u.cards, u.equipment = list(u.cards), list(u.equipment)
        gear.equip(u, "BC")
        self.assertTrue(gear.equipped(u))
        self.assertEqual((u.hp, u.sp_attack, u.sp_defense), (80776, 14923, 4595))
        self.assertEqual(u.ability_pct, {**dict.fromkeys(GRADES[:5], 15), "defense": 20})
        mods = {"b": 0.15}
        gear.modify_power(u, mods)
        self.assertEqual(mods, {"b": Fraction(1, 4)})
        with self.assertRaises(ValueError):
            gear.equip(u, "R11")

    def test_r11_lead_fate_and_shared_cooldown(self):
        game, u = setup_entry()
        gear.on_entry(game, u, 0, "initial")
        self.assertEqual(u.grades, {**dict.fromkeys(GRADES, 0), "speed": 1})
        self.assertEqual((u.effects["speed_up"].amount, u.effects["speed_up"].turns), (43, 1))
        self.assertEqual(u.effects["fate"].turns, 2)
        self.assertEqual(u.gear_state["xihe_ready_round"], 5)
        self.assertEqual(game._extras, [])
        game.round = 4
        u.effects.clear()
        gear.on_entry(game, u, 0, "switch")
        self.assertEqual({k: e.turns for k, e in u.effects.items()},
                         {"cbf_1339": 999, "cbf_1161": 999, "cbf_1515": 999})
        self.assertEqual((u.hp, game._extras), (80776, []))
        game.round = 5
        u.hp = 72700 - 1454
        game._effect(u, Effect("cbf_1176", 999, amount=30), "390114")
        gear.on_entry(game, u, 0, "switch")
        self.assertEqual(u.hp, 69750)
        self.assertEqual(u.gear_state["xihe_ready_round"], 9)
        self.assertEqual(game._extras, [(0, u.uid, "entry")])
        game.audit()

    def test_replacement_does_not_grant_fate(self):
        game, u = setup_entry()
        gear.on_entry(game, u, 0, "replacement")
        self.assertEqual(u.hp, 80776 - 80776 * 3 // 100)
        self.assertEqual(u.grades, {**dict.fromkeys(GRADES, 1), "evasion": 0, "crit": 0})
        self.assertNotIn("fate", u.effects)
        self.assertEqual(game._extras, [(0, u.uid, "entry")])
        game.audit()

    def test_bc_hk66_independent_of_suit_cd(self):
        game, u = setup_entry("BC")
        u.gear_state["xihe_ready_round"] = 4
        u.grades["crit"] = 6
        gear.on_entry(game, u, 0, "switch")
        self.assertEqual(u.grades, {**dict.fromkeys(GRADES, 1), "evasion": 0, "crit": 6})
        self.assertEqual(game._extras, [])
        game.round = 5
        gear.on_entry(game, u, 0, "revive")
        self.assertEqual(u.grades, {**dict.fromkeys(GRADES, 2), "evasion": 0, "crit": 6})
        self.assertEqual((u.hp, game._extras), (80776, []))
        game.audit()

    def test_cannot_mix_unobserved_equipment_or_form(self):
        u = subject()
        u.equipment = ("30259",)
        with self.assertRaises(ValueError):
            gear.equip(u)
        u.form, u.equipment = 5672, gear.EQUIPMENT
        self.assertFalse(gear.equipped(u))
        with self.assertRaises(ValueError):
            gear.equip(u)
