"""Decision-boundary singles simulator. No online input, timers or global RNG."""
from copy import deepcopy
from collections import deque
from dataclasses import asdict

from ..domain import Action, Command, Decision, Rules, Unit, GRADES
from ..formula import speed
from ..content import bonuses, dragon_gear, du, du_loadout, xihe
from .audit import Audit, ResolutionError
from .effects import Effects
from .release import Releases


class Battle(Audit, Effects, Releases):
    def __init__(self, teams: list[list[Unit]], rules: Rules, seed: int = 0):
        if len(teams) != 2 or not all(t and t[0].hp > 0 for t in teams):
            raise ValueError("two teams, each with a living lead, are required")
        ids = [u.uid for team in teams for u in team]
        if len(set(ids)) != len(ids):
            raise ValueError("unit identities must be unique across teams")
        if rules.version != Rules().version:
            raise ValueError("unsupported singles rules version")
        if rules.max_rounds < 1 or not rules.rolls or rules.item_count < 0:
            raise ValueError("invalid rules")
        self.seed = seed
        self.rules = deepcopy(rules)
        # A caller may use the same skill/effect template on both sides.
        self.teams = [[deepcopy(u) for u in team] for team in teams]
        for team in self.teams:
            bonuses.apply_team(team)
        self.initial = dict(teams=[[asdict(u) for u in t] for t in teams],
                            rules=asdict(rules), seed=seed)
        self.history = []
        self.active = [-1, -1]
        self.items = [rules.item_count] * 2
        self.round = 1
        self.completed = 0
        self.result = self.request = None
        self.truncated = False
        self.control = {}
        self.counters = {}
        self.acted = set()
        self.first_hits = set()
        self.pending_overflow = {}
        self.pending_tracks = {}
        self._exiled_slots = set()
        self.fallen = [[], []]
        self._actions = []
        self._reactions = deque()
        self._reaction_depth = 0
        self._extras = []
        self._ending = False
        self._end_start = None
        self._extra_count = 0
        self.failure = None
        self._decision = self._order = self._release = 0
        self._begin_audit()
        self.entry_order = (1, 0) if self._draw("entry", 2) else (0, 1)
        bonuses.start(self)
        for side in self.entry_order:
            self._enter(side, 0, "initial")
        self._ask("normal", (0, 1))
        self.audit(False)

    def clone(self):
        return deepcopy(self)

    def current(self, side):
        return self.teams[side][self.active[side]] if self.active[side] >= 0 else None

    def _ask(self, kind, sides, source=""):
        self._decision += 1
        self.request = Decision(self._decision, kind, tuple(sides), source)
        self._event("decision", decision=self._decision, phase=kind,
                    sides=list(sides), source=source)

    def legal(self, side):
        req = self.request
        if not req or side not in req.sides:
            return []
        swaps = [Command("switch", i) for i, u in enumerate(self.teams[side])
                 if i != self.active[side] and u.hp > 0]
        if req.kind == "replace":
            return swaps
        u = self.current(side)
        skills = []
        armed = any(a.uid == u.uid and a.source == "life_core" for a in self._actions)
        for i, s in enumerate(u.skills):
            if s.id == 500000 and (armed or req.kind != "normal" or not du.can_arm(self, u)):
                continue
            if s.id == xihe.EXILE and (not xihe.can_exile(self) or any(
                    a.uid == u.uid and a.source == "exile" for a in self._actions)):
                continue
            if self._payable(u, s):
                skills.append(Command("skill", i))
        if req.kind == "extra":
            if req.source in ("du_suit", "du_form") and self.items[side] and "no_item" not in u.effects:
                skills.append(Command("item"))
            return skills
        if not any(u.skills[c.index].id != 500000 for c in skills) and (
                not self.items[side] or "no_item" in u.effects):
            skills = []
        choices = skills.copy()
        if not armed and not u.cannot_switch and ("no_switch" not in u.effects or du_loadout.equipped(u)):
            choices += swaps
        if self.items[side] and "no_item" not in u.effects:
            choices.append(Command("item"))
        if not armed and (self.rules.allow_skip or not skills):
            choices.append(Command("skip"))
        return choices

    def step(self, commands: dict[int, Command], decision_id: int):
        req = self.request
        if (not req or type(decision_id) is not int or req.id != decision_id
                or any(type(s) is not int for s in commands) or set(commands) != set(req.sides)):
            raise ValueError("stale, incomplete or unexpected decision")
        if any(type(c) is not Command or type(c.index) is not int or c not in self.legal(side)
               for side, c in commands.items()):
            raise ValueError("illegal command")
        self.audit(False)
        self.history.append(dict(id=req.id, commands={str(k): asdict(commands[k]) for k in req.sides}))
        self.request = None
        self._frame_start = len(self.events)
        self._compact_writes = 0
        try:
            self._submit(req, commands)
            self.audit(False)
        except Exception as exc:
            # A resolution fault is a diagnostic state, not an outcome or retry point.
            self.failure = str(exc)
            self.request = None
            raise
        return self.request

    def _submit(self, req, commands):
        if req.kind == "replace":
            for side in self.entry_order:
                if side in commands:
                    self._enter(side, commands[side].index, "replacement")
            for side in self.entry_order:
                if side in commands and side in self.pending_overflow:
                    source, amount = self.pending_overflow.pop(side)
                    target = self.current(side)
                    self._event("overflow", uid=source, target=target.uid, amount=amount)
                    self._fixed_damage(target, amount, "overflow")
                    self._drain()
            self._settle()
        else:
            remaining = []
            for side in req.sides:
                c = commands[side]
                code = self.current(side).skills[c.index].id if c.kind == "skill" else None
                if code in (xihe.EXILE, 500000):
                    self._enqueue(side, c, "exile" if code == xihe.EXILE else "life_core")
                    remaining.append(side)
                else:
                    source = req.source if req.source in ("du_suit", "du_form") else req.kind
                    self._enqueue(side, c, source)
            if remaining:
                self._ask(req.kind, remaining, "after_core_choice" if any(
                    self.current(i).form == 5225 for i in remaining) else "after_exile_choice")
                return
        self.run_until_pause()

    def _enqueue(self, side, command, source, depth=0):
        if depth > self.rules.chain_limit:
            raise ResolutionError("reaction chain budget exhausted", self.events)
        self._order += 1
        u = self.current(side)
        self._actions.append(Action(side, u.uid, command, source, self._parent, depth, self._order))
        self._event("enqueue", uid=u.uid, order=self._order, source=source, depth=depth,
                    target_side=1-side, source_release=self._release if source in ("counter","combo","shadow") else None)

    def _discard(self, uid):
        for a in self._actions:
            if a.uid == uid:
                self._event("cancel", uid=uid, order=a.order, source=a.source)
        self._actions = [a for a in self._actions if a.uid != uid]
        self._extras = [e for e in self._extras if e[1] != uid]

    def _key(self, a):
        u = self.current(a.side)
        c = a.command
        if a.source in ("exile", "life_core"):
            priority = u.skills[c.index].priority
        elif a.source == "du_suit":
            priority = 300
        elif a.source != "normal":
            priority = 250
        elif c.kind == "skill":
            priority = u.skills[c.index].priority + sum(e.priority for e in u.effects.values())
        else:
            priority = getattr(self.rules, c.kind + "_priority")
        base_speed = dragon_gear.stat(u, "speed")
        base_speed += sum(e.speed for e in u.effects.values())
        return priority, speed(max(0, base_speed),
                               u.grades["speed"])

    def _next_action(self):
        # One candidate per actor. Simultaneous counters by one unit keep hit order.
        best = {}
        for a in self._actions:
            key = self._key(a)
            if a.uid not in best or key > best[a.uid][0]:
                best[a.uid] = (key, a)
        top = max(key for key, _ in best.values())
        tied = [action for key, action in best.values() if key == top]
        chosen = tied[0] if len(tied) == 1 else tied[self._draw("tie", len(tied))]
        self._actions.remove(chosen)
        self._parent = chosen.parent
        self._parent = self._event("action", uid=chosen.uid, order=chosen.order,
                                   source=chosen.source, priority=top[0], speed=top[1])
        return chosen

    def _entry_passive(self, u, side, source):
        bonuses.on_entry(self, u, source)
        if u.equipment:
            dragon_gear.on_entry(self, u)
        if u.cards and u.form not in (5225, 5226):
            from ..content import dragon_cards
            dragon_cards.on_entry(self, u)
        if u.entry_cd:
            return
        self._event("entry_passive", uid=u.uid)
        if u.passive_id == xihe.PASSIVE:
            xihe.on_entry(self, u, side, source)
        elif u.passive_id in (490004, 500005):
            du.on_entry(self, u)
        elif u.passive_id:
            from ..content import dragon
            dragon.on_entry(self, u)
        self._energy(u, u.entry_energy, "entry_energy")
        self._grades(u, u.entry_grades, "entry_grade")
        u.entry_cd = u.entry_cooldown
        self._book(u, "entry")
        self._emit(u, "entry")
        self._drain()

    def _enter(self, side, index, source):
        u = self.teams[side][index]
        self.active[side] = index
        if u.entries:
            u.grades = dict.fromkeys(GRADES, 0)
        u.entries += 1
        self._event("switch", uid=u.uid, side=side, source=source)
        self._book(u, "enter")
        self._entry_passive(u, side, source)
        xihe.transfer_track(self, side, u)
        if source != "initial" and self.current(1-side) and self.current(1-side).equipment:
            dragon_gear.on_opponent_entry(self, side)
            du_loadout.on_opponent_entry(self, side, "exile" if side in self._exiled_slots else source)
        self._exiled_slots.discard(side)
        if u.extra_entry and source != "initial":
            self._extras.append((side, u.uid, "entry"))

    def _leave(self, side, reason):
        u = self.current(side)
        self._discard(u.uid)
        if reason == "exile":
            self._exiled_slots.add(side)
        du.restore(self, u)
        u.gear_state.pop("du_armed", None)
        u.gear_state.pop("summoner_resist", None)
        u.gear_state.pop("counter_stacks", None)
        u.gear_state.pop("fixed_shield", None)
        u.gear_state.pop("fixed_shield_max", None)
        if xihe.TRACK in u.effects:
            self.pending_tracks[side] = u.effects.pop(xihe.TRACK)
        u.effects = {k: v for k, v in u.effects.items() if v.retain}
        u.shield = u.shield_max = 0
        self._book(u, reason)
        self._event("leave", uid=u.uid, side=side, reason=reason, snapshot={
            "hp": u.hp, "max_hp": u.max_hp, "shield": u.shield, "shield_max": u.shield_max,
            "grades": u.grades.copy(), "energy": u.energy,
            "effects": {k: e.turns for k, e in u.effects.items()},
            "skill_ids": [s.id for s in u.skills], "pp": [s.pp for s in u.skills]})
        self.active[side] = -1

    def _settle(self):
        for side in self.entry_order:
            u = self.current(side)
            if u is None or u.hp:
                continue
            if du.survive(self, side):
                continue
            if u.revive:
                self.pending_overflow.pop(side, None)
                u.revive -= 1
                u.hp = u.max_hp
                self._event("revive", uid=u.uid)
                self._book(u, "revive")
                self._entry_passive(u, side, "revive")
            else:
                self._event("faint", uid=u.uid)
                self.fallen[side].append(u.uid)
                self._leave(side, "faint")
        bonuses.settle(self)
        alive = [any(u.hp > 0 for u in t) for t in self.teams]
        if not all(alive):
            self._finish(tuple(1 if x else -1 for x in alive), "elimination")
        elif -1 in self.active:
            self._ask("replace", tuple(i for i in (0, 1) if self.active[i] < 0), "faint")

    def _finish(self, result, reason):
        self.result = result
        self._actions.clear()
        self._extras.clear()
        self.pending_overflow.clear()
        self._event("terminal", result=list(result), reason=reason)

    def _act(self, a):
        u, cmd = self.current(a.side), a.command
        if a.source == "life_core":
            u.gear_state["du_armed"] = True
            self._event("du_arm", uid=u.uid, skill=500000)
            self._book(u, "du_arm")
            return
        if cmd.kind == "switch":
            if (not u.cannot_switch and ("no_switch" not in u.effects or du_loadout.equipped(u))
                    and self.teams[a.side][cmd.index].hp):
                self._leave(a.side, "switch")
                self._enter(a.side, cmd.index, "switch")
            else:
                self._event("failed", uid=u.uid, reason="switch")
        elif cmd.kind == "item":
            if self.items[a.side] and "no_item" not in u.effects:
                self.items[a.side] -= 1
                u.last_skill = None
                self.acted.add(u.uid)
                self._event("item", uid=u.uid, left=self.items[a.side])
                self._heal(u, self.rules.item_heal, "item")
        elif cmd.kind == "skip":
            self._event("skip", uid=u.uid)
        else:
            self._use(a)
        if self.current(a.side) is u and u.hp and a.source in ("normal", "shadow"):
            if u.gear_state.get("du_armed") and not any(
                    p.uid == u.uid and p.source in ("normal", "shadow") for p in self._actions):
                del u.gear_state["du_armed"]
                du.to_immortal(self, a.side)
        if u.form == 5226 and not any(p.uid == u.uid for p in self._actions) and not any(
                uid == u.uid for _, uid, _ in self._extras):
            du.restore(self, u)
        if a.source != "exile" and self.current(a.side) is u and "fate" in u.effects and u.hp:
            del u.effects["fate"]
            self._book(u, "fate")
            self._extras.append((a.side, u.uid, "fate"))

    def run_round_end(self):
        """Resolve one post-action checkpoint, before the next round's opening."""
        if self.failure is not None:
            raise ResolutionError(self.failure, self.events)
        if (self.request is not None or self.result is not None or self._ending
                or self._actions or self._extras or self._reactions or -1 in self.active
                or self.completed != self.round - 1):
            raise ValueError("not at the post-action round-end boundary")
        self._ending = True
        try:
            self._tick()
            self.completed += 1
            self._event("round_end", completed=self.completed)
            self.audit(False)
            self._settle()
        except Exception as exc:
            self.failure = str(exc)
            raise
        return self.request

    def run_until_pause(self):
        if self.failure is not None:
            raise ResolutionError(self.failure, self.events)
        while self.request is None and self.result is None:
            if self._extras:
                side, uid, source = self._extras.pop(0)
                actor = self.current(side)
                if ((source in ("du_suit", "du_form") and self.items[side] and "no_item" not in actor.effects)
                        or any(s.id not in (xihe.EXILE, 500000) and self._payable(actor, s) for s in actor.skills)):
                    self._extra_count += 1
                    if self._extra_count > self.rules.chain_limit:
                        raise ResolutionError("extra decisions exceeded per-round budget", self.events)
                    self._ask("extra", (side,), source)
                else:
                    self._event("extra_unavailable", uid=uid)
            elif self._actions:
                self._act(self._next_action())
                self._drain()
                self._settle()
                self._parent = None
            elif not self._ending:
                self.run_round_end()
            elif self.completed >= self.rules.max_rounds:
                self.truncated = True
                self._finish((0, 0), "round_budget")
            else:
                self.round += 1
                self._ending = False
                self._extra_count = 0
                self.control.clear()
                self.counters.clear()
                self.first_hits.clear()
                for side in self.entry_order:
                    u = self.current(side)
                    if u.passive_id and u.uid not in self.acted:
                        from ..content import dragon
                        dragon.on_idle(self, u)
                self.acted.clear()
                self._ask("normal", (0, 1))
        return self.request
