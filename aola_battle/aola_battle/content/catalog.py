"""Narrow rule fragments. These are not complete live roster declarations."""
from ..domain import Skill, Unit
from ..formula import UnresolvedRule


def holy_sacrifice(priority, pp, **costs):
    return Skill(330082, "宸星圣祭", priority, pp, transform=True, uses_left=1, **costs)


def cosmic_rhythm(unit: Unit):
    """330080 single-mode passive, applied to an uninitialized unit."""
    unit.energy = 0
    unit.entry_energy = unit.end_energy = 2
    unit.entry_grades = {"sp_attack": 1, "defense": 1, "sp_defense": 1, "speed": 1}
    unit.end_grades = unit.entry_grades.copy()


def boss_strike(priority, pp, hits, *, multipliers, critical, accuracy):
    """400019: resolved boss fixture. Caller supplies hit count and other modifiers."""
    modifiers = dict(multipliers)
    if modifiers.get("b"):
        raise UnresolvedRule("R05", "400019 with additive power", "power order", "P,W")
    modifiers["a"] = 2 * modifiers.get("a", 1)
    modifiers["Y"] = 1 + modifiers.get("Y", 0)
    return Skill(400019, "万妖百斩", priority, pp, power=40, special=True, hits=hits,
                 accuracy=accuracy, critical=critical, multipliers=modifiers, fixed=100,
                 convert_to_shield=True, shield_cap=20_000)
