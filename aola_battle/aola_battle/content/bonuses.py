"""Combat-only bonuses. Packet panels already include static stats and initial HP."""
from copy import deepcopy

from ..domain import Effect, Unit
from ..formula.settlement import exact


# CrystalKeyData. Team keys apply across the entire roster.
TEAM_KEYS = {3: ("sp_attack", 3), 4: ("attack", 3), 5: ("defense", 5), 6: ("sp_defense", 5)}
PERSONAL_KEYS = {
    7: {"attack": 10}, 8: {"sp_attack": 10}, 9: {"defense": 15}, 10: {"sp_defense": 15},
    11: {"attack": 6, "defense": 6}, 12: {"attack": 6, "sp_defense": 6},
    13: {"sp_attack": 6, "sp_defense": 6}, 14: {"sp_attack": 6, "defense": 6},
    18: {"attack": 15}, 19: {"attack": 7, "defense": 7}, 20: {"sp_attack": 15},
    21: {"sp_attack": 7, "sp_defense": 7}, 22: {"attack": 15},
}
DOUBLE_EDGE = (25, 30, 32, 34, 36, 38, 40, 42, 44, 46, 48, 50)
EXAMPLE_ACCOUNT = dict(guild_attack=317, trainer_attack=2000, trainer_final_pct=6,
                       tree_crit_pct=10, tree_damage_pct=5)
# st tags of the holder, plus team-wide sources from other observed slots.
PROFILES = {
    "E": dict(keys=[10, 16], summoner=[3, 11], book=[9, 9], hp_flat=[642, 4500]),
    "BC": dict(keys=[8, 9], team_keys=[5, 6], summoner=[2, 11], book=[9, 11.5], tote=31),
    "BC_XIHE": dict(keys=[5, 6], summoner=[2, 11], book=[9, 11.5], tote=37),
    "R11": dict(keys=[16, 1], team_keys=[3], book=[9, 11.5], tote=31, hp_flat=[860, 4500]),
    "R11_5225": dict(keys=[16, 1], summoner=[1, 11], book=[9, 9], hp_flat=[642, 4500]),
    "D": dict(keys=[13], summoner=[1, 11], book=[9, 9], tote=41),
}


def rebuild_hp(base_hp, *, book_pct=0, panel_flat=0, combat_flat=0, life_key=False, giant_pct=0):
    """Return (pre-entry s0, combat s0) from sum(ea0) of a full-HP unit."""
    panel = base_hp + base_hp * exact(book_pct) // 100 + panel_flat
    combat = panel + combat_flat + (base_hp // 10 if life_key else 0)
    return panel, combat + base_hp * giant_pct // 100


def equip(unit: Unit, profile=None, *, keys=(), summoner=None, book=None, account=None,
          hp_included=True, hp_flat=None, tote=None) -> Unit:
    """Bind a named panel or explicit combat tags before creating the battle."""
    if unit.bonuses.get("applied"):
        raise ValueError("cannot change bonuses on a resolved combat panel")
    if profile is not None:
        if profile not in PROFILES or keys or summoner or book or tote:
            raise ValueError("select one named bonus profile or provide explicit bonuses")
        spec = deepcopy(PROFILES[profile])
        spec["profile"] = profile
        if account is None:
            account = EXAMPLE_ACCOUNT
    else:
        spec = {"keys": list(keys)}
        if summoner:
            spec["summoner"] = list(summoner)
        if book:
            spec["book"] = list(book)
        if tote:
            spec["tote"] = tote
    if account is not None:
        if account.keys() - EXAMPLE_ACCOUNT.keys():
            raise ValueError("unknown account field")
        spec["account"] = dict(account)
    if (len(spec["keys"]) != len(set(spec["keys"]))
            or any(type(k) is not int or k not in range(1, 23) for k in spec["keys"])):
        raise ValueError("invalid crystal keys")
    if "summoner" in spec:
        code, level = spec["summoner"]
        if (type(code) is not int or type(level) is not int
                or code not in range(10) or level not in range(12)):
            raise ValueError("unsupported summoner or level")
    if spec.get("tote") not in (None, 31, 37, 41, 51, 60):
        raise ValueError("unsupported tote")
    if hp_flat is not None:
        spec["hp_flat"] = list(hp_flat)
    if not hp_included and unit.hp != unit.max_hp:
        raise ValueError("HP reconstruction requires a full-HP base panel")
    spec["hp_included"] = hp_included
    unit.bonuses = spec
    if unit.transformation:
        unit.transformation.bonuses = deepcopy(spec)
    return unit


def apply_team(team):
    """Resolve team-wide sources once, also preparing any transformation templates."""
    if not any(u.bonuses for u in team):
        return
    auras = {k for u in team for field in ("keys", "team_keys")
             for k in u.bonuses.get(field, ()) if k in TEAM_KEYS}
    shared = {}
    for member in team:
        for field in ("summoner", "account", "book", "hp_flat"):
            if field in member.bonuses:
                val = member.bonuses[field]
                if field in shared and shared[field] != val:
                    raise ValueError(f"conflicting team {field}")
                shared[field] = val
    for member in team:
        for unit in (member, member.transformation):
            if unit is None or unit.bonuses.get("applied"):
                continue
            spec = unit.bonuses
            spec.update(deepcopy(shared))
            spec["applied"] = True
            spec["team_keys"] = sorted(auras)
            for key in sorted(auras):
                stat, value = TEAM_KEYS[key]
                unit.ability_pct[stat] = unit.ability_pct.get(stat, 0) + value
            for key in spec.get("keys", ()):
                for stat, value in PERSONAL_KEYS.get(key, {}).items():
                    unit.ability_pct[stat] = unit.ability_pct.get(stat, 0) + value
            account = spec.get("account", {})
            flat = account.get("guild_attack", 0) + account.get("trainer_attack", 0)
            # Star form loses guild and trainer attack, but retains damage modifiers.
            if flat and unit.form != 5673:
                for stat in ("attack", "sp_attack"):
                    unit.ability_flat[stat] = unit.ability_flat.get(stat, 0) + flat
            if not spec.get("hp_included", True):
                panel, combat = spec.get("hp_flat", (0, 0))
                code, level = spec.get("summoner", (None, 0))
                if code == 2:
                    spec["giant_gain"] = unit.max_hp * (level + 4) // 100
                _, unit.max_hp = rebuild_hp(
                    unit.max_hp, book_pct=spec.get("book", [0])[0] if unit.light else 0,
                    panel_flat=panel, combat_flat=combat, life_key=15 in spec.get("keys", ()),
                    giant_pct=level + 4 if code == 2 else 0)
                unit.hp = unit.max_hp


def _counter(battle, side, trigger):
    """Return whether the other side negated this particular summoner trigger."""
    other = 1 - side
    holder = battle.current(other)
    if holder is None:
        # Before the first entry the lead is already known. A later vacancy
        # must not award stacks to a fainted or benched former lead.
        holder = battle.teams[other][0]
        if holder.entries:
            return False
    code, level = holder.bonuses.get("summoner", (None, 0))
    if code != 9:
        return False
    blocked = battle._roll("summoner_9", 50)
    stacks = holder.gear_state.get("counter_stacks", 0)
    if blocked and stacks < 3:
        stacks += 1
        holder.gear_state["counter_stacks"] = stacks
        battle._book(holder, "summoner_9")
    battle._event("summoner_counter", side=other, uid=holder.uid, trigger=trigger, blocked=blocked,
                  stacks=stacks, pct=stacks * (4 + level))
    return blocked


def start(battle):
    """Opening summons occur before either lead's entry effects."""
    battle.negated_summoner = None
    battle.thunder_pending = [0, 0]
    battle.thunder_hits = [0, 0]
    battle.duel = None
    for side in battle.entry_order:
        team = battle.teams[side]
        code, level = team[0].bonuses.get("summoner", (None, 0))
        if code == 2 and _counter(battle, side, 2):
            for u in team:
                gain = u.bonuses.get("giant_gain", 0)
                if gain:
                    u.hp -= gain
                    u.max_hp -= gain
                    battle._book(u, "summoner_2_countered")
        if code == 7 and battle.duel is None and not _counter(battle, side, 7):
            battle.duel = level
            for roster in battle.teams:
                battle._effect(roster[0], Effect("no_switch", 999, kind="mark", removable=False),
                               "summoner_7")


def settle(battle):
    """Reviving in place does not end a duel."""
    if battle.duel is None or -1 not in battle.active:
        return
    level, battle.duel = battle.duel, None
    winner = battle.current(1 - battle.active.index(-1))
    if winner is None:
        return
    restriction = winner.effects.get("no_switch")
    if restriction and restriction.source == "summoner_7":
        del winner.effects["no_switch"]
        battle._book(winner, "duel_end")
    if battle._roll("summoner_7", 45 + 5 * level):
        battle._heal(winner, winner.max_hp - winner.hp, "summoner_7")
        battle._effect(winner, Effect("fighting_spirit", 3, charges=3), "summoner_7",
                       at_end=battle._ending)
        battle._drain()


def block(battle, u, t):
    spirit = t.effects.get("fighting_spirit")
    if not spirit:
        return False
    from .dragon_gear import immunity
    spirit.charges -= 1
    if not spirit.charges:
        del t.effects[spirit.id]
    battle._book(t, spirit.id)
    return immunity(battle, u, t, spirit.id, 100)


def _higher_grades(u, t):
    ours, theirs = (sum(max(0, v) for v in actor.grades.values()) for actor in (u, t))
    return ours > theirs


def attack(battle, u, t, s, i):
    """A landed segment triggers its own counter check. Thunder rolls only on the first."""
    battle.negated_summoner = None
    side = 0 if battle.current(0) is u else 1
    code, level = u.bonuses.get("summoner", (None, 0))
    defending = t.bonuses.get("summoner", (None, 0))[0]
    if i == 1 and code == 0 and battle._roll("summoner_0", 8 + 2 * level) and not _counter(battle, side, 0):
        battle.thunder_pending[side] += 1
        battle._event("thunder_pending", uid=u.uid, target=t.uid, skill=s.id)
    if defending == 9 and (code == 1 or code == 3 and t.uid not in battle.acted
                           or code == 4 and _higher_grades(u, t) or code == 8 and u.hp < t.hp):
        if _counter(battle, side, code):
            battle.negated_summoner = u.uid
    if code == 9 and (defending == 1 or defending == 8 and t.hp < u.hp):
        if _counter(battle, 1-side, defending):
            battle.negated_summoner = t.uid


def on_entry(battle, unit, source="initial"):
    spec = unit.bonuses
    if (spec.get("tote") == 51 and source in ("switch", "replacement")
            and not unit.gear_state.get("xdwct_51")):
        unit.gear_state["xdwct_51"] = True
        battle._energy(unit, 1, "xdwct_51")
        battle._book(unit, "xdwct_51")
    if spec.get("tote") == 37 and battle.round >= unit.gear_state.get("orb_ready_round", 0):
        unit.gear_state["orb_ready_round"] = battle.round + 4
        battle._effect(unit, Effect("cbf_1429", 4, amount=16), "xdwct_37")
    code = spec.get("summoner", [None])[0]
    side = 0 if battle.current(0) is unit else 1
    if code in (5, 6):
        unit.gear_state["summoner_resist"] = 0 if _counter(battle, side, code) else 15
        battle._book(unit, "summoner_resist")
    if code == 3 and not _counter(battle, side, code):
        battle._grades(unit, {"speed": 1}, "summoner_3")
    if 17 in spec.get("keys", ()):
        team = next(team for team in battle.teams if any(u is unit for u in team))
        if not any(u.gear_state.get("ctkbuff_17") for u in team):
            unit.gear_state["ctkbuff_17"] = True
            battle._energy(unit, 1, "ctkbuff_17")


def on_end(battle, unit):
    side = 0 if battle.current(0) is unit else 1
    target = battle.current(1-side)
    for _ in range(battle.thunder_pending[side]):
        battle._fixed_damage(target, 5000, "summoner_0")
        battle.thunder_hits[side] += 1
        if battle.thunder_hits[side] % 2 == 0:
            battle._effect(target, Effect("thunder_stop", 1, kind="control", chance=100),
                           "summoner_0", at_end=True)
    battle.thunder_pending[side] = 0
    code, level = unit.bonuses.get("summoner", (None, 0))
    if code in (5, 6) and not _counter(battle, side, code):
        current = unit.gear_state.get("summoner_resist", 15)
        unit.gear_state["summoner_resist"] = min(24 + level, current + 5)
        battle._book(unit, "summoner_resist")
    orb = unit.effects.get("cbf_1429")
    if orb and orb.first_tick <= battle.round:
        amount = min(10000, (unit.max_hp - unit.hp) * orb.amount // 100)
        battle._heal(unit, amount, orb.id)


def after_damage(battle, unit):
    """xdwct_31 in st identifies an active berry, with the panel test already passed."""
    if (unit.bonuses.get("tote") == 31 and 2 * unit.hp < unit.max_hp
            and not unit.gear_state.get("xdwct_31")):
        unit.gear_state["xdwct_31"] = True
        battle._book(unit, "xdwct_31")
        amount = min(20000, unit.max_hp // 4)
        if battle._ending and battle.completed < battle.round:
            battle._queue_reaction(battle._heal, unit, amount, "xdwct_31")
        else:
            battle._heal(unit, amount, "xdwct_31")


def critical_rate(battle, u, t, rate):
    code, level = u.bonuses.get("summoner", (None, 0))
    if code == 4 and battle.negated_summoner != u.uid and _higher_grades(u, t):
        return min(100, rate + 9 + level)
    return rate


def modify_hit(battle, u, t, s, modifiers):
    """Combine per-segment multipliers with the skill's own inputs exactly once."""
    if not u.bonuses and not t.bonuses and u.passive_id != 500005:
        return
    spec = u.bonuses
    keys = spec.get("keys", ())
    account = spec.get("account", {})
    code, level = spec.get("summoner", (None, 0))
    if battle.negated_summoner == u.uid:
        code = None
    before_target = t.uid not in battle.acted

    def add(name, pct):
        if pct:
            modifiers[name] = exact(modifiers.get(name, 0)) + exact(pct) / 100

    def multiply(name, pct):
        if pct:
            modifiers[name] = exact(modifiers.get(name, 1)) * (1 + exact(pct) / 100)

    if 16 in keys:
        multiply("c", 30 if t.boss else 15)
    if 2 in keys and before_target:
        add("b", 20)
    final_pct = account.get("trainer_final_pct", 0)
    if u.passive_id == 500005:
        final_pct += 15
    if 1 in keys and s.element is not None and s.element == u.element:
        final_pct += 12
    if code == 1:
        multiply("X", DOUBLE_EDGE[level])
    defending, defense_level = t.bonuses.get("summoner", (None, 0))
    if battle.negated_summoner == t.uid:
        defending = None
    if defending == 1:
        multiply("V", 30)
    if defending == (5 if s.special else 6):
        add("resistance_delta", t.gear_state.get("summoner_resist", 15))
    if defending == 8 and t.hp < u.hp:
        multiply("V", -(4 + defense_level))
    if code == 8 and u.hp < t.hp:
        add("Y", 15)
    if code == 9:
        add("Y", u.gear_state.get("counter_stacks", 0) * (4 + level))
    if code == 3 and before_target:
        add("Y", level + 1)
    if u.light and "book" in spec:
        add("Y", spec["book"][1])
    if spec.get("tote") == 41:
        add("Y", 60)  # opposite slot in singles
    if spec.get("tote") == 51:
        add("Y", 45)
    add("Y", account.get("tree_damage_pct", 0))
    add("cd", account.get("tree_crit_pct", 0))
    multiply("Z", final_pct)
