"""Du, 6v6 singles. The R11 panel includes the static equipment values."""
from fractions import Fraction

from ..domain import Effect, GRADES, Unit
from ..formula.settlement import exact
from . import dragon_gear


# BattleView.eqp[].eq[1], ordered sword/charm/shield/boots.
EQUIPMENT = ("18159", "18163", "18167", "18171")
SUIT = "suit_843_4_1"
CARDS = {
    "R11": ("1:0", "3:0", "5:0", "3:0", "1:0"),
    "L3": ("1:206", "3:104", "5:322", "3:103", "1:206"),
    "L4": ("1:206", "3:103", "5:322", "3:104", "1:206"),
    "HK66": ("1:52", "3:238", "5:322", "3:225", "1:54"),
}
_WORDS = {
    0: (), 52: ((4, 1),), 54: ((6, 1),),
    206: ((4, 3), (5, 3), (4, 3), (5, 4), (46, 1)),
    238: ((5, 2), (4, 3), (5, 4), (4, 6), (21, 1)),
    322: ((4, 2), (4, 3), (5, 3), (5, 3), (66, 1)),
    225: ((4, 2), (5, 3), (4, 4), (5, 6), (21, 1)),
}
_WORDS[103] = _WORDS[225]
_WORDS[104] = _WORDS[238]
_ALL_STATS = (CARDS["L3"], CARDS["L4"], CARDS["HK66"])


def panel(profile="R11") -> dict[str, int]:
    """Battle ea1..5 and maximum HP. No entry grades or dynamic bonuses."""
    hp, *stats = {
        "R11": (76668, 1798, 5685, 15837, 5356, 6297),
        "L3": (79370, 1801, 9390, 19181, 6873, 6358),
        "L4": (89219, 1835, 9163, 18182, 6746, 6246),
    }[profile]
    return dict(hp=hp, max_hp=hp, level=100, **dict(zip(GRADES[:5], stats, strict=True)))


def word_scores(profile: str) -> dict[int, int]:
    scores = {}
    for slot in CARDS[profile]:
        count, card = map(int, slot.split(":"))
        for key, value in _WORDS[card][:count]:
            scores[key] = scores.get(key, 0) + value
    return scores


def panel_bonus(profile: str, *, base_defense=None, base_sp_defense=None) -> dict[str, int]:
    """Static tenth ea* components only, already present on a prepared panel."""
    scores = word_scores(profile)
    if not scores:
        return {}
    if any(type(v) is not int or v < 0 for v in (base_defense, base_sp_defense)):
        raise ValueError("HK66 requires base defense and special defense")
    if scores == {4: 20, 5: 15, 66: 1}:
        return dict(defense=1500 + base_defense * 30 // 100, sp_defense=1200 + base_sp_defense // 5)
    if scores == {4: 15, 5: 15, 6: 1, 66: 1}:
        return dict(hp=400, defense=1200 + base_defense // 5, sp_defense=1200 + base_sp_defense // 5)
    raise ValueError("unsupported Du soul-card words")


def equipped(unit: Unit) -> bool:
    return unit.form in (5225, 5226) and tuple(unit.equipment) == EQUIPMENT


def equip(unit: Unit, profile: str = "R11") -> Unit:
    if unit.form not in (5225, 5226) or profile not in CARDS:
        raise ValueError("expected Du 5225/5226 and a known loadout")
    if unit.equipment and not equipped(unit):
        raise ValueError("cannot replace equipment without rebuilding the panel")
    if unit.cards and tuple(unit.cards) != CARDS[profile]:
        raise ValueError("cannot replace cards without rebuilding the panel")
    unit.equipment = EQUIPMENT
    if not unit.cards:
        unit.cards = CARDS[profile]
        if unit.cards in _ALL_STATS:
            for key in ("attack", "defense", "sp_attack", "sp_defense", "speed"):
                unit.ability_pct[key] = unit.ability_pct.get(key, 0) + 15
    return unit


def modify_power(unit: Unit, modifiers: dict) -> None:
    if tuple(unit.cards) in _ALL_STATS:
        modifiers["b"] = exact(modifiers.get("b", 0)) + Fraction(1, 10)


def on_entry(battle, unit: Unit) -> None:
    if tuple(unit.cards) in _ALL_STATS:
        battle._grades(unit, {key: 1 for key in GRADES if key != "evasion"}, "hk_66")
    if equipped(unit):
        for key in (dragon_gear.DREAM, dragon_gear.SWORD):
            battle._effect(unit, Effect(key, 999), SUIT)


def on_opponent_entry(battle, entering_side: int, source: str) -> None:
    side = 1 - entering_side
    owner = battle.current(side)
    if not owner or not equipped(owner) or source not in ("switch", "replacement"):
        return
    if battle.round < owner.gear_state.get("du_suit_ready", 0):
        return
    owner.gear_state["du_suit_ready"] = battle.round + 4
    battle._book(owner, "du_suit_cd")
    battle._extras.append((side, owner.uid, "du_suit"))


def absorb_fixed_shield(battle, unit: Unit, amount: int) -> int:
    """Spend only on fixed damage, before the ordinary shield."""
    shield = unit.gear_state.get("fixed_shield", 0)
    absorbed = min(shield, amount)
    if absorbed:
        unit.gear_state["fixed_shield"] = shield - absorbed
        battle._book(unit, "fixed_shield")
        battle._event("fixed_shield", uid=unit.uid, absorbed=absorbed, remaining=shield - absorbed)
        if shield == absorbed:
            battle._emit(unit, "break")
    return amount - absorbed


def on_attack_hit(battle, unit: Unit, target: Unit) -> None:
    """Suit 843, once per landed attack release, never per individual hit."""
    if not equipped(unit):
        return
    attack = dragon_gear.stat(unit, "sp_attack")
    cap = min(20000, attack // 2)
    normal = min(cap, target.shield)
    fixed = min(cap, target.gear_state.get("fixed_shield", 0))
    if normal:
        target.shield -= normal
        unit.shield = unit.shield_max = normal
        if not target.shield:
            battle._emit(target, "break")
    if fixed:
        target.gear_state["fixed_shield"] -= fixed
        unit.gear_state["fixed_shield"] = unit.gear_state["fixed_shield_max"] = fixed
        if not target.gear_state["fixed_shield"]:
            battle._emit(target, "break")
    if normal or fixed:
        battle._book(target, "du_shield_drain")
        battle._book(unit, "du_shield_drain")
    # 2411 reports the full drain even when the preceding direct hit reached zero.
    drained = battle._fixed_damage(target, min(15000, attack // 4), SUIT).amount
    battle._heal(unit, drained, SUIT)
    battle._event("du_drain", uid=unit.uid, target=target.uid, shield=normal,
                  fixed_shield=fixed, hp=drained)
