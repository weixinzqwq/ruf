"""Two observed Star Dragon soul-card loadouts. Do not reapply ea* panel bonuses."""
from fractions import Fraction

from ..domain import GRADES, Unit
from ..formula.settlement import exact


# Ordered (unlocked word count : HKSource ID), as stored in pcp.soc.
CARDS = {
    "E": ("1:248", "3:103", "5:0", "3:103", "1:248"),
    "BC": ("1:309", "3:77", "5:318", "3:77", "1:309"),
}
_WORDS = {
    0: (),
    248: ((5, 2), (6, 3), (5, 3), (6, 3), (42, 1)),
    103: ((4, 2), (5, 3), (4, 4), (5, 6), (21, 1)),
    309: ((3, 2), (1, 3), (6, 3), (1, 3), (18, 1)),
    77: ((4, 2), (3, 3), (4, 3), (3, 3), (16, 1)),
    318: ((2, 2), (2, 3), (3, 4), (3, 6), (66, 1)),
}


def word_scores(profile: str) -> dict[int, int]:
    """HKHelp.getAllCardCountBuff: sum only the unlocked prefix of each slot."""
    scores = {}
    for slot in CARDS[profile]:
        count, card = map(int, slot.split(":"))
        for key, value in _WORDS[card][:count]:
            scores[key] = scores.get(key, 0) + value
    return scores


def panel_bonus(profile: str, *, base_speed: int | None = None) -> dict[str, int]:
    """Ordinary HK contributions only, for reconstructing the tenth ea* component."""
    scores = word_scores(profile)
    if scores == {4: 12, 5: 10}:
        return {"defense": 1200, "sp_defense": 1200}
    if scores == {2: 5, 3: 20, 4: 10, 66: 1}:
        if type(base_speed) is not int or base_speed < 0:
            raise ValueError("BC requires base speed from the first ea5 component")
        return {"defense": 1200, "sp_attack": 1200, "speed": 1500 + base_speed * 30 // 100}
    raise ValueError("unsupported soul-card words")


def equip(unit: Unit, profile: str = "E", *, apply_all_stats: bool = False) -> None:
    """Register one profile on a panel which already includes ordinary card stats.

    BC's optional 15% adjustment accepts an unadjusted, non-HP panel only. Once
    registered, the same loadout is a no-op, including for restored templates.
    """
    if profile not in CARDS:
        raise ValueError("unknown Star Dragon soul-card loadout")
    cards = CARDS[profile]
    if unit.cards:
        if tuple(unit.cards) != cards:
            raise ValueError("cannot replace cards without rebuilding the unit panel")
        return
    unit.cards = cards
    if apply_all_stats and profile == "BC":
        for stat in ("attack", "defense", "sp_attack", "sp_defense", "speed"):
            unit.ability_pct[stat] = unit.ability_pct.get(stat, 0) + 15


def on_entry(battle, unit: Unit) -> None:
    """HKBuff 66: each eligible entry raises seven grades, independent of skill CD."""
    if tuple(unit.cards) == CARDS["BC"]:
        battle._grades(unit, {key: 1 for key in GRADES if key != "evasion"}, "hk_66")


def modify_power(unit: Unit, modifiers: dict) -> None:
    """Apply to a fresh per-hit modifier map, never the persistent skill template."""
    if tuple(unit.cards) == CARDS["BC"]:
        modifiers["b"] = exact(modifiers.get("b", 0)) + Fraction(1, 10)
