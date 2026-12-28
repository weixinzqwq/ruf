from fractions import Fraction
from unittest import TestCase

from aola_battle import Battle, Command, Rules, Skill, Unit
from aola_battle.content import dragon_cards as cards
from aola_battle.content.dragon_gear import stat
from aola_battle.domain import GRADES
from aola_battle.formula import HitInput, direct_damage
from aola_battle.replay import record, replay


class DragonCardTests(TestCase):
    def test_e_scores_and_observed_panel(self):
        self.assertEqual("#".join(cards.CARDS["E"]), "1:248#3:103#5:0#3:103#1:248")
        self.assertEqual(cards.word_scores("E"), {4: 12, 5: 10})
        # E line 5, tenth component already included on both defenses.
        normal = list(map(int, "2724#669#1200#1#1#1#1#1#1#1200#2048".split("#")))
        special = list(map(int, "2716#642#1200#1#1#1#1#1#1#1200#434".split("#")))
        self.assertEqual(cards.panel_bonus("E"), {"defense": normal[9], "sp_defense": special[9]})
        u = Unit("a", "a", 1, 1, 900, [], defense=sum(normal), sp_defense=sum(special))
        cards.equip(u, apply_all_stats=True)
        self.assertEqual((u.defense, u.sp_defense), (sum(normal), sum(special)))
        mods = {}
        cards.modify_power(u, mods)
        self.assertEqual(mods, {})

    def test_bc_only_unlocked_words(self):
        self.assertEqual("#".join(cards.CARDS["BC"]), "1:309#3:77#5:318#3:77#1:309")
        self.assertEqual(cards.word_scores("BC"), {2: 5, 3: 20, 4: 10, 66: 1})
        self.assertEqual(cards.panel_bonus("BC", base_speed=2700),
                         {"defense": 1200, "sp_attack": 1200, "speed": 2310})
        with self.assertRaises(ValueError):
            cards.panel_bonus("BC")

    def test_bc_optional_all_stats_never_double_applies(self):
        for adjust in (True, False):
            u = Unit("a", "a", 500, 600, 1001, [], attack=100, defense=200, sp_attack=300, sp_defense=400)
            cards.equip(u, "BC", apply_all_stats=adjust)
            u.cards = list(u.cards)  # JSON round trip
            cards.equip(u, "BC", apply_all_stats=True)
            self.assertEqual(tuple(stat(u, k) for k in ("attack","defense","sp_attack","sp_defense","speed")),
                             (115, 230, 345, 460, 1151) if adjust else (100, 200, 300, 400, 1001))
            self.assertEqual((u.hp, u.max_hp), (500, 600))
            with self.assertRaises(ValueError):
                cards.equip(u, "E")

    def test_bc_entry_except_evasion_obeys_clamp(self):
        a = Unit("a", "a", 1, 1, 1, [], grades={"attack": 6}, entry_cd=5)
        b = Unit("b", "b", 1, 1, 1, [])
        cards.equip(a, "BC")
        cards.equip(b, "E")
        game = Battle([[a], [b]], Rules())
        self.assertEqual(game.current(0).grades, {**dict.fromkeys(GRADES, 1), "evasion": 0, "attack": 6})
        self.assertEqual(game.current(1).grades, dict.fromkeys(GRADES, 0))
        self.assertEqual([e["source"] for e in game.events if e["kind"] == "grade"], ["hk_66"])
        game.audit()

    def test_bc_switch_reentry_power_and_replay(self):
        a = Unit("a", "a", 1000, 1000, 200, [Skill(1, "attack", 10, 3, power=100, hits=2)])
        cards.equip(a, "BC")
        b = Unit("b", "b", 1000, 1000, 100, [])
        game = Battle([[a, Unit("c", "c", 100, 100, 1, [])], [b]], Rules())
        for action in (Command("switch", 1), Command("switch", 0), Command("skill")):
            game.step({0: action, 1: Command("skip")}, game.request.id)
        self.assertEqual(game.current(0).grades["speed"], 1)
        self.assertEqual([e["trace"]["P"] for e in game.events if e["kind"] == "formula"], ["110", "110"])
        self.assertEqual(game.current(0).skills[0].multipliers, {})
        replay(record(game))

    def test_bc_power_modifies_independent_hits(self):
        u = Unit("a", "a", 1, 1, 10, [])
        cards.equip(u, "BC")
        base = {"a": 2, "b": 0.5}
        for _ in range(4):
            mods = base.copy()
            cards.modify_power(u, mods)
            self.assertEqual(mods["b"], Fraction(3, 5))
            result = direct_damage(HitInput(level=100, power=500, attack=100, defense=100,
                                            critical=False, r=255, R=1, resistance=0, **mods))
            self.assertEqual(result.P, 1300)
