"""Du 5225/5226. Single active slot per side, multi-pet PvP bonuses enabled."""
from fractions import Fraction

from ..domain import Effect, Skill
from ..formula.settlement import exact
from . import dragon, dragon_gear


IMMORTAL_COSTS = {500001: 7500, 500002: 10000, 500003: 15000, 500004: 30000}
AMMO_REDUCTION = {460075: 35.6, 460076: 45, 460077: 54}


def skills(star, optional=(490018, 490000), *, critical=0, anti_crit=0):
    def attack(code, name, power, element, pp=6, **kw):
        rate = critical + (200 if code == 490014 else 0) - anti_crit
        return Skill(code, name, 109 if pp is None else 16, pp, power=power,
                     element=element, special=True, critical=min(100, max(0, rate)), **kw)

    if star:
        return [
            attack(500001, "不朽之剑", 1000, 49),
            attack(500002, "凝魂破障", 1200, 49, grade_bonus=2),
            attack(500003, "九死何惧", 1500, 49),
            attack(500004, "永生诛绝", 2967, 49, None),
            Skill(500005, "不朽命脉", 0, None, element=49, passive=True),
        ]
    options = {
        490000: ("永生之触", 1000, 48, 6),
        460001: ("断念掣风", 1000, 47, 4),
        380001: ("神力长虹", 1333, 37, 6),
        490014: ("生死未语", 1167, 48, 6),
        490015: ("剑斩红尘念", 1300, 34, 6),
        490016: ("一剑镇岳", 500, 46, 6),
        490017: ("虚空剑影", 2400, 39, 4),
        490018: ("邪火灼心", 2000, 26, 6),
    }
    if (len(optional) != 2 or len(set(optional)) != 2
            or not set(optional) <= options.keys() | AMMO_REDUCTION.keys()
            or len(set(optional) & AMMO_REDUCTION.keys()) > 1):
        raise ValueError("expected two distinct Du optional skills")

    def choice(code):
        if code in AMMO_REDUCTION:
            grades = {"attack": 1, "sp_attack": 1}
            if code != 460075:
                grades["speed"] = 1
            return Skill(code, "子弹装填", 18, 6, element=45, universal=True,
                         self_grade=grades, buff=Effect("cbf_1394", 2, amount=1))
        return attack(code, *options[code], universal=True, grade_bonus=2 if code in (380001, 460001) else 0,
                      hp_scaling=code == 380001, hits=2 if code == 490015 else 1)

    return [
        attack(490002, "吾言皆律理", 1000, 48, multipliers={"p0": 2000}),
        Skill(490004, "异界史诗", 0, None, element=48, passive=True),
        choice(optional[0]),
        attack(490003, "破律缔命", 1000, 48, None, energy=5, multipliers={"p0": 2250}),
        choice(optional[1]),
        Skill(500000, "生命之核", 109, None, element=49),
        Skill(390039, "三尺剑魂", 0, None, element=38, passive=True),
    ]


def after_use(battle, u, s):
    if s.id in AMMO_REDUCTION:
        dragon.random_grades(battle, u, 6, 1, s.id)
        battle._effect(u, Effect("du_reduce", 1, amount=AMMO_REDUCTION[s.id]), u.uid)


def _dispel_shortest(battle, t):
    candidates = [e for e in t.effects.values() if e.kind == "buff" and e.removable and e.turns < 10]
    if candidates:
        effect = min(candidates, key=lambda e: e.turns)
        del t.effects[effect.id]
        battle._event("dispel", uid=t.uid, skill=490015, effect=effect.id,
                      turns=effect.turns, limit=9, removed=True)
        battle._book(t, "490015")


def before_roll(battle, u, t, s, segment, modifiers):
    if s.id == 490015 and segment == 1:
        _dispel_shortest(battle, t)
    elif s.id == 490017:
        swing = 2 if battle._draw("490017", 2) else -2
        modifiers["b"] = exact(modifiers.get("b", 0)) + Fraction(swing, 5)
    elif s.id == 500003:
        # Save the original band: changing HP for the high branch must not
        # activate another branch after the direct damage.
        pct = u.hp * 100 // u.max_hp
        paid = 0
        bonus = 0
        if pct <= 33:
            bonus = Fraction(67, 100)
        elif pct >= 67 and u.hp * t.max_hp > t.hp * u.max_hp:
            paid = u.hp - u.max_hp * t.hp // t.max_hp
            u.hp -= paid
            bonus = min(2, 1 + Fraction(2 * paid, u.max_hp))
        modifiers["Y"] = exact(modifiers.get("Y", 0)) + bonus
        u.gear_state["500003_band"] = [pct, paid]
        battle._book(u, "500003")


def modify_hit(u, t, s, modifiers, defense_grade):
    # The curves below are provisional, as with Star Dragon's HP modifiers.
    if s.id == 490000:
        bonus = Fraction(3 * u.hp, 4 * u.max_hp)
    elif s.id in (490017, 500002):
        bonus = Fraction(u.max_hp - u.hp, u.max_hp)
    elif s.id == 490018:
        bonus = 1
    else:
        bonus = 0
    if bonus:
        modifiers["Y"] = exact(modifiers.get("Y", 0)) + bonus
    return min(0, defense_grade) if s.id == 490014 else defense_grade


def before_direct(battle, u, t, s, segment):
    if s.id == 490016:
        lower = u.hp * t.max_hp < t.hp * u.max_hp
        u.hp -= u.hp // 10
        battle._book(u, "on_hit_cost")
        amount = min(15000, dragon_gear.stat(u, "sp_attack") * 40 // 100)
        dealt = battle._fixed_damage(t, amount * (2 if lower else 1), "additional")
        side = 0 if battle.current(0) is u else 1
        allies = [v for v in battle.teams[side] if v is not u and v.hp > 0 and not v.exile_turns]
        for ally in allies:
            battle._heal(ally, dealt.amount // len(allies), "490016")


def after_hit(battle, u, t, s, segment):
    if segment != 1:
        return
    atk = dragon_gear.stat(u, "sp_attack")
    if s.id in (490002, 380001, 490014, 490015, 490017, 490018):
        dragon.random_grades(battle, t, 4, -1, s.id)
    if s.id == 490015:
        battle._grades(t, {"sp_defense": -1, "speed": -1}, str(s.id))
    elif s.id == 490017:
        battle._effect(u, Effect("sp_attack_up", 3, amount=30), u.uid)
    elif s.id == 460001:
        battle._effect(u, Effect("speed_up", 3, amount=25), u.uid)
        dragon.random_grades(battle, u, 4, 1, s.id)
    elif s.id == 490000:
        dragon.random_grades(battle, u, 3, 1, s.id)
    elif s.id == 490003:
        battle._grades(u, {"all": 1}, str(s.id))

    if s.id == 490002:
        amount = min(15000 * 100, atk * 36) * (2 * u.max_hp - u.hp) // (100 * u.max_hp)
    elif s.id == 490003:
        amount = min(20000, atk * 60 // 100)
        reserve = u.gear_state["mtsk"]
        reserve[1] = min(reserve[2], reserve[1] + amount * 30 // 100)
        battle._book(u, "490003")
    elif s.id == 490000:
        amount = min(10000, atk * 28 // 100)
    elif s.id in (460001, 380001, 490014):
        amount = min(12500, atk * 33 // 100)
    elif s.id == 490015:
        amount = min(17500, atk * 44 // 100)
    elif s.id == 490018:
        # L4 30213: the two sides apply their own resistance to the same capped base.
        amount = min(10000, u.hp // 5)
        battle._fixed_damage(u, amount, "490018_self")
    elif s.id == 500001 and u.hp < t.hp:
        amount = min(15000, atk * 25 // 100)
    elif s.id == 500004:
        # L3 10498 and L4 36381 list direct damage, suit drain, then burst damage.
        amount = min(20000, atk * 60 // 100)
    else:
        return
    battle._fixed_damage(t, amount, "additional")


def after_attack(battle, action, u, t, s, total, overflow):
    from .du import can_survive
    killed = not t.hp and not t.revive and not can_survive(t)
    if s.id == 490018:
        battle._fixed_damage(t, min(10000, (t.max_hp - t.hp) // 5), "490018")
    elif s.id == 500003:
        pct, paid = u.gear_state.pop("500003_band")
        battle._book(u, "500003")
        if pct <= 33 and overflow and killed:
            battle.pending_overflow[1-action.side] = (u.uid, min(50000, overflow))
        elif 34 <= pct <= 66 and not t.boss and 0 < t.hp * 5 < t.max_hp:
            battle._event("execute", uid=u.uid, target=t.uid, skill=s.id)
            battle._damage(t, 999999, "burst_execution")
        elif paid and killed:
            battle._heal(u, paid, "500003")
    elif s.id == 500004 and killed:
        key = (u.uid, s.id)
        if battle.counters.get(key, 0) < 5:
            battle.counters[key] = battle.counters.get(key, 0) + 1
            battle._enqueue(action.side, action.command, "combo", action.depth + 1)
