"""500000 in 6v6 singles. The active transformation lives in du.py."""
from . import dragon, dragon_gear


def on_end(battle, side):
    owner = battle.current(side)
    cap = dragon_gear.stat(owner, "sp_attack")
    threshold = min(15000, owner.sp_attack * 35 // 100)
    total = 0
    for team_side, team in enumerate(battle.teams):
        for unit in team:
            if unit.exile_turns or battle._end_start.get(unit.uid, unit.hp) <= 0:
                continue
            active = unit is battle.current(team_side)
            resist = unit.effects.get("cbf_1176") if active else None
            pct = 100 - (resist.amount if resist else 0)
            # R11: double a truncated 5% tick. Do not apply fixed resistance twice.
            raw = min(cap, 2 * (unit.max_hp // 20))
            amount = min(cap, 2 * (unit.max_hp * 5 * pct // 10000))
            consume = unit is not owner and not unit.boss and 0 < unit.hp < threshold
            if consume:
                raw = amount = unit.hp
            if team_side == side and not active:
                raw = amount = min(amount, max(0, unit.hp - (unit.max_hp*40 + 99)//100))
            # Low-HP targets convert in full, other burns at 25%.
            total += raw * (4 if consume else 1)
            if not amount:
                continue
            before = unit.hp
            if active:
                battle._damage(unit, amount, "life_core")
            else:
                battle._end_change(unit, -amount, "life_core_bench", bench=True)
            battle._event("burn", uid=owner.uid, target=unit.uid, amount=amount,
                          bench=not active, base_hp=before)
    # The observed reserve uses pre-resistance burn. Its initial value and
    # ceiling are inputs, never inferred from the amount that was lost.
    reserve = owner.gear_state.get("mtsk")
    if reserve is not None:
        reserve[1] = min(reserve[2], reserve[1] + min(cap, total // 4))
        battle._book(owner, "life_core_reserve")
    dragon.steal(battle, owner, battle.current(1-side))
