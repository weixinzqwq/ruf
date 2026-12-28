"""Synthetic numerical subcases. Scheduling and event counts belong to core tests."""

from dataclasses import replace
from fractions import Fraction as F
import unittest

from aola_battle.formula import (
    HitInput, UnresolvedRule, apply_damage, cap_hits, change_grade, direct_damage,
    grade_multiplier, lifesteal, speed,
)


BASE = HitInput(level=100, power=100, attack=12000, defense=12000,
                critical=False, r=255, R=1, resistance=0)


class SettlementTests(unittest.TestCase):
    def test_l01_l05_grade_bounds(self):
        for sign in (1, -1):
            step = change_grade(5 * sign, 3 * sign)
            self.assertEqual((step.actual, step.after), (sign, 6 * sign))
            self.assertEqual(change_grade(step.after, -sign).after, sign * 5)
        self.assertEqual([change_grade(n, 1).after for n in (6, 5, 0, 0, 0, 0, 0, 0)],
                         [6, 6, 1, 1, 1, 1, 1, 1])

    def test_l02_l03_l04_speed(self):
        self.assertEqual([speed(900, n) for n in (-6, -3, 0, 3, 6)], [300, 450, 900, 1800, 2700])
        self.assertEqual([speed(n, -6) for n in (1000, 1001)], [333, 333])
        self.assertEqual(grade_multiplier(0), 1)

    def test_l06_grade_override(self):
        actual = replace(BASE, attack_grade=-2)
        override = direct_damage(replace(actual, as_attack_grade=6))
        self.assertEqual((override.inputs.attack_grade, override.used_attack_grade), (-2, 6))
        self.assertEqual((override.D, direct_damage(actual).D), (30000, 8000))

    def test_g01_g07_g10_g11(self):
        for amount, hp, shield, lost, overflow, healed in [
            (500, 1000, 300, 200, 0, 250),
            (400, 1000, 300, 100, 0, 200),
            (500, 100, 0, 100, 400, 250),
        ]:
            t = apply_damage(amount, hp, shield)
            self.assertEqual((t.absorbed, t.lost, t.overflow, t.shield_after), (shield, lost, overflow, 0))
            heal = lifesteal(t.lifesteal_base, .5, 400, 1000)
            self.assertEqual((heal.requested, heal.actual, heal.hp_after), (healed, healed, 400 + healed))
        self.assertEqual(lifesteal(500, .5, 960, 1000).actual, 40)
        with self.assertRaises(UnresolvedRule):
            lifesteal(133, .5, 500, 1000)

    def test_g02_g03_g04_g05(self):
        for row in (cap_hits([1000], hit_cap=400), cap_hits([1000], skill_cap=400)):
            self.assertEqual(row[0].amount, 400)
            self.assertEqual(apply_damage(row[0].amount, 1000, 300).hp_after, 900)
            t = apply_damage(row[0].amount, 100, 300, 1)
            self.assertEqual((t.proposed, t.lost, t.hp_after, t.prevented, t.prevention_after), (100, 99, 1, 1, 0))
            self.assertEqual(apply_damage(100, t.hp_after, 0, t.prevention_after).hp_after, 0)
        t = apply_damage(500, 100, 1000, 1)
        self.assertEqual((t.amount, t.proposed, t.lost, t.shield_after, t.prevention_after), (500, 0, 0, 500, 1))
        self.assertEqual(apply_damage(500, 0, 0, 1).prevention_after, 1)

    def test_g06_g08_g09_g12_g13(self):
        for raw, skill, hit, expected in [
            ([1000] * 3, None, 400, [400] * 3),
            ([1000] * 3, 400, None, [133] * 3),
            ([600, 300, 100], 500, None, [300, 150, 50]),
            ([600, 300, 100], 1200, None, [600, 300, 100]),
            ([1000] * 3, 500, 300, [166] * 3),
            ([800, 100, 100], 500, 300, [300, 50, 50]),
            ([1000], 400, None, [400]),
            ([0, 0], 0, 0, [0, 0]),
            ([], 500, 300, []),
        ]:
            self.assertEqual([t.amount for t in cap_hits(raw, skill, hit)], expected)
        self.assertEqual(cap_hits([1000] * 3, 400)[0].allocated, F(400, 3))
        self.assertEqual(cap_hits([800, 100, 100], 500, 300)[0].allocated, 400)

    def test_g14(self):
        traces = [direct_damage(replace(BASE, defense_grade=n)) for n in (0, -1, -2)]
        self.assertEqual([t.S for t in traces], [12000, 9600, 8000])
        self.assertEqual([t.W for t in traces], [92, 113, 134])
        capped = cap_hits((t.W for t in traces), 113)
        self.assertEqual([t.amount for t in capped], [30, 37, 44])

    def test_g15(self):
        one, two = cap_hits([100.9, 100.1], 100)
        self.assertEqual((one.total, one.allocated, two.allocated), (201, F(10090, 201), F(10010, 201)))
        self.assertEqual((one.amount, two.amount), (50, 49))

    def test_g16(self):
        for v, w in [(1, 2500), (.7, 1750)]:
            t = direct_damage(replace(BASE, power=F(99200, 84), X=1.5, Y=1, V=v))
            self.assertEqual((t.A, t.Qeff, t.W), (1.5, 2.5, w))

    def test_g17(self):
        cap, = cap_hits([1000], 400)
        direct = apply_damage(cap.amount, 2000, 0)
        self.assertEqual(apply_damage(100, direct.hp_after, direct.shield_after).hp_after, 1500)

    def test_invalid_inputs(self):
        for check in (lambda: speed(100, 7), lambda: cap_hits([-1]),
                      lambda: cap_hits([1000], -1), lambda: apply_damage(100, 1, -1)):
            with self.assertRaises(ValueError):
                check()
