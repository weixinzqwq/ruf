"""Suit 1343 in 6v6 singles. E's combat panel includes the static equipment bonuses."""

from copy import deepcopy

from ..domain import Effect, Unit


# BattleView.eqp[].eq[1] in E and BC, in charm/boots/sword/shield order.
EQUIPMENT = ("26163", "26171", "26159", "26167")
SUIT = "suit_1343_4_1"
DOMAIN = "cbf_1492"
SWORD = "cbf_1161"
DREAM = "cbf_1339"
SHIELD = "cbf_1273"


def equip(unit: Unit) -> Unit:
    """Bind the four observed LV3 pieces to a prepared combat panel."""
    if unit.form not in (5672, 5673):
        raise ValueError("suit 1343 requires the matching dragon form")
    unit.equipment = EQUIPMENT
    return unit


def equipped(unit):
    return unit.form in (5672, 5673) and tuple(unit.equipment) == EQUIPMENT


def on_entry(battle, unit):
    if equipped(unit):
        for key in (DOMAIN, SWORD, DREAM):
            battle._effect(unit, Effect(key, 999), SUIT)


def inherit(old, new):
    """Same instance, same suit. BC shows 998 remaining on these three effects."""
    if not equipped(old):
        return
    new.gear_state = deepcopy(old.gear_state)
    for key in (DOMAIN, SWORD, DREAM):
        if key in old.effects:
            new.effects[key] = deepcopy(old.effects[key])
    if SHIELD in old.effects:
        new.shield, new.shield_max = old.shield, old.shield_max


def percent(unit, key):
    bonus = unit.ability_pct.get(key, 0)
    if unit.passive_id == 330085:
        bonus += 50
    if key == "sp_attack" and "sp_attack_up" in unit.effects:
        bonus += unit.effects["sp_attack_up"].amount
    if DREAM in unit.effects:
        bonus += 50
    if key == "speed" and "speed_up" in unit.effects:
        bonus += unit.effects["speed_up"].amount or 50
    return bonus


def offensive_suit(unit):
    if unit.form in (5225, 5226):
        from . import du_loadout
        return du_loadout.equipped(unit)
    from . import xihe_loadout
    return equipped(unit) or xihe_loadout.equipped(unit)


def flat(unit, key):
    # The suit remains equipped after sacrifice, but its flat attack no longer applies.
    suit = key == "sp_attack" and unit.form != 5673 and offensive_suit(unit)
    return unit.ability_flat.get(key, 0) + (1500 if suit else 0)


def stat(unit, key):
    """Percentage bonuses share one additive term. Flat bonuses precede grades."""
    return getattr(unit, key) * (100 + percent(unit, key)) // 100 + flat(unit, key)


def immunity(battle, attacker, target, source, base):
    precision = attacker.effects.get("cbf_1232")
    chance = max(0, base - (precision.amount if precision else 0))
    blocked = battle._roll(source, chance)
    battle._event("immunity", uid=target.uid, attacker=attacker.uid, source=source,
                  chance=chance, blocked=blocked)
    return blocked


def modify_hit(unit, modifiers):
    if offensive_suit(unit) and SWORD in unit.effects:
        modifiers["penetration"] = 50


def block_first_attack(battle, attacker, target):
    """One release per enemy instance. The caller handles payment and blocked outcomes."""
    if not equipped(target) or DOMAIN not in target.effects:
        return False
    blocked = target.gear_state.setdefault("domain_blocked", [])
    if attacker.uid in blocked:
        return False
    blocked.append(attacker.uid)
    battle._book(target, DOMAIN)
    if immunity(battle, attacker, target, DOMAIN, 100):
        battle._event("star_domain", uid=target.uid, attacker=attacker.uid, source=SUIT)
        return True
    return False


def on_opponent_entry(battle, entering_side):
    """Called after an enemy switches in or fills a vacancy, never on initial entry."""
    owner = battle.current(1 - entering_side)
    if (owner is None or owner.form != 5672 or not equipped(owner)
            or owner.gear_state.get("guard_cd", 0)):
        return
    battle._grades(owner, {"defense": 1, "sp_defense": 1}, SUIT)
    amount = min(15000, stat(owner, "sp_attack") * 44 // 100)
    owner.gear_state["guard_cd"] = 2
    owner.shield = owner.shield_max = amount
    battle._effect(owner, Effect(SHIELD, 2, kind="shield", removable=False), SUIT)
    battle._event("suit_guard", uid=owner.uid, amount=amount, source=SUIT)


def tick(battle, unit):
    """The two-round cooldown and the two-round shield have separate lifetimes."""
    shield = unit.effects.get(SHIELD)
    if shield and shield.turns == 1 and shield.first_tick <= battle.round:
        unit.shield = unit.shield_max = 0
        battle._book(unit, "suit_guard_expire")
    if unit.gear_state.get("guard_cd", 0):
        unit.gear_state["guard_cd"] -= 1
        battle._book(unit, "suit_guard_cd")
