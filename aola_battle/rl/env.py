"""Two-view P4.1 adapter. Only the coordinator holds this object."""
from copy import deepcopy
from dataclasses import dataclass

from aola_battle import Battle, Command, Rules, Unit
from verification.records import History
from .observation import Observation, PublicEvent, public_fields, read_unit


@dataclass(frozen=True)
class Action:
    decision: int
    index: int


class BattleEnv:
    def __init__(self, rules: Rules | None = None, *, max_skills: int | None = None):
        self.rules = rules or Rules()
        self.width = max_skills

    def reset(self, seed: int, lineup: list[list[Unit]]) -> tuple[Observation, ...]:
        if len(lineup) != 2 or not all(1 <= len(t) <= 6 for t in lineup):
            raise ValueError("expected two teams with 1 to 6 units each")
        maximum = max(len(form.skills) for t in lineup for u in t
                      for form in (u, u.transformation) if form is not None)
        if self.width is None:
            self.width = maximum
        if maximum > self.width:
            raise ValueError("lineup exceeds fixed skill width")
        self.commands = (tuple(Command("skill", i) for i in range(self.width))
                         + tuple(Command("switch", i) for i in range(6))
                         + (Command("item"), Command("skip")))
        self._battle = Battle(lineup, self.rules, seed=seed)
        self._slots = {u.uid: (s, i) for s, t in enumerate(self._battle.teams)
                       for i, u in enumerate(t)}
        self._history = [History(), History()]
        self._public = [[], []]
        self._decision = 1
        self._sync(0, initial=True)
        return self.observe(0), self.observe(1)

    def _record(self, viewer, uid, fields, role):
        self._history[viewer].apply({
            "battle_id": "sim", "source_line": self._decision,
            "observed_fields": [{"entity": uid, "role": role, "fields": fields}],
        })

    def receive_bench(self, viewer: int, owner: int, slot: int, fields: dict):
        """Feed one viewer's explicit bench update. Missing keys never refresh."""
        if viewer not in (0, 1) or owner not in (0, 1):
            raise ValueError("invalid side")
        if slot == self._battle.active[owner] or slot < 0:
            raise ValueError("expected a bench slot")
        uid = self._battle.teams[owner][slot].uid
        allowed = {"c0", "s0", "energy", "shield", "shield_max", "grades", "effects", "bal", "st"}
        fields = fields.copy()
        for key, value in fields.items():
            if key not in allowed and not (key.startswith("pp:") and key[3:].isdigit()):
                raise ValueError("field not allowed in a bench snapshot")
            if key in ("grades", "effects"):
                fields[key] = tuple(sorted(value.items()))
            elif not isinstance(value, (int, str, type(None))):
                raise ValueError("expected scalar bench field")
        self._record(viewer, uid, fields, "bench")

    def _sync(self, offset, *, initial=False):
        battle = self._battle
        for event in battle.events[offset:]:
            kind = event["kind"]
            if kind == "leave":
                snap = event["snapshot"]
                fields = {"c0": snap["hp"], "s0": snap["max_hp"],
                          "grades": tuple(sorted(snap["grades"].items())),
                          "effects": tuple(sorted(snap["effects"].items())),
                          "shield": snap["shield"], "shield_max": snap["shield_max"],
                          "energy": snap["energy"], "track": 0}
                for skill, pp in zip(snap["skill_ids"], snap["pp"], strict=True):
                    fields[f"pp:{skill}"] = pp
                for viewer in (0, 1):
                    self._record(viewer, event["uid"], fields, "old")
            elif kind == "star_echo" and event["bench"]:
                for viewer in (0, 1):
                    self._record(viewer, event["target"], {"c0": event["hp"]}, "bench")
            elif kind in ("sacrifice", "exile", "return", "exile_tick", "recall"):
                fields = {"c0": event["hp"], "exile": event.get("turns", 0)}
                for viewer in (0, 1):
                    self._record(viewer, event["uid"], fields, "bench")
            elif kind in ("use", "switch", "item", "skip", "hit", "faint", "revive", "transform"):
                if kind == "switch" and event["source"] == "initial":
                    kind = "opening"
                side, slot = self._slots[event["uid"]]
                for viewer in (0, 1):
                    target = None
                    if kind == "hit":
                        owner, index = self._slots[event["target"]]
                        target = (owner ^ viewer, index)
                    self._public[viewer].append(PublicEvent(
                        event["round"], kind, (side ^ viewer, slot),
                        event["skill"] if kind == "use" else None, target,
                        event["amount"] if kind == "hit" else None,
                        event["hp"] if kind == "hit" else None))
        for side, team in enumerate(battle.teams):
            for i, unit in enumerate(team):
                if initial or i == battle.active[side]:
                    fields = public_fields(unit)
                    for viewer in (0, 1):
                        self._record(viewer, unit.uid, fields, "active" if i == battle.active[side] else "bench")

    def encode(self, command: Command) -> int:
        return self.commands.index(command)

    def decode(self, index: int) -> Command:
        if type(index) is not int or not 0 <= index < len(self.commands):
            raise ValueError("invalid action index")
        return self.commands[index]

    def action_mask(self, side: int) -> tuple[bool, ...]:
        if type(side) is not int or side not in (0, 1):
            raise ValueError("invalid side")
        request = self._battle.request
        mask = [False] * len(self.commands)
        if request and side in request.sides:
            for command in self._battle.legal(side):
                mask[self.encode(command)] = True
        return tuple(mask)

    def observe(self, side: int) -> Observation:
        mask = self.action_mask(side)
        battle = self._battle
        order = side, 1 - side
        teams = []
        for owner in order:
            roster = []
            for i, unit in enumerate(battle.teams[owner]):
                own_cd = ()
                if owner == side and i == battle.active[side]:
                    own_cd = tuple(skill.cd for skill in unit.skills)
                roster.append(read_unit(self._history[side], unit.uid, self.width, own_cd))
            teams.append(tuple(roster) + (None,) * (6 - len(roster)))
        request = battle.request
        required = tuple(i for i, owner in enumerate(order) if request and owner in request.sides)
        trigger = request.source if request and request.kind == "extra" else None
        return Observation(f"singles.v1.{self.width}", self._decision,
                           request.kind if request else "end", trigger, battle.round, required,
                           tuple(battle.active[o] for o in order), tuple(teams),
                           tuple(self._public[side]), mask)

    def step(self, actions_by_side: dict[int, Action]):
        b = self._battle
        req = b.request
        if (not req or set(actions_by_side) != set(req.sides)
                or any(type(s) is not int for s in actions_by_side)):
            raise ValueError("submit exactly the required sides")
        commands = {}
        for side, action in actions_by_side.items():
            if (not isinstance(action, Action) or type(action.decision) is not int
                    or action.decision != self._decision):
                raise ValueError("stale or missing decision")
            command = self.decode(action.index)
            if not self.action_mask(side)[action.index]:
                raise ValueError("masked action")
            commands[side] = command
        start = len(b.events)
        b.step(commands, req.id)
        self._decision += 1
        self._sync(start)
        obs = self.observe(0), self.observe(1)
        terminated = b.result is not None and not b.truncated
        return obs, b.result if terminated else (0, 0), terminated, b.truncated, {"round": b.round}

    def clone(self):
        return deepcopy(self)

    def result(self):
        return self._battle.result
