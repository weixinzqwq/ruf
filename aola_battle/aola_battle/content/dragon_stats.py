"""Observed form 5672 and conditional single-type matchups for this loadout."""
from fractions import Fraction

from ..formula import UnresolvedRule


def base_panel(form: int, *, mortal: dict[str, int] | None = None) -> dict[str, int]:
    """Before percentage effects. Only E's observed loadout has a confirmed star base."""
    if form not in (5672, 5673):
        raise ValueError("expected 5672 or 5673")
    if mortal is not None:
        return dict(mortal)
    return dict(
        hp=73517, max_hp=73517, level=100,
        attack=1609, defense=7847, sp_attack=15040 + 5 if form == 5673 else 15047,
        sp_defense=6198, speed=5484,
    )


def panel(form: int, *, mortal: dict[str, int] | None = None) -> dict[str, int]:
    """Preview with transformation alone. HP is overwritten at sacrifice."""
    stats = base_panel(form, mortal=mortal)
    if form == 5673:
        for key in ("attack", "defense", "sp_attack", "sp_defense", "speed"):
            stats[key] = stats[key] * 3 // 2
    return stats


# PMAttDef rows are skill elements, columns are defending elements. Form 5673
# has a distinct row and column. Inverting a numeric multiplier gives wrong ties.
# Each group lists weak, strong and super opponents. Empty entries are neutral.
_ATTACK = {
    25: ((24, 32, 33, 47, 53), (30, 38, 49, 50), (26,)),
    26: ((25, 32, 47, 49), (31, 37, 48, 50), (24, 53)),
    31: ((30, 49, 51), (23, 27, 41, 46), (29,)),
    32: ((31, 33, 35, 44, 46, 52), (41, 43), (34,)),
    34: ((32, 48), (24, 26, 44, 53), (33, 50)),
    37: ((25, 38, 40, 43, 46, 52), (34, 36, 44), (39,)),
    38: ((26, 39, 45), (27, 33), (37,)),
    39: ((30, 37, 39, 43), (26, 31, 42, 45), (38,)),
    43: ((24, 36, 41, 44, 52, 53), (30, 34, 35), (42,)),
    46: ((36, 38, 40, 47), (30, 33, 41), (45,)),
    47: ((33, 37, 41, 45), (24, 39, 43, 53), (46,)),
    48: ((24, 27, 30, 49, 53), (31, 40, 43), (44,)),
    49: ((29, 34, 43, 44, 50), (32, 35, 42, 51, 52), (48,)),
    50: ((34, 41, 43), (31, 35, 44, 46), (33,)),
}
_DEFENSE = {
    32: ((24, 25, 26, 34, 45, 53), (23, 42, 49), (33, 52)),
    38: ((30, 36, 37, 46), (25, 28, 40, 44), (39,)),
    48: ((29, 34, 41, 44), (23, 26, 42, 51, 52), (49,)),
    49: ((24, 26, 31, 48, 53), (25, 30), (44,)),
    50: ((23, 33, 42, 49), (24, 25, 26, 45, 53), (34,)),
}
_HALF = Fraction(1, 2)
_STAMPED = {_HALF: Fraction(7, 10), 1: Fraction(1), 2: Fraction(14, 5), 3: Fraction(19, 5)}


def base_effectiveness(skill_element: int, target_element: int) -> Fraction:
    """Single-element static relation, without stamp or added bonuses."""
    if any(type(v) is not int or not 0 <= v <= 53 for v in (skill_element, target_element)):
        raise UnresolvedRule("R03", "unknown element", "relation", "R")
    if skill_element in _ATTACK:
        if target_element < 23:
            return Fraction(2)
        groups, other = _ATTACK[skill_element], target_element
    elif target_element in _DEFENSE:
        if skill_element < 23:
            return _HALF
        groups, other = _DEFENSE[target_element], skill_element
    else:
        raise UnresolvedRule("R03", "unmapped matchup", "relation", "R")
    for group, ratio in zip(groups, (_HALF, 2, 3)):
        if other in group:
            return Fraction(ratio)
    return Fraction(1)


def effectiveness(skill_element: int, target_element: int) -> Fraction:
    """Conditional R for the observed stamp_0.8 × 8 profile, excluding T."""
    return _STAMPED[base_effectiveness(skill_element, target_element)]
