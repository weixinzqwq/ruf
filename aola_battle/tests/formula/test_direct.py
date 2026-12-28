"""Synthetic F01–F07. Expected figures are from the plan, not recomputed here."""

from copy import deepcopy
from dataclasses import FrozenInstanceError, asdict, replace
from fractions import Fraction as F
import json
import unittest

from aola_battle.formula import (
    FIXED_400019, HitInput, UnresolvedRule, apply_damage, boss_400019, cap_hits,
    direct_damage, double_blade_multiplier, panel_stats, transfer_400019,
)


REFERENCE = boss_400019(HitInput(
    level=100, power=40, attack=16593, defense=24522, critical=True, r=236,
    R=2.8, resistance=0.20, attack_grade=6, defense_grade=-6,
    attack_factor=1.06, before_grade=317 + 2000, defense_factor=0.85,
    heaven_sword=True, cd=2.10, X=1.5, Y=0.74, Z=1.06,
))


class DirectTests(unittest.TestCase):
    def test_f01(self):
        t = direct_damage(REFERENCE)
        self.assertEqual((t.attack_multiplier, t.defense_multiplier), (F(5, 2), F(2, 5)))
        self.assertEqual((t.D, t.original_defense, t.S),
                         (F("49763.95"), F("8337.48"), F("4585.614")))
        self.assertEqual(direct_damage(replace(REFERENCE, attack=9276)).D, F("30373.90"))

    def test_f02(self):
        t = direct_damage(REFERENCE)
        self.assertEqual((t.k, t.P, t.C, t.N), (F(".84"), 80, F("3.6"), F("2.8")))
        self.assertEqual((t.inputs.X, t.inputs.Y, t.inputs.Z), (1.5, F("1.74"), 1.06))
        self.assertEqual((t.A, t.Qeff), (F("1.2"), F("3.1164")))
        self.assertAlmostEqual(float(t.W), 21266.38, delta=.005)
        self.assertEqual(json.loads(json.dumps(t.as_dict()))["W"], str(t.W))

    def test_f03(self):
        for u, a, q in [(F(1, 3), 1, F("2.9044")), (.5, F(".75"), F("2.1783")),
                        (1, 0, 0), (2, 0, 0), (-2, F("1.5"), F("3.4344"))]:
            t = direct_damage(replace(REFERENCE, resistance=u))
            self.assertEqual((t.A, t.Qeff), (a, q))

    def test_f04_f07(self):
        for rolls, expected in [((217, 236, 255), [19554.25, 21266.38, 22978.50]),
                                ((236,) * 3, [21266.38] * 3)]:
            traces = [direct_damage(replace(REFERENCE, r=r)) for r in rolls]
            self.assertEqual(tuple(t.inputs.r for t in traces), rolls)
            for t, w in zip(traces, expected, strict=True):
                self.assertAlmostEqual(float(t.W), w, delta=.005)

    def test_f05(self):
        hp, shield = 100_000, 19_950
        hits = [direct_damage(REFERENCE) for _ in range(3)]
        nominal = 0
        for cap in cap_hits(t.W for t in hits):
            direct = apply_damage(cap.amount, hp, 0)
            fixed = apply_damage(FIXED_400019, direct.hp_after, 0)
            transfer = transfer_400019(fixed, shield)
            hp, shield = fixed.hp_after, transfer.shield_after
            nominal += cap.raw + fixed.amount
        self.assertEqual(nominal, sum(t.W for t in hits) + 300)
        self.assertEqual((hp, shield), (35902, 20000))
        with self.assertRaises(UnresolvedRule):
            transfer_400019(apply_damage(100, 1000, 50), 0)

    def test_f06(self):
        inputs = tuple(replace(REFERENCE, critical=flag) for flag in (True, False, True))
        traces = list(map(direct_damage, inputs))
        self.assertEqual(traces, list(map(direct_damage, deepcopy(inputs))))
        self.assertEqual([t.C for t in traces], [F("3.6"), 1, F("3.6")])
        for t, w in zip(traces, [21266.38, 5953.99, 21266.38], strict=True):
            self.assertAlmostEqual(float(t.W), w, delta=.005)

    def test_fields_and_duplicate_markers(self):
        a, d = {"ea1": "11#22", "ea3": "13#44"}, {"ea2": "4#6", "ea4": "3#7#1"}
        self.assertEqual(panel_stats(a, d, "physical"), (33, 10))
        self.assertEqual(panel_stats(a, d, "special"), (57, 11))
        self.assertEqual(double_blade_multiplier("a,summonerBuffId_1:11", "Summoner_1"), 1.5)
        self.assertEqual(double_blade_multiplier("", "Summoner_11"), 1)
        with self.assertRaises(UnresolvedRule):
            panel_stats({}, d, "special")

    def test_floor_and_modifiers(self):
        hit = replace(REFERENCE, defense=1000, defense_factor=1, defense_grade=0,
                      p0=10, b=.5, c=2, T=.25, after_grade=1)
        t = direct_damage(hit)
        self.assertEqual((t.P, t.S, t.N, t.D), (250, 2000, F("3.5"), F("49764.95")))
        self.assertEqual(direct_damage(replace(hit, heaven_sword=False)).S, 1000)

    def test_missing_and_unsupported(self):
        values = asdict(REFERENCE)
        self.assertEqual(HitInput.from_evidence(values, entity="p1"), REFERENCE)
        for key in values:
            with self.assertRaises(UnresolvedRule) as exc:
                HitInput.from_evidence({k: v for k, v in values.items() if k != key}, entity="p1")
            self.assertEqual((exc.exception.field, exc.exception.entity), (key, "p1"))
        with self.assertRaisesRegex(UnresolvedRule, "X < 1"):
            direct_damage(replace(REFERENCE, X=.95))
        with self.assertRaisesRegex(UnresolvedRule, "power order"):
            boss_400019(replace(REFERENCE, a=1, b=.2, Y=.74))
        with self.assertRaises(FrozenInstanceError):
            REFERENCE.r = 217
