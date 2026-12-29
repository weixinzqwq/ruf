"""Status transitions. No hooks execute inside the damage calculation."""
from copy import deepcopy

from ..domain import GRADES
from ..content import bonuses, xihe
from ..formula import apply_damage, change_grade
from .audit import ResolutionError


def adjusted(grades, changes):
    out = grades.copy()
    for key, delta in changes.items():
        for name in (GRADES if key == "all" else (key,)):
            out[name] = change_grade(out[name], delta).after
    return out


class Effects:
    def _queue_reaction(self, callback, *args):
        self._reactions.append((self._reaction_depth + 1, callback, args))

    def _emit(self, u, when):
        # Snapshot registrations. A replacement with the same ID is a new effect.
        for effect in sorted(u.effects.values(), key=lambda e: (e.order, e.id if self._ending else "")):
            if effect.trigger == when:
                self._queue_reaction(self._trigger, u, effect, when)

    def _trigger(self, u, e, when):
        if u.effects.get(e.id) is not e:
            return
        if self._reaction_depth > self.rules.chain_limit:
            raise ResolutionError("effect chain exceeded budget", self.events)
        if e.charges is not None:
            e.charges -= 1
            if not e.charges:
                del u.effects[e.id]
            self._book(u, "consume_effect")
        self._event("trigger", uid=u.uid, effect=e.id, when=when, depth=self._reaction_depth)
        self._energy(u, e.trigger_energy, e.id)
        self._heal(u, e.trigger_heal, e.id)

    def _drain(self):
        try:
            while self._reactions:
                self._reaction_depth, callback, args = self._reactions.popleft()
                callback(*args)
        finally:
            self._reaction_depth = 0

    def _grades(self, u, changes, source):
        if not changes:
            return
        old = u.grades
        new = adjusted(old, changes)
        if "lock" in u.effects:
            new = old
        elif "protect" in u.effects:
            new = {k: max(old[k], v) for k, v in new.items()}
        u.grades = new
        self._event("grade", uid=u.uid, source=source, requested=changes.copy(),
                    actual={k: new[k] - old[k] for k in GRADES})
        self._book(u, source)

    def _energy(self, u, delta, source):
        if delta:
            u.energy = max(0, u.energy + delta)
            if u.energy_max is not None:
                u.energy = min(u.energy, u.energy_max)
            self._book(u, source)

    def _grade_action(self, u, target, action):
        if "lock" in target.effects or "protect" in target.effects:
            self._event("grade_blocked", uid=target.uid, source=action)
            return
        boosts = {k: v for k, v in target.grades.items() if v > 0}
        if action == "invert":
            changes = {k: -2*v for k, v in target.grades.items()}
        else:
            changes = {k: -v for k, v in boosts.items()}
        self._grades(target, changes, action)
        if action == "steal":
            self._grades(u, boosts, action)

    def _fixed_damage(self, u, amount, reason):
        if "cbf_1176" in u.effects:
            amount = amount * (100 - u.effects["cbf_1176"].amount) // 100
        return self._damage(u, amount, reason)

    def _damage(self, u, amount, reason, *, bypass_shield=False):
        if self._end_deltas is not None:
            # Spend shield once. Keep the full uncovered amount, including overkill.
            absorbed = 0 if bypass_shield else min(u.shield, amount)
            u.shield -= absorbed
            self._end_change(u, absorbed - amount, reason, absorbed)
            if absorbed:
                self._book(u, reason)
                if not u.shield:
                    self._emit(u, "break")
            if amount > absorbed:
                self._emit(u, "end_loss")
            return
        trace = apply_damage(amount, u.hp, u.shield, u.prevention, bypass_shield=bypass_shield)
        u.hp, u.shield, u.prevention = trace.hp_after, trace.shield_after, trace.prevention_after
        self._event("damage", uid=u.uid, source=reason, **trace.as_dict())
        self._book(u, reason)
        if trace.absorbed and not trace.shield_after:
            self._emit(u, "break")
        if trace.lost and u.bonuses:
            bonuses.after_damage(self, u)
        return trace

    def _heal(self, u, amount, reason):
        if not amount:
            return
        if "reverse_heal" in u.effects:
            self._damage(u, amount, "reverse_heal")
            return
        if self._end_deltas is not None:
            gain = 0 if "no_heal" in u.effects else amount
            # A chained heal must stop retriggering once its pending total fills HP.
            base = u.hp + (self._end_deltas.get(u.uid, 0) if self._reaction_depth else 0)
            self._end_change(u, gain, reason)
            if gain and base < u.max_hp:
                self._emit(u, "heal")
            return
        before = u.hp
        if "no_heal" not in u.effects:
            u.hp = min(u.max_hp, u.hp + amount)
        self._event("heal", uid=u.uid, source=reason, requested=amount, actual=u.hp-before)
        self._book(u, reason)
        if u.hp > before:
            self._emit(u, "heal")

    def _effect(self, u, spec, source, *, at_end=False):
        if spec is None:
            return
        if spec.kind in ("debuff", "control") and "eternal" in u.effects:
            self._event("immune", uid=u.uid, effect=spec.id, source="eternal")
            return
        effect = deepcopy(spec)
        effect.first_tick = self.round + int(at_end or self._ending)
        effect.source = source
        u.effects.pop(effect.id, None)
        u.effects[effect.id] = effect
        self._book(u, "apply_effect")

    def _dispel(self, u, skill):
        removed = 0
        for effect in reversed(tuple(u.effects.values())):
            kind = "debuff" if effect.kind == "control" else effect.kind
            allowed = (kind == skill.dispel and effect.removable
                       and (skill.dispel_turns is None or effect.turns <= skill.dispel_turns)
                       and (skill.dispel_count is None or removed < skill.dispel_count))
            self._event("dispel", uid=u.uid, skill=skill.id, effect=effect.id,
                        turns=effect.turns, limit=skill.dispel_turns, removed=allowed)
            if allowed:
                del u.effects[effect.id]
                removed += 1
        self._book(u, "dispel")

    def _controlled(self, u):
        blocked = False
        for effect in u.effects.values():
            if effect.kind != "control":
                continue
            key = (u.uid, effect.id)
            cached = key in self.control
            if not cached:
                self.control[key] = self._roll("control:" + effect.id, effect.chance)
            self._event("control", uid=u.uid, effect=effect.id,
                        blocked=self.control[key], cached=cached)
            blocked |= self.control[key]
        return blocked

    def _end_change(self, u, delta, source, absorbed=0):
        self._end_deltas[u.uid] = self._end_deltas.get(u.uid, 0) + delta
        self._event("end_delta", uid=u.uid, source=source, base_hp=u.hp,
                    delta=delta, absorbed=absorbed)

    def _apply_end_hp(self):
        for side in self.entry_order:
            for u in self.teams[side]:
                if u.uid not in self._end_deltas:
                    continue
                delta = self._end_deltas[u.uid]
                before = u.hp
                active = u is self.current(side)
                prevented = active and before + delta <= 0 and u.prevention > 0
                if prevented:
                    u.prevention -= 1
                u.hp = 1 if prevented else min(u.max_hp, max(0, before + delta))
                self._event("end_hp", uid=u.uid, hp_before=before, delta=delta,
                            hp_after=u.hp, prevented=prevented)
                self._book(u, "end_hp")
                if not active and not u.hp:
                    self.fallen[side].append(u.uid)
                    self._event("faint", uid=u.uid, bench=True)
        self._end_deltas = None

    def _tick(self):
        # All due passives see the pre-expiration effects regardless of registration order.
        self._end_deltas = {}
        for side in self.entry_order:
            u = self.current(side)
            self._event("end_passive", uid=u.uid)
            self._energy(u, u.end_energy, "end_energy")
            self._grades(u, u.end_grades, "end_grade")
            if u.form == 5225 and any(s.id == 500000 for s in u.skills):
                from ..content import life_core
                life_core.on_end(self, side)
            if xihe.TRACK in u.effects and u.effects[xihe.TRACK].first_tick <= self.round:
                xihe.reduce_track(self, side, "end")
            bonuses.on_end(self, u)
            for e in sorted(u.effects.values(), key=lambda e: (e.order, e.id)):
                if e.first_tick > self.round:
                    continue
                if e.trigger == "end":
                    self._trigger(u, e, "end")
                if u.effects.get(e.id) is not e:
                    continue
                percent = u.hp * abs(e.tick_hp_pct) // 100
                tick = e.tick_hp + (percent if e.tick_hp_pct > 0 else -percent)
                if tick < 0:
                    self._damage(u, -tick, e.id)
                elif tick:
                    self._heal(u, tick, e.id)
            if u.end_effect:
                self._effect(u, u.end_effect, u.uid, at_end=True)
                if u.end_effect_once:
                    u.end_effect = None
            # Only now can break/heal reactions run. Neither side has fainted yet.
            for target in (u, self.current(1-side)):
                delta = self._end_deltas.get(target.uid, 0)
                if delta < 0 and target.bonuses:
                    bonuses.after_damage(self, target, delta)
            self._drain()
        self._apply_end_hp()
        self._tick_clocks()

    def _tick_clocks(self):
        # A replacement chosen after these clocks must never tick in this round.
        for side in self.entry_order:
            u = self.current(side)
            if u.equipment:
                from ..content import dragon_gear
                dragon_gear.tick(self, u)
            for e in tuple(u.effects.values()):
                if e.first_tick > self.round:
                    continue
                e.turns -= 1
                if e.turns <= 0:
                    del u.effects[e.id]
                self._book(u, "duration")
            for member in self.teams[side]:
                if member.exile_turns:
                    xihe.tick_exile(self, member)
                    continue
                changed = False
                if member.entry_cd and member is u:
                    member.entry_cd -= 1
                    changed = True
                for s in member.skills:
                    if s.cd and (member is u or s.bench_cd):
                        s.cd -= 1
                        changed = True
                if changed:
                    self._book(member, "cooldown")
