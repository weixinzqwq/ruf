"""Du in multi-pet singles. 5226 is the form of 5225, distinct from 5755."""
from ..domain import Effect, Rules, Unit
from . import bonuses, dragon, du_loadout, du_moves


def du(uid="du", *, optional=None, critical=0, anti_crit=0,
       profile="R11", stats=None, equipment=True, account=None):
    if stats is None:
        if profile not in ("R11", "L3", "L4") or not equipment:
            raise ValueError("provide a combat panel for this Du loadout")
        stats = du_loadout.panel(profile)
    if optional is None:
        optional = {"L3": (460077, 490018), "L4": (490018, 460077)}.get(profile, (490018, 490000))

    def make(immortal):
        unit = Unit(uid, "异界史诗·渡（不朽者）" if immortal else "异界史诗·渡",
                    form=5226 if immortal else 5225, element=49 if immortal else 48,
                    skills=du_moves.skills(immortal, optional, critical=critical, anti_crit=anti_crit),
                    passive_id=500005 if immortal else 490004, light=True,
                    energy=0, energy_max=6, entry_energy=2, end_energy=2, **stats)
        if equipment:
            du_loadout.equip(unit, profile)
        unit.ability_pct["sp_attack"] = unit.ability_pct.get("sp_attack", 0) + 11
        if profile == "L3" and not immortal:
            unit.skills = [s for s in unit.skills if s.id != 390039]
        return unit

    unit = make(False)
    unit.gear_state["mtsk"] = [1, unit.sp_attack // 4, unit.sp_attack * 5 // 2]
    unit.transformation = make(True)
    if profile in ("L3", "L4"):
        if account is None:
            account = dict(guild_attack=194 if profile == "L3" else 317)
        bonuses.equip(unit, keys=(15, 9), summoner=(3 if profile == "L3" else 9, 11),
                      book=(10, 10) if profile == "L3" else (9, 11),
                      tote=51 if profile == "L3" else 60, account=account)
    else:
        bonuses.equip(unit, "R11_5225", account=account)
    return unit


def can_arm(battle, u):
    return (u.transformation is not None and u.gear_state.get("du_round") != battle.round
            and any(u.gear_state["mtsk"][1] >= du_moves.IMMORTAL_COSTS[s.id]
                    and s.cd == 0 and s.pp != 0 for s in u.transformation.skills
                    if s.id in du_moves.IMMORTAL_COSTS))


def _swap(battle, u, reason):
    # Swap only the form-specific data. Both skill lists keep their own PP.
    alt = u.transformation
    for key in ("skills", "form", "name", "passive_id", "element"):
        value = getattr(u, key)
        setattr(u, key, getattr(alt, key))
        setattr(alt, key, value)
    battle._event("du_form", uid=u.uid, form=u.form, reason=reason)
    battle._book(u, reason)


def to_immortal(battle, side):
    u = battle.current(side)
    u.gear_state["du_round"] = battle.round
    _swap(battle, u, "500000")
    battle._extras.append((side, u.uid, "du_form"))


def restore(battle, u):
    if u.form == 5226 and u.transformation and not u.gear_state.get("body_lost"):
        _swap(battle, u, "du_return")


def can_survive(u):
    return (u.form in (5225, 5226) and u.transformation is not None
            and not u.gear_state.get("body_lost") and u.gear_state["mtsk"][1] > 0)


def survive(battle, side):
    u = battle.current(side)
    if not can_survive(u):
        return False
    _, hp, maximum = u.gear_state["mtsk"]
    battle._discard(u.uid)
    battle.pending_overflow.pop(side, None)
    u.gear_state.pop("du_armed", None)
    u.gear_state["body_lost"] = True
    u.hp, u.max_hp = hp, maximum
    if u.form == 5225:
        _swap(battle, u, "500005")
    else:
        battle._book(u, "500005")
    battle._event("du_survive", uid=u.uid, hp=hp, max_hp=maximum)
    return True


def pay(battle, u, s):
    cost = du_moves.IMMORTAL_COSTS[s.id]
    reserve = u.gear_state["mtsk"]
    if u.gear_state.get("body_lost"):
        u.hp = max(0, u.hp - cost)
        reserve[1] = u.hp
    else:
        reserve[1] -= cost
    battle._event("du_cost", uid=u.uid, skill=s.id, amount=cost, remaining=reserve[1])
    battle._book(u, "du_cost")


def on_entry(battle, unit):
    if unit.passive_id == 490004:
        if battle.round >= unit.gear_state.get("du_passive_ready", 0):
            unit.gear_state["du_passive_ready"] = battle.round + 4
            battle._grades(unit, {"sp_attack": 1, "speed": 1}, "490004")
        for key, amount in (("cbf_1232", 60), ("cbf_1005", 50), ("cbf_1176", 40), ("cbf_1322", 30)):
            battle._effect(unit, Effect(key, 999, amount=amount), "490004")
    du_loadout.on_entry(battle, unit)


def practice(seed=7, rounds=50):
    from ..core import Battle
    from .xihe import xihe
    teams = [[du()] + [dragon.partner(f"a{i}", i) for i in range(1, 6)],
             [xihe()] + [dragon.partner(f"b{i}", i) for i in range(1, 6)]]
    return Battle(teams, Rules(max_rounds=rounds, rolls=tuple(range(217, 256)),
                               content="du-xihe.singles.v1"), seed)
