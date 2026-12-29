from fractions import Fraction
from unittest import TestCase

from aola_battle import Unit
from aola_battle.content.dragon_stats import base_effectiveness, effectiveness, panel
from aola_battle.formula import UnresolvedRule


class DragonStatsTests(TestCase):
    def test_e_snapshot_uses_hp_from_active_panel(self):
        u = Unit("lead", "star", skills=[], **panel(5672))
        self.assertEqual((u.level, u.hp, u.max_hp), (100, 73517, 73517))
        self.assertEqual((u.attack, u.defense, u.sp_attack, u.sp_defense, u.speed),
                         (1609, 7847, 15047, 6198, 5484))

    def test_transformed_non_hp_stats_only(self):
        stats = panel(5673)
        self.assertEqual([stats[k] for k in ("attack", "defense", "sp_attack", "sp_defense", "speed")],
                         [2413, 11770, 22567, 9297, 8226])
        custom = dict(panel(5672), hp=1000, max_hp=1500, speed=901)
        template = panel(5673, mortal=custom)
        self.assertEqual((template["hp"], template["max_hp"], template["speed"]), (1000, 1500, 1351))
        self.assertEqual(custom["speed"], 901)
        with self.assertRaises(ValueError):
            panel(5674)

    def test_attacking_uses_skill_element(self):
        # 330079 vs 330084. The shared 410055 keeps its own element.
        self.assertEqual([base_effectiveness(e, 34) for e in (32, 50, 25)],
                         [3, Fraction(1, 2), 1])
        self.assertEqual([base_effectiveness(e, 33) for e in (32, 50)], [Fraction(1, 2), 3])
        self.assertEqual(base_effectiveness(31, 29), 3)
        self.assertEqual(base_effectiveness(50, 0), 2)

    def test_defending_uses_actual_form(self):
        self.assertEqual([base_effectiveness(33, e) for e in (32, 50)], [3, Fraction(1, 2)])
        self.assertEqual([base_effectiveness(34, e) for e in (32, 50)], [Fraction(1, 2), 3])
        self.assertEqual([base_effectiveness(25, e) for e in (32, 50)], [Fraction(1, 2), 2])
        self.assertEqual(base_effectiveness(0, 50), Fraction(1, 2))
        self.assertEqual([base_effectiveness(53, e) for e in (32, 50)], [Fraction(1, 2), 2])
        self.assertEqual(base_effectiveness(25, 53), Fraction(1, 2))

    def test_conditionally_stamped_profile(self):
        self.assertEqual([effectiveness(50, e) for e in (34, 32, 31, 33)],
                         [Fraction(7, 10), 1, Fraction(14, 5), Fraction(19, 5)])
        self.assertEqual(effectiveness(39, 42), Fraction(14, 5))
        for pair in ((-1, 32), (50, None), (99, 50), (40, 42), (False, 32)):
            with self.assertRaises(UnresolvedRule):
                effectiveness(*pair)
