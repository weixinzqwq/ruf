"""R02, R05, R09. Pure arithmetic only. The simulator owns state and events."""

from dataclasses import asdict, dataclass
from fractions import Fraction
from math import floor
from typing import Iterable


type Number = int | float | Fraction


class UnresolvedRule(ValueError):
    code = "UNRESOLVED_RULE"

    def __init__(self, rule_id, field, decision, affected, entity="hit"):
        self.rule_id, self.field = rule_id, field
        self.entity, self.decision, self.affected = entity, decision, affected
        super().__init__(f"{self.code} {rule_id}: {entity} {decision} {field} -> {affected}")


def exact(value: Number) -> Fraction:
    """Treat decimal literals as written instead of expanding their binary tails."""
    if isinstance(value, bool) or not isinstance(value, (int, float, Fraction)):
        raise TypeError(f"expected a number, got {value!r}")
    return Fraction(str(value)) if isinstance(value, float) else Fraction(value)


def _counts(*values: int) -> None:
    if any(type(x) is not int or x < 0 for x in values):
        raise ValueError("expected nonnegative integer balances or limits")


class Trace:
    __slots__ = ()

    def as_dict(self) -> dict:
        def encode(items):
            return {k: str(v) if isinstance(v, Fraction) else v for k, v in items}

        return asdict(self, dict_factory=encode)


@dataclass(frozen=True, slots=True)
class GradeChange(Trace):
    before: int
    requested: int
    actual: int
    after: int


def _check_grade(grade: int) -> None:
    if type(grade) is not int or not -6 <= grade <= 6:
        raise ValueError("ordinary grade must be an integer in [-6, 6]")


def change_grade(before: int, requested: int) -> GradeChange:
    _check_grade(before)
    if type(requested) is not int:
        raise ValueError("grade change must be an integer")
    after = min(6, max(-6, before + requested))
    return GradeChange(before, requested, after - before, after)


def _multiplier(grade: int, divisor: int) -> Fraction:
    _check_grade(grade)
    return Fraction(divisor + max(0, grade), divisor - min(0, grade))


def grade_multiplier(grade: int) -> Fraction:
    return _multiplier(grade, 4)


def speed(base: int, grade: int) -> int:
    _counts(base)
    return floor(base * _multiplier(grade, 3))


@dataclass(frozen=True, slots=True)
class CapTrace(Trace):
    raw: Fraction
    total: Fraction
    skill_cap: int | None
    allocated: Fraction
    hit_cap: int | None
    capped: Fraction
    amount: int


def cap_hits(raw: Iterable[Number], skill_cap: int | None = None,
             hit_cap: int | None = None) -> tuple[CapTrace, ...]:
    """One release and one actual target. Supply only landed, eligible hits."""
    _counts(*(limit for limit in (skill_cap, hit_cap) if limit is not None))
    hits = tuple(map(exact, raw))
    if any(value < 0 for value in hits):
        raise ValueError("damage cannot be negative")
    total = sum(hits, Fraction(0))
    scale = skill_cap / total if skill_cap is not None and total > skill_cap else 1
    traces = []
    for value in hits:
        allocated = value * scale
        capped = min(allocated, Fraction(hit_cap)) if hit_cap is not None else allocated
        traces.append(CapTrace(value, total, skill_cap, allocated, hit_cap, capped, floor(capped)))
    return tuple(traces)


@dataclass(frozen=True, slots=True)
class DamageTrace(Trace):
    amount: int
    hp_before: int
    shield_before: int
    prevention_before: int
    absorbed: int
    proposed: int
    lost: int
    overflow: int
    prevented: int
    hp_after: int
    shield_after: int
    prevention_after: int
    lifesteal_base: int


def apply_damage(amount: int, hp: int, shield: int, prevention: int = 0, *,
                 bypass_shield: bool = False) -> DamageTrace:
    """prevention counts eligible one-use effects preserving 1 HP on lethal damage."""
    _counts(amount, hp, shield, prevention)
    absorbed = 0 if bypass_shield else min(shield, amount)
    proposed = amount - absorbed
    prevented = int(prevention > 0 and 0 < hp <= proposed)
    lost = min(hp, proposed) - prevented
    return DamageTrace(amount, hp, shield, prevention, absorbed, proposed, lost,
                       max(0, proposed - hp), prevented, hp - lost, shield - absorbed,
                       prevention - prevented, amount)


@dataclass(frozen=True, slots=True)
class HealTrace(Trace):
    base: int
    ratio: Fraction
    requested: int
    actual: int
    hp_after: int


def lifesteal(base: int, ratio: Number, hp: int, max_hp: int) -> HealTrace:
    _counts(base, hp, max_hp)
    ratio = exact(ratio)
    if ratio < 0 or hp > max_hp:
        raise ValueError("invalid recovery ratio or HP")
    requested = base * ratio
    if requested.denominator != 1:
        raise UnresolvedRule("R05-5", "fractional recovery", "rounding", "hp_after", "attacker")
    actual = min(int(requested), max_hp - hp)
    return HealTrace(base, ratio, int(requested), actual, hp + actual)
