"""Replayable event stream and an independent balance sheet for each unit."""
from __future__ import annotations

import random
from copy import deepcopy
from dataclasses import asdict

from ..domain import Unit


class ResolutionError(RuntimeError):
    def __init__(self, reason, events):
        self.trace = events[-16:]
        super().__init__(f"{reason} after {len(events)} events")


def balances(u: Unit) -> dict:
    return {
        "hp": u.hp, "max_hp": u.max_hp, "energy": u.energy, "shield": u.shield,
        "shield_max": u.shield_max, "form": u.form, "block": u.block,
        "revive": u.revive, "prevention": u.prevention, "entry_cd": u.entry_cd,
        "grades": u.grades.copy(), "effects": {k: asdict(v) for k, v in u.effects.items()},
        "gear_state": deepcopy(u.gear_state), "exile_turns": u.exile_turns,
        "skills": [[s.id, s.pp, s.cd, s.uses, s.uses_left] for s in u.skills],
    }


class Audit:
    def _begin_audit(self):
        self.events = []
        self._origin = {u.uid: balances(u) for team in self.teams for u in team}
        self._account = self._origin.copy()
        self._parent = None
        self._frame_start = 0
        self._compact_writes = 0
        self.random = random.Random(self.seed)
        self.draws = 0

    def _event(self, kind, **data):
        if len(self.events) - self._frame_start + self._compact_writes >= self.rules.event_budget:
            raise ResolutionError("event budget exhausted", self.events)
        seq = len(self.events) + 1
        self.events.append(dict(seq=seq, kind=kind, round=self.round, parent=self._parent, **data))
        return seq

    def _draw(self, purpose, count):
        value = self.random.randrange(count)
        self.draws += 1
        self._event("random", number=self.draws, purpose=purpose, count=count, value=value)
        return value

    def _roll(self, purpose, percent):
        if not 0 <= percent <= 100:
            raise ValueError(f"invalid probability: {percent}")
        return percent == 100 or (percent > 0 and self._draw(purpose, 100) < percent)

    def _book(self, u, reason):
        if u.gear_state.get("body_lost"):
            # After the body falls, the exposed HP and the core refer to one pool.
            u.gear_state["mtsk"][1] = u.hp
        before = self._account[u.uid]
        after = balances(u)
        if self.rules.compact:
            if len(self.events) - self._frame_start + self._compact_writes >= self.rules.event_budget:
                raise ResolutionError("event budget exhausted", self.events)
            self._compact_writes += 1
            self._account[u.uid] = after
            return
        changes = {k: [before[k], val] for k, val in after.items() if before[k] != val}
        self._event("ledger", uid=u.uid, reason=reason, changes=changes)
        self._account[u.uid] = after

    def audit(self, full=True):
        """Compare the materialized units to the account and optionally re-sum the log."""
        if full and not self.rules.compact:
            account = {uid: row.copy() for uid, row in self._origin.items()}
            for n, e in enumerate(self.events, 1):
                if e["seq"] != n or (e["parent"] is not None and e["parent"] >= n):
                    raise AssertionError(f"invalid event ancestry at {n}")
                if e["kind"] == "ledger":
                    unit = account[e["uid"]]
                    for key, (old, new) in e["changes"].items():
                        if unit[key] != old:
                            raise AssertionError(f"ledger discontinuity at {n}: {key}")
                        unit[key] = new
            if account != self._account:
                raise AssertionError("journal disagrees with balance sheet")
        for side, team in enumerate(self.teams):
            if self.active[side] not in range(-1, len(team)):
                raise AssertionError("invalid active slot")
            for u in team:
                if balances(u) != self._account[u.uid]:
                    raise AssertionError(f"unaccounted state change for {u.uid}")
                if not (0 <= u.hp <= u.max_hp and 0 <= u.shield <= u.shield_max
                        and u.energy >= 0 and all(s.pp is None or 0 <= s.pp <= s.max_pp for s in u.skills)):
                    raise AssertionError(f"invalid balances for {u.uid}")
        return {uid: row["hp"] - self._account[uid]["hp"] for uid, row in self._origin.items()}
