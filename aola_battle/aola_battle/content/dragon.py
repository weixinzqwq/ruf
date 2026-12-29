"""Star Dragon, singles only. Skill values come from PMDataList 20261210."""
from fractions import Fraction

from ..domain import Effect, GRADES, Rules, Skill, Unit
from ..formula.settlement import exact
from .catalog import cosmic_rhythm, holy_sacrifice
from . import dragon_cards, dragon_gear, dragon_stats


def skills(star, optional, *, critical, anti_crit):
    # Slots include the visible passive. The choice mask excludes this slot.
    def attack(code, name, power, pp, element, *, priority=16, **kw):
        rate = max(0, min(100, critical + (200 if code == 330083 else 0) - anti_crit))
        return Skill(code, name, priority, pp, power=power, element=element,
                     universal=code in (330077, 320094, 410055),
                     critical=rate, special=True, **kw)

    guard = Skill(330076, "烬耀守命", 18, 2, no_repeat=True, hp_cost_pct=3, element=32, universal=True,
                  self_grade={"sp_attack": 1, "accuracy": 1, "speed": 1},
                  buff=Effect("protect", 2))
    if optional == 330077:
        attack_slot = attack(330077, "苍陨衡星", 717, None, 32, hits=2, energy=2,
                             hp_scaling=True, grade_bonus=2, combo=1, combo_on_hit=True)
    elif optional == 410055:
        attack_slot = attack(410055, "星烬映阶", 1167, 6, 25, grade_bonus=2, hp_scaling=True)
    elif optional == 320094:
        attack_slot = attack(320094, "星祸裁决", 1350, 4, 31, extra_if_healthier=True)
    else:
        raise ValueError("unknown Star Dragon attack slot")
    if star:
        return [
            attack(330083, "逆衡星规", 500, 6, 50, hits=4, hp_scaling=True),
            attack(330084, "贯星终响", 547, None, 50, hits=8, priority=109,
                   energy=5, grade_bonus=6, overflow_limit=30000),
            Skill(330085, "寂照恒宙", 0, None, element=50, passive=True),
            guard, attack_slot,
        ]
    return [
        Skill(330078, "律韵涤蔽", 18, 4, element=32, no_repeat=True,
              dispel="debuff", dispel_turns=9, dispel_count=2),
        Skill(330080, "宙域终律", 0, None, element=32, passive=True),
        guard,
        attack(330079, "御星灵契", 1507, None, 32, priority=109, energy=6,
               self_grade={key: 1 for key in GRADES if key != "evasion"},
               buff=Effect("spirit_shield", 1)),
        attack_slot, holy_sacrifice(99, None, element=32),
    ]


def star_dragon(uid="dragon", *, optional=330077, critical=0, anti_crit=0,
                equipment=True, cards="E", stats=None):
    """E's combat panel already contains its equipment and ordinary soul-card bonuses."""
    if stats is None and cards != "E":
        raise ValueError("a different card loadout requires its own combat panel")
    if stats is None and not equipment:
        raise ValueError("provide a panel without equipment bonuses")

    def make(star):
        form = 5673 if star else 5672
        spec = dragon_stats.base_panel(form, mortal=stats)
        table = skills(star, optional, critical=critical, anti_crit=anti_crit)
        unit = Unit(uid, "上古星龙·星神之躯" if star else "上古星龙·凡世之躯",
                    skills=table, form=form, element=50 if star else 32, light=True,
                    passive_id=330085 if star else 330080, cannot_switch=star,
                    energy=0, energy_max=6, entry_energy=2, end_energy=2, **spec)
        if cards:
            dragon_cards.equip(unit, cards, apply_all_stats=True)
        if equipment:
            dragon_gear.equip(unit)
        return unit
    mortal = make(False)
    cosmic_rhythm(mortal)
    mortal.transformation = make(True)
    return mortal


def on_entry(battle, unit):
    if unit.passive_id in (330080, 330085):
        for key, pct in (("cbf_1232", 50), ("cbf_1005", 40), ("cbf_1176", 30)):
            battle._effect(unit, Effect(key, 999, amount=pct), str(unit.passive_id))
        if unit.passive_id == 330085:
            battle._effect(unit, Effect("cbf_1001", 999, amount=50), "330085")


def on_idle(battle, unit):
    if unit.passive_id == 330085:
        battle._effect(unit, Effect("eternal", 1), unit.uid)


def after_use(battle, u, t, skill):
    attack = dragon_gear.stat(u, "sp_attack")
    if skill.id == 330078:
        battle._effect(u, Effect("power_up", 2, amount=min(65, attack//346)), u.uid)
        battle._effect(u, Effect("speed_up", 3), u.uid)
        random_grades(battle, u, 4, 1, skill.id)
    elif skill.id == 330076:
        random_grades(battle, u, 3, 1, skill.id)
        battle._heal(u, min(7500, attack*18//100), "guardian")
    battle._drain()


def random_grades(battle, target, count, delta, source):
    for _ in range(count):
        choices = [k for k in GRADES if target.grades[k]*delta < 6]
        if not choices:
            break
        name = choices[battle._draw("grade", len(choices))]
        battle._grades(target, {name: delta}, str(source))


def modify_hit(u, t, skill, modifiers):
    if skill.element is not None and t.element is not None and "R" not in skill.multipliers:
        modifiers["R"] = dragon_stats.effectiveness(skill.element, t.element)
    if "cbf_1005" in t.effects:
        modifiers["resistance_delta"] = (exact(modifiers.get("resistance_delta", 0))
                                         + Fraction(t.effects["cbf_1005"].amount, 100))
    if "cbf_1001" in u.effects:
        modifiers["Y"] = exact(modifiers.get("Y", 0)) + Fraction(u.effects["cbf_1001"].amount, 100)
    if t.boss and skill.id in (330083, 330084):
        modifiers["Y"] = exact(modifiers.get("Y", 0)) + 1
    if u.passive_id == 330085 and skill.universal:
        modifiers["b"] = exact(modifiers.get("b", 0)) + Fraction(1, 2)


def execute(battle, u, t):
    if t.light or t.boss or not t.hp:
        return
    if 10*t.hp < 7*dragon_gear.stat(u, "sp_attack"):
        battle._event("execute", uid=u.uid, target=t.uid)
        battle._damage(t, 999999, "star_execution")
        battle._drain()


def steal(battle, u, t):
    if "lock" in t.effects or "protect" in t.effects:
        return
    for _ in range(5 + battle._draw("suit_steal", 2)):
        key = GRADES[battle._draw("stolen_grade", len(GRADES))]
        if t.grades[key] == -6:
            continue
        battle._grades(t, {key: -1}, "suit_steal")
        battle._grades(u, {key: 1}, "suit_steal")


def first_hit(battle, u, t, skill):
    atk = dragon_gear.stat(u, "sp_attack")
    if u.uid not in battle.first_hits:
        battle.first_hits.add(u.uid)
        percent, limit = (49, 17500) if u.passive_id == 330080 else (31, 12500)
        battle._heal(u, min(limit, atk*percent//100), "first_hit_heal")
        if dragon_gear.equipped(u):
            steal(battle, u, t)
    if skill.id == 320094:
        for target in (u, t):
            battle._effect(target, Effect("strong_hit", 2), u.uid)
        random_grades(battle, t, 4, -1, skill.id)
    elif skill.id == 410055:
        random_grades(battle, u, 4, 1, skill.id)
    elif skill.id == 330083:
        random_grades(battle, t, 4, -1, skill.id)
    elif skill.id in (330079, 330084):
        battle._grades(t, {"all": -1}, str(skill.id))
    fixed = {320094: (28, 10000), 410055: (28, 10000), 330079: (56, 20000),
             330083: (20, 7500), 330084: (23, 10000)}
    if skill.id in fixed:
        percent, limit = fixed[skill.id]
        amount = min(limit, atk*percent//100)
        battle._fixed_damage(t, amount, "additional")
        if skill.id in (330083, 330084):
            battle._heal(u, amount, "drain")


def after_damage(battle, side, u, t, total):
    if u.passive_id != 330085:
        return
    enemy = 1-side
    target = next((x for x in battle.teams[enemy] if x is not t and x.hp > 0), t)
    amount = min(22500, total*44//100)
    if amount:
        if target is t:
            amount = battle._fixed_damage(target, amount, "star_echo").amount
        else:
            target.hp = max(0, target.hp - amount)
            if not target.hp:
                battle.fallen[enemy].append(target.uid)
            battle._book(target, "star_echo_bench")
        battle._event("star_echo", uid=u.uid, target=target.uid, total=total,
                      amount=amount, bench=target is not t, hp=target.hp)
        battle._drain()


def partner(uid, number):
    return Unit(uid, f"演练亚比{number}", 62000, 62000, 4200,
                [Skill(10, "演练攻击", 16, None, special=True, power=960)],
                attack=8000, defense=8000, sp_attack=12000, sp_defense=9500,
                light=True, element=39)


def practice(seed=7, rounds=50, optional=330077):
    """One real build and explicitly artificial allies/opponents for manual exercises."""
    from ..core import Battle
    from . import bonuses
    lead = bonuses.equip(star_dragon(optional=optional), "E")
    teams = [[lead] + [partner(f"a{i}", i) for i in range(1, 6)],
             [partner(f"b{i}", i) for i in range(1, 7)]]
    return Battle(teams, Rules(max_rounds=rounds, rolls=tuple(range(217, 256)),
                               content="star-dragon.singles.v1"), seed)
