"""Single-hit calculation following doc/后端伤害计算.md §§1–4."""

from dataclasses import dataclass, fields
from fractions import Fraction
from typing import Mapping

from .settlement import Number, Trace, UnresolvedRule, exact, grade_multiplier


def panel_stats(attacker: Mapping, target: Mapping, kind: str) -> tuple[int, int]:
    """Extract base attack and defense from pre-action pmSView fields."""
    if kind not in ("physical", "special"):
        raise UnresolvedRule("R02", "attack kind", "panel selection", "D,S")
    atk, defense = ("ea1", "ea2") if kind == "physical" else ("ea3", "ea4")

    def total(panel, field, entity):
        value = panel.get(field)
        if value is None or value == "":
            raise UnresolvedRule("R02", field, "panel selection", "D,S", entity)
        return sum(int(part) for part in str(value).split("#"))

    return total(attacker, atk, "attacker"), total(target, defense, "target")


def double_blade_multiplier(st: str, st2: str) -> Fraction:
    """Two packet representations of the same effect are counted once (§6)."""
    if st is None or st2 is None:
        raise UnresolvedRule("R05", "st/st2", "double blade", "X", "attacker")
    active = "summonerBuffId_1:11" in st.split(",") or "Summoner_1" in st2.split(",")
    return Fraction(3, 2) if active else Fraction(1)


@dataclass(frozen=True, slots=True, kw_only=True)
class HitInput:
    """Resolved operands. Each sum/product is supplied once, after source deduplication."""

    level: int
    power: Number
    attack: Number
    defense: Number
    critical: bool
    r: int
    R: Number
    resistance: Number
    attack_grade: int = 0
    defense_grade: int = 0
    as_attack_grade: int | None = None
    attack_factor: Number = 1
    defense_factor: Number = 1
    before_grade: Number = 0
    after_grade: Number = 0
    heaven_sword: bool = False
    penetration: int = 0
    p0: Number = 0
    a: Number = 1
    b: Number = 0
    c: Number = 1
    cd: Number = 0
    T: Number = 0
    X: Number = 1
    Y: Number = 0
    Z: Number = 1
    resistance_delta: Number = 0
    V: Number = 1

    @classmethod
    def from_evidence(cls, values: Mapping, *, entity: str) -> "HitInput":
        """For real evidence require explicit absence as well as known values."""
        for field in fields(cls):
            key = field.name
            if key not in values or (values[key] is None and key != "as_attack_grade"):
                rule = "R04" if key in ("critical", "r", "cd") else "R03" if key in ("R", "T") else "R05"
                if key in ("attack", "defense", "attack_grade", "defense_grade", "as_attack_grade"):
                    rule = "R02"
                raise UnresolvedRule(rule, key, "direct_damage", "W", entity)
        return cls(**values)


@dataclass(frozen=True, slots=True)
class HitTrace(Trace):
    inputs: HitInput
    used_attack_grade: int
    attack_multiplier: Fraction
    defense_multiplier: Fraction
    k: Fraction
    P: Fraction
    C: Fraction
    D: Fraction
    original_defense: Fraction
    S: Fraction
    N: Fraction
    u: Fraction
    A: Fraction
    Qeff: Fraction
    W: Fraction


def direct_damage(hit: HitInput) -> HitTrace:
    if type(hit.critical) is not bool or type(hit.heaven_sword) is not bool:
        raise ValueError("critical and heaven_sword need explicit boolean values")
    if type(hit.r) is not int or hit.r < 0 or type(hit.level) is not int or hit.level <= 0:
        raise ValueError("invalid damage roll or level")
    X = exact(hit.X)
    if X < 1:
        raise UnresolvedRule("R05", "X < 1", "resistance", "Qeff,W")
    grade = hit.attack_grade
    attack_multiplier = grade_multiplier(grade)
    if hit.as_attack_grade is not None:
        grade = hit.as_attack_grade
        attack_multiplier = grade_multiplier(grade)
    defense_multiplier = grade_multiplier(hit.defense_grade)
    D = ((exact(hit.attack) * exact(hit.attack_factor) + exact(hit.before_grade))
         * attack_multiplier + exact(hit.after_grade))
    original = exact(hit.defense) * exact(hit.defense_factor) * defense_multiplier
    if type(hit.penetration) is not int or not 0 <= hit.penetration <= 100:
        raise ValueError("invalid penetration percentage")
    penetration = hit.penetration or (45 if hit.heaven_sword else 0)
    S = max(original * Fraction(100-penetration, 100), Fraction(2000)) if penetration else original
    if original <= 0 or D < 0:
        raise ValueError("invalid attack or defense")
    k = Fraction(8 * hit.level + 40, 1000)
    P = (exact(hit.power) + exact(hit.p0)) * (exact(hit.a) + exact(hit.b)) * exact(hit.c)
    C = Fraction(3, 2) + exact(hit.cd) if hit.critical else Fraction(1)
    N = exact(hit.R) * (1 + exact(hit.T))
    u = min(Fraction(1), max(Fraction(0), exact(hit.resistance) + exact(hit.resistance_delta)))
    A = X * (1 - u)
    Qeff = (A + min(A, 1) * exact(hit.Y)) * exact(hit.Z)
    W = max(Fraction(0), (k * P * C * D / S + 8) * N * Fraction(hit.r, 255) * Qeff * exact(hit.V))
    return HitTrace(hit, grade, attack_multiplier, defense_multiplier, k, P, C, D,
                    original, S, N, u, A, Qeff, W)
