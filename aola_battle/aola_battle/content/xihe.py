"""5939, 6v6 singles. PMDataList 20261210, R11 active skill order."""
from fractions import Fraction

from ..domain import Effect, GRADES, Rules, Skill, Unit
from ..formula.settlement import exact
from . import dragon, dragon_gear, xihe_loadout

PASSIVE = 390114
EXILE = 390115
HEAL = "cbf_1514"
TRACK = "cbf_1557"


def xihe(uid="xihe", *, optional=(320142, 440133), critical=0, anti_crit=0,
         profile="R11", stats=None, account=None):
    from . import bonuses
    if profile != "R11" and stats is None:
        raise ValueError("provide the combat panel for this Xihe loadout")

    def attack(code, name, element, power, *, burst=False, **kw):
        rate = critical + (200 if code == 390111 else 0) - anti_crit
        return Skill(code, name, 109 if burst else 16, None if burst else 6, power=power,
                     element=element, special=True, critical=min(100, max(0, rate)), **kw)

    options = {
        320142: attack(320142, "流云叠影", 31, 1000, combo=1, combo_on_hit=True),
        440133: attack(440133, "曦光逆刻", 43, 1333, grade_bonus=2, hp_scaling=True),
        390110: Skill(390110, "曜月庇护", 18, 4, element=38, no_repeat=True, buff=Effect("protect", 2)),
        390112: Skill(390112, "月映千象", 18, 4, element=38,
                      self_grade=dict(sp_attack=1, defense=1, sp_defense=1, speed=1)),
    }
    if len(optional) != 2 or len(set(optional)) != 2 or not set(optional) <= options.keys():
        raise ValueError("expected two distinct Xihe optional skills")
    skills = [
        attack(390111, "参商错刃", 38, 1600),
        Skill(PASSIVE, "星晷长明", 0, None, element=38, passive=True),
        options[optional[0]],
        attack(390113, "万时归序", 38, 2507, burst=True, energy=5, grade_bonus=3),
        options[optional[1]],
        Skill(EXILE, "晷界逐离", 109, None, element=38, uses_left=1),
    ]
    unit = Unit(uid, "羲和", skills=skills, form=5939, light=True, element=38,
                energy=0, energy_max=6, entry_energy=2, end_energy=2, passive_id=PASSIVE,
                **(xihe_loadout.panel() if stats is None else stats))
    xihe_loadout.equip(unit, profile)
    bonuses.equip(unit, "R11" if profile == "R11" else "BC_XIHE", account=account)
    return unit


def on_entry(battle, u, side, source):
    for key, pct in (("cbf_1232", 50), ("cbf_1005", 40), ("cbf_1176", 30), (HEAL, 52)):
        battle._effect(u, Effect(key, 999, amount=pct), str(PASSIVE))
    # With a single occupied ally slot, this unit always wins the allied comparison.
    if battle.round >= u.gear_state.get("passive_ready_round", 0):
        u.gear_state["passive_ready_round"] = battle.round + 4
        battle._grades(u, {k: 1 for k in GRADES if k not in ("speed", "evasion")}, str(PASSIVE))
        battle._effect(u, Effect("eternal", 2), str(PASSIVE))
    xihe_loadout.on_entry(battle, u, side, source)
    if xihe_loadout.equipped(u) and u.entries == 1 and source != "revive":
        battle.pending_tracks[1-side] = Effect(TRACK, 999, kind="mark", source=u.uid, amount=12)
        if battle.current(1-side):
            transfer_track(battle, 1-side, battle.current(1-side))


def transfer_track(battle, side, u):
    mark = battle.pending_tracks.pop(side, None)
    if mark:
        battle._effect(u, mark, mark.source)
        battle._event("track", uid=u.uid, layers=mark.amount, source="entry")


def reduce_track(battle, side, source):
    u = battle.current(side)
    mark = u.effects[TRACK]
    mark.amount -= 1
    battle._event("track", uid=u.uid, layers=mark.amount, source=source)
    if not mark.amount:
        del u.effects[TRACK]
        battle._damage(u, max(0, u.hp), "track", bypass_shield=True)
        while battle.fallen[1-side]:
            uid = battle.fallen[1-side].pop()
            ally = next(x for x in battle.teams[1-side] if x.uid == uid)
            if not ally.hp and not ally.exile_turns:
                ally.hp = max(1, ally.max_hp//2)
                battle._event("recall", uid=uid, hp=ally.hp)
                battle._book(ally, "recall")
                break
    battle._book(u, "track")


def can_exile(battle):
    return all(sum(x.hp > 0 for x in team) > 1 for team in battle.teams)


def entry_defenses(u):
    # Only the form change alters entry values. Keys, dream and grades do not.
    if u.form == 5673:
        return u.defense*3//2 + u.sp_defense*3//2
    return u.defense + u.sp_defense


def exile(battle):
    living = [[x for x in team if x.hp] for team in battle.teams]
    if min(map(len, living)) < 2:
        return False
    for side in battle.entry_order:
        target = max(living[side], key=entry_defenses)
        if target is battle.current(side):
            battle._leave(side, "exile")
        target.gear_state["exile_hp"] = target.hp
        target.hp = 0
        target.exile_turns = 3
        battle._event("exile", uid=target.uid, hp=0, turns=3)
        battle._book(target, "exile")
    return True


def tick_exile(battle, u):
    u.exile_turns -= 1
    if not u.exile_turns:
        u.hp = u.gear_state.pop("exile_hp")
        battle._event("return", uid=u.uid, hp=u.hp, turns=0)
    else:
        battle._event("exile_tick", uid=u.uid, hp=0, turns=u.exile_turns)
    battle._book(u, "exile_tick")


def modify_hit(u, t, s, modifiers, defense_grade):
    xihe_loadout.modify_power(u, modifiers)
    if s.id == 320142:
        modifiers["Y"] = exact(modifiers.get("Y", 0)) + Fraction(t.max_hp - t.hp, t.max_hp)
    return min(0, defense_grade) if s.id == 390111 else defense_grade


def before_direct(battle, u, t, s):
    # R11 and X list the additional HP change before 390111's direct hit.
    if s.id == 390111:
        battle._fixed_damage(t, min(17500, dragon_gear.stat(u, "sp_attack")*48//100), "additional")


def first_hit(battle, u, t, s):
    atk = dragon_gear.stat(u, "sp_attack")
    if u.uid not in battle.first_hits:
        battle.first_hits.add(u.uid)
        if HEAL in u.effects:
            battle._heal(u, min(20000, atk*52//100), "first_hit_heal")
        if xihe_loadout.SIPHON in u.effects:
            dragon.steal(battle, u, t)
    if s.id == 390111:
        dragon.random_grades(battle, t, 4, -1, s.id)
        return
    if s.id == 390113:
        battle._grades(u, {"all": 1}, str(s.id))
    elif s.id in (320142, 440133):
        dragon.random_grades(battle, u, 2 if s.id == 320142 else 4, 1, s.id)
    pct, cap = {390113: (53, 20000),
                320142: (17, 7500), 440133: (33, 12500)}[s.id]
    battle._fixed_damage(t, min(cap, atk*pct//100), "additional")
    if s.id == 390113 and not t.boss and 0 < t.hp*5 < t.max_hp:
        battle._event("execute", uid=u.uid, target=t.uid, skill=s.id)
        battle._damage(t, 999999, "burst_execution")


def after_use(battle, u, t, s):
    attack = dragon_gear.stat(u, "sp_attack")
    if s.id == 390110:
        battle._heal(u, min(10000, (u.max_hp-u.hp)*15//100), "lost_hp")
        dragon.random_grades(battle, u, 3, 1, s.id)
        battle._heal(u, min(10000, attack*22//100), "protection")
    elif s.id == 390112:
        battle._effect(u, Effect("power_up", 2, amount=min(50, attack//450)), u.uid)
        dragon.random_grades(battle, t, 4, -1, s.id)
        battle._fixed_damage(t, min(17500, attack*33//100), "moon")
    battle._drain()


def practice(seed=7, rounds=50, optional=330077):
    """One logged build per side. Remaining slots are explicit practice units."""
    from ..core import Battle
    from . import bonuses
    star = dragon.star_dragon(optional=optional)
    bonuses.equip(star, "E")
    teams = [[xihe()] + [dragon.partner(f"a{i}", i) for i in range(1, 6)],
             [star] + [dragon.partner(f"b{i}", i) for i in range(1, 6)]]
    return Battle(teams, Rules(max_rounds=rounds, rolls=tuple(range(217, 256)),
                               content="xihe-dragon.singles.v1"), seed)
