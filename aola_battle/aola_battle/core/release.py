"""One release resolves entirely before independent actions can run."""
from fractions import Fraction

from ..domain import Command
from ..formula import HitInput, UnresolvedRule, cap_hits, direct_damage, lifesteal
from .effects import adjusted


class Releases:
    @staticmethod
    def _payable(u, s):
        return ((s.pp is None or s.pp > 0) and s.cd == 0 and s.energy <= u.energy
                and (s.sacrifice or s.hp_cost < u.hp)
                and (s.uses_left is None or s.uses_left > 0))

    def _outcome(self, u, s, status, automatic):
        if status in s.cd_on and s.cooldown and not automatic:
            s.cd = s.cooldown
        self._event("outcome", uid=u.uid, skill=s.id, status=status)
        self._book(u, status)

    def _use(self, action):
        side = action.side
        u, t = self.current(side), self.current(1-side)
        s = u.skills[action.command.index]
        auto = action.source in ("counter", "combo")
        if self._controlled(u):
            if not auto:
                u.last_skill = None
            return self._outcome(u, s, "control", auto)
        if not auto and not self._payable(u, s):
            return self._outcome(u, s, "resource", auto)
        if not auto:
            if s.pp is not None:
                s.pp -= 1
            if s.no_repeat and u.last_skill == s.id:
                return self._outcome(u, s, "repeat", auto)
            u.last_skill = s.id
            u.energy -= s.energy
            if not s.hp_on_hit:
                u.hp = max(0, u.hp-s.hp_cost)
            if s.uses_left is not None:
                s.uses_left -= 1
        s.uses += 1
        self._release += 1
        self._parent = self._event("use", uid=u.uid, skill=s.id,
                                   release=self._release, source=action.source)
        self._book(u, "use_cost")
        self._energy(u, u.on_use_energy, "on_use")
        self._emit(u, "use")
        self._drain()
        if s.transform:
            from ..content.sacrifice import transform
            success = transform(self, side)
            return self._outcome(self.current(side), s, "used" if success else "no_ally", auto)

        attacking = bool(s.damage or s.power or s.fixed)
        result = "used"
        if attacking and t.block:
            t.block -= 1
            self._book(t, "block")
            self._event("blocked", uid=t.uid, skill=s.id)
            result = "blocked"
        elif attacking:
            result = self._attack(action, u, t, s, auto)
        if result in ("used", "hit"):
            self._heal(u, s.heal, "skill")
            if s.shield:
                u.shield_max = max(u.shield_max, s.shield_cap or s.shield)
                u.shield = min(u.shield_max, u.shield+s.shield)
                self._book(u, "shield")
            self._grades(u, s.self_grade, "self")
            if s.grade_action:
                self._grade_action(u, t, s.grade_action)
            if s.dispel:
                self._dispel(u if s.dispel == "debuff" else t, s)
            self._effect(u, s.buff, u.uid)
            self._effect(t, s.debuff, u.uid)
            self._energy(t, -s.drain_energy, "drain_energy")
            if s.drain_pp:
                for target_skill in t.skills:
                    if target_skill.pp is not None:
                        target_skill.pp = max(0, target_skill.pp - s.drain_pp)
                self._book(t, "drain_pp")
            if s.extra and not auto:
                self._extras.append((side, u.uid, "skill"))
        if action.source != "combo":
            for _ in range(s.combo):
                self._enqueue(side, action.command, "combo", action.depth+1)
        if s.recoil:
            self._damage(u, s.recoil, "recoil")
        self._outcome(u, s, result, auto)

    def _roll_hits(self, u, t, s):
        # Calculate grade-dependent raw values once. The preview never changes a unit.
        grades = t.grades.copy()
        hits = []
        for i in range(1, s.hits+1):
            landed = self._roll("accuracy", s.accuracy)
            self._event("accuracy", uid=u.uid, target=t.uid, segment=i, landed=landed)
            if not landed:
                break
            if s.power:
                atk, defense = ("sp_attack", "sp_defense") if s.special else ("attack", "defense")
                critical = self._roll("critical", s.critical)
                rolls = self.rules.rolls
                roll = rolls[self._draw("damage_roll", len(rolls))] if len(rolls) > 1 else rolls[0]
                modifiers = {"R": 1, "resistance": 0, **s.multipliers}
                trace = direct_damage(HitInput(
                    level=u.level, power=s.power, attack=getattr(u, atk), defense=getattr(t, defense),
                    attack_grade=u.grades[atk], defense_grade=grades[defense],
                    as_attack_grade=s.target_attack_grade, critical=critical, r=roll, **modifiers))
                hits.append(trace.W)
                self._event("formula", uid=u.uid, target=t.uid, segment=i, trace=trace.as_dict())
            else:
                hits.append(s.damage)
            new = adjusted(grades, s.hit_grade)
            if "lock" not in t.effects:
                if "protect" in t.effects:
                    new = {k: max(grades[k], v) for k, v in new.items()}
                grades = new
        return cap_hits(hits, t.skill_cap, t.hit_cap)

    def _attack(self, action, u, t, s, auto):
        hits = self._roll_hits(u, t, s)
        if not hits:
            self._emit(u, "miss")
            self._drain()
            return "miss"
        if not auto and s.hp_on_hit:
            u.hp = max(0, u.hp - s.hp_cost)
            self._book(u, "on_hit_cost")
        for segment, hit in enumerate(hits, 1):
            direct = bool(s.damage or s.power)
            if direct:
                dealt = self._damage(t, hit.amount, "direct")
            if s.fixed:
                fixed = self._damage(t, s.fixed, "fixed")
                if not direct:
                    dealt = fixed
                if s.convert_to_shield:
                    if fixed.lost != s.fixed:
                        raise UnresolvedRule("R05-14", "partial fixed HP loss", "conversion", "shield")
                    u.shield_max = max(u.shield_max, s.shield_cap)
                    u.shield += min(s.fixed, max(0, s.shield_cap-u.shield))
                    self._book(u, "convert")
            self._event("hit", uid=u.uid, target=t.uid, release=self._release, skill=s.id,
                        segment=segment, amount=hit.amount+s.fixed, hp=t.hp, cap=hit.as_dict(),
                        direct=hit.amount if direct else None, fixed=s.fixed)
            if segment == 1:
                self._emit(u, "first_hit")
            self._emit(u, "hit")
            self._emit(t, "received")
            if hit.amount + s.fixed > 0:
                self._emit(u, "damage")
            if s.lifesteal_pct:
                heal = lifesteal(dealt.lifesteal_base, Fraction(s.lifesteal_pct, 100), u.hp, u.max_hp)
                self._heal(u, heal.requested, "lifesteal")
            self._grades(t, s.hit_grade, "hit_grade")
            self._energy(u, s.hit_energy, "on_hit")
            self._heal(t, t.heal_on_hits.get(segment, 0), "on_receive")
            self._drain()
        if len(hits) < s.hits:
            self._emit(u, "miss")
            self._drain()
        used = self.counters.get(t.uid, 0)
        if t.counter is not None and (t.counter_limit is None or used < t.counter_limit):
            self.counters[t.uid] = used + 1
            self._enqueue(1-action.side, Command("skill", t.counter), "counter", action.depth+1)
        return "hit"
