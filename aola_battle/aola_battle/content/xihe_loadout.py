"""5939 in singles. Keep observed ea* components separate from in-battle modifiers."""
from fractions import Fraction

from ..domain import GRADES, Effect, Unit
from ..formula.settlement import exact
from .dragon_gear import DREAM, SWORD


EQUIPMENT = ("30259", "30267", "30255", "30263")
SUIT = "suit_1599_4_1"
SIPHON = "cbf_1515"
CARDS = {
    "R11": ("1:0", "3:0", "5:0", "3:0", "1:0"),
    "BC": ("1:246", "3:286", "5:322", "3:286", "1:246"),
}
_COMMON = ((5, 2), (2, 3), (5, 3), (2, 3), (33, 1))
_WORDS = {0: (), 246: _COMMON, 286: _COMMON,
          322: ((4, 2), (4, 3), (5, 3), (5, 3), (66, 1))}


def panel() -> dict[str, int]:
    """R11 2304 ea1..5 and 2401 max HP, before the first entry cost."""
    return dict(hp=80776, max_hp=80776, level=100, attack=1609, defense=6281,
                sp_attack=14923, sp_defense=4595, speed=5858)


def word_scores(profile: str) -> dict[int, int]:
    scores = {}
    for slot in CARDS[profile]:
        count, card = map(int, slot.split(":"))
        for key, value in _WORDS[card][:count]:
            scores[key] = scores.get(key, 0) + value
    return scores


def panel_bonus(profile: str, *, base_sp_defense: int | None = None) -> dict[str, int]:
    """Static card component for panel reconstruction, never added to a full panel."""
    scores = word_scores(profile)
    if not scores:
        return {}
    if scores != {2: 6, 4: 5, 5: 20, 66: 1}:
        raise ValueError("unsupported Xihe soul-card words")
    if type(base_sp_defense) is not int or base_sp_defense < 0:
        raise ValueError("BC requires the first ea4 component")
    return dict(sp_attack=1200, defense=600, sp_defense=1500 + base_sp_defense * 30 // 100)


def equip(unit: Unit, profile: str = "R11") -> Unit:
    """Bind IDs once. BC needs a prepared panel without the dynamic HK66 bonus."""
    if unit.form != 5939 or profile not in CARDS:
        raise ValueError("expected Xihe 5939 and a known loadout")
    if unit.equipment and not equipped(unit):
        raise ValueError("cannot replace equipment without rebuilding the panel")
    if unit.cards and tuple(unit.cards) != CARDS[profile]:
        raise ValueError("cannot replace cards without rebuilding the panel")
    unit.equipment = EQUIPMENT
    if not unit.cards:
        unit.cards = CARDS[profile]
        if profile == "BC":
            for key in ("attack", "defense", "sp_attack", "sp_defense", "speed"):
                unit.ability_pct[key] = unit.ability_pct.get(key, 0) + 15
    return unit


def equipped(unit: Unit) -> bool:
    return unit.form == 5939 and tuple(unit.equipment) == EQUIPMENT


def modify_power(unit: Unit, modifiers: dict) -> None:
    if tuple(unit.cards) == CARDS["BC"]:
        modifiers["b"] = exact(modifiers.get("b", 0)) + Fraction(1, 10)


def on_entry(battle, unit: Unit, side: int, source: str) -> None:
    if tuple(unit.cards) == CARDS["BC"]:
        battle._grades(unit, {k: 1 for k in GRADES if k != "evasion"}, "hk_66")
    if not equipped(unit):
        return
    for key in (DREAM, SWORD, SIPHON):
        battle._effect(unit, Effect(key, 999), SUIT)
    if source not in ("initial", "switch", "replacement"):
        return
    if battle.round < unit.gear_state.get("xihe_ready_round", 0):
        return
    unit.gear_state["xihe_ready_round"] = battle.round + 4
    battle._book(unit, "xihe_suit_cd")
    if source == "initial":
        battle._grades(unit, {"speed": 1}, SUIT)
        battle._effect(unit, Effect("speed_up", 1, amount=43), SUIT)
        battle._effect(unit, Effect("fate", 2), SUIT)
    else:
        # R11: 71246 * 3% * 70% floors to 1496 only after resistance.
        resistance = unit.effects.get("cbf_1176")
        rate = 100 - resistance.amount if resistance else 100
        battle._damage(unit, unit.hp * 3 * rate // 10000, SUIT)
        stats = ("attack", "defense", "sp_attack", "sp_defense", "accuracy", "speed")
        battle._grades(unit, dict.fromkeys(stats, 1), SUIT)
        battle._extras.append((side, unit.uid, "entry"))
