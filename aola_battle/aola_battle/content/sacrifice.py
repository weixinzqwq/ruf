"""R10: single-slot 6v6 sacrifice, with caller-provided next-form configuration."""
from copy import deepcopy

from ..formula import UnresolvedRule, change_grade


def transform(battle, side):
    old = battle.current(side)
    team = battle.teams[side]
    ally = next((u for u in team if u is not old and u.hp > 0), None)
    if not ally:
        battle._event("sacrifice_failed", uid=old.uid)
        return False
    if old.transformation is None:
        raise UnresolvedRule("R10", "form", "sacrifice", "next skill table", old.uid)
    new = deepcopy(old.transformation)
    current_sum = old.hp + ally.hp
    max_sum = old.max_hp + ally.max_hp
    new.max_hp = min(4 * old.max_hp, max_sum)
    new.hp = min(current_sum, new.max_hp)
    new.uid, new.energy, new.entries = old.uid, old.energy, old.entries+1
    new.equipment, new.cards = old.equipment, old.cards
    new.grades = {k: change_grade(v, ally.grades[k]).after for k, v in old.grades.items()}
    shared = {s.id: s for s in old.skills}
    for s in new.skills:
        if s.id in shared:
            prior = shared[s.id]
            s.pp, s.cd, s.uses, s.uses_left = prior.pp, prior.cd, prior.uses, prior.uses_left
    # The template holds only explicitly specified new and reapplied equipment effects.
    inherited = {k: deepcopy(e) for unit in (ally, old) for k, e in unit.effects.items()
                 if e.turns <= 10}
    new.effects = {**inherited, **new.effects}
    from .xihe import TRACK
    if TRACK in old.effects:
        new.effects[TRACK] = deepcopy(old.effects[TRACK])
    for key in ("summoner_resist", "counter_stacks", "ctkbuff_17", "xdwct_31"):
        if key in old.gear_state:
            new.gear_state[key] = old.gear_state[key]
    if "no_switch" in old.effects and old.effects["no_switch"].source == "summoner_7":
        new.effects["no_switch"] = deepcopy(old.effects["no_switch"])
    if old.equipment:
        from . import dragon_gear
        if dragon_gear.equipped(old):
            dragon_gear.inherit(old, new)
    ally.hp = 0
    battle.fallen[side].append(ally.uid)
    battle._event("sacrifice", uid=ally.uid, actor=old.uid, side=side,
                  hp=0, current_sum=current_sum, max_sum=max_sum, kill=False, on_field=False)
    battle._book(ally, "sacrifice")
    battle._discard(old.uid)
    team[battle.active[side]] = new
    battle._event("transform", uid=new.uid, form=new.form, hp=new.hp, max_hp=new.max_hp)
    battle._book(new, "transform")
    if new.passive_id:
        from . import dragon
        dragon.on_entry(battle, new)
    battle._extras.append((side, new.uid, "sacrifice"))
    return True
