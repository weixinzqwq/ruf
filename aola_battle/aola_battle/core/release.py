"""One release resolves entirely before independent actions can run."""
from dataclasses import replace
from fractions import Fraction

from ..domain import Command
from ..content import bonuses, dragon_gear, du, du_loadout, du_moves, xihe
from ..formula import HitInput, UnresolvedRule, cap_hits, direct_damage, lifesteal
from ..formula.settlement import exact
from .effects import adjusted


class Releases:
    @staticmethod
    def _payable(u, s):
        return (not s.passive and (s.pp is None or s.pp > 0) and s.cd == 0 and s.energy <= u.energy
                and (s.sacrifice or s.hp_cost + u.hp*s.hp_cost_pct//100 < u.hp)
                and (s.uses_left is None or s.uses_left > 0))

    def _blocked(self, u, t):
        if bonuses.block(self, u, t):
            return True
        if t.equipment and dragon_gear.block_first_attack(self, u, t):
            return True
        if t.block:
            t.block -= 1
            self._book(t, "block")
            return True
        if "spirit_shield" in t.effects:
            del t.effects["spirit_shield"]
            self._book(t, "spirit_shield")
            return dragon_gear.immunity(self, u, t, "spirit_shield", 75)
        return False

    def _outcome(self, u, s, status, automatic):
        if status in s.cd_on and s.cooldown and not automatic:
            s.cd = s.cooldown
        self._event("outcome", uid=u.uid, skill=s.id, status=status)
        self._book(u, status)

    def _use(self, action):
        side = action.side
        u, t = self.current(side), self.current(1-side)
        s = u.skills[action.command.index]
        auto = action.source in ("counter", "combo", "shadow")
        if self._controlled(u):
            if not auto:
                u.last_skill = None
            return self._outcome(u, s, "control", auto)
        if not auto and not self._payable(u, s):
            return self._outcome(u, s, "resource", auto)
        if not auto:
            # L3b 13266: temporary 5226 pays its own HP and still shows 6/6.
            if s.pp is not None and not (s.id in du_moves.IMMORTAL_COSTS and u.transformation
                                         and not u.gear_state.get("body_lost")):
                s.pp -= 1
            if s.no_repeat and u.last_skill == s.id:
                return self._outcome(u, s, "repeat", auto)
            u.last_skill = s.id
            u.energy -= s.energy
            if not s.hp_on_hit:
                u.hp = max(0, u.hp-s.hp_cost-u.hp*s.hp_cost_pct//100)
            if s.uses_left is not None:
                s.uses_left -= 1
            if s.id in du_moves.IMMORTAL_COSTS and "mtsk" in u.gear_state:
                du.pay(self, u, s)
        s.uses += 1
        self.acted.add(u.uid)
        self._release += 1
        self._parent = self._event("use", uid=u.uid, skill=s.id,
                                   release=self._release, source=action.source)
        self._book(u, "use_cost")
        if "strong_hit" in u.effects:
            del u.effects["strong_hit"]
            self._book(u, "strong_hit")
            mods = dict(s.multipliers)
            mods["Y"] = exact(mods.get("Y", 0)) + Fraction(1, 2)
            attack_skill = replace(s, multipliers=mods)
        else:
            attack_skill = s
        self._energy(u, u.on_use_energy, "on_use")
        self._emit(u, "use")
        self._drain()
        if action.source == "exile":
            success = xihe.exile(self)
            return self._outcome(u, s, "used" if success else "no_target", auto)
        if s.transform:
            from ..content.sacrifice import transform
            success = transform(self, side)
            return self._outcome(self.current(side), s, "used" if success else "no_ally", auto)

        attacking = bool(s.damage or s.power or s.fixed)
        if attacking and "cbf_1394" in u.effects:
            del u.effects["cbf_1394"]
            self._book(u, "shadow")
            self._enqueue(side, action.command, "shadow", action.depth+1)
        if action.source == "shadow" and any(move.id == 460077 for move in u.skills):
            mods = dict(attack_skill.multipliers)
            mods["Y"] = exact(mods.get("Y", 0)) + Fraction(1, 10)
            attack_skill = replace(attack_skill, multipliers=mods)
        result = "used"
        if attacking and self._blocked(u, t):
            self._event("blocked", uid=t.uid, skill=s.id)
            result = "blocked"
        elif attacking:
            result = self._attack(action, u, t, attack_skill, auto)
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
            if u.passive_id == xihe.PASSIVE:
                xihe.after_use(self, u, t, s)
            elif u.passive_id in (490004, 500005):
                du_moves.after_use(self, u, s)
            elif u.passive_id in (330080, 330085):
                from ..content import dragon
                dragon.after_use(self, u, t, s)
            self._energy(t, -s.drain_energy, "drain_energy")
            if s.drain_pp:
                for target_skill in t.skills:
                    if target_skill.pp is not None:
                        target_skill.pp = max(0, target_skill.pp - s.drain_pp)
                self._book(t, "drain_pp")
            if s.extra and not auto:
                self._extras.append((side, u.uid, "skill"))
        if action.source != "combo" and (not s.combo_on_hit or result == "hit"):
            for _ in range(s.combo):
                self._enqueue(side, action.command, "combo", action.depth+1)
        if s.recoil:
            self._damage(u, s.recoil, "recoil")
        self._outcome(u, s, result, auto)

    def _roll_hits(self, u, t, s, count, schedule):
        # Live multi-hit effects resume the generator after each settled segment.
        grades = t.grades.copy()
        hits = []
        for i in range(1, count+1):
            landed = self._roll("accuracy", s.accuracy)
            self._event("accuracy", uid=u.uid, target=t.uid, segment=i, landed=landed)
            if not landed:
                break
            bonuses.attack(self, u, t, s, i)
            if s.power:
                atk, defense = ("sp_attack", "sp_defense") if s.special else ("attack", "defense")
                modifiers = {"R": 1, "resistance": 0, **s.multipliers}
                if "du_reduce" in t.effects:
                    modifiers["V"] = exact(modifiers.get("V", 1)) * (1 - exact(t.effects["du_reduce"].amount)/100)
                if u.passive_id in (490004, 500005):
                    du_moves.before_roll(self, u, t, s, i, modifiers)
                rate = bonuses.critical_rate(self, u, t, s.critical)
                if "cbf_1322" in t.effects:
                    rate = max(0, rate - t.effects["cbf_1322"].amount)
                critical = self._roll("critical", rate)
                rolls = self.rules.rolls
                roll = rolls[self._draw("damage_roll", len(rolls))] if len(rolls) > 1 else rolls[0]
                bonuses.modify_hit(self, u, t, s, modifiers)
                defense_grade = grades[defense]
                if u.passive_id == xihe.PASSIVE:
                    defense_grade = xihe.modify_hit(u, t, s, modifiers, defense_grade)
                elif u.passive_id in (490004, 500005):
                    defense_grade = du_moves.modify_hit(u, t, s, modifiers, defense_grade)
                    du_loadout.modify_power(u, modifiers)
                if u.equipment and s.special:
                    dragon_gear.modify_hit(u, modifiers)
                if u.cards and u.passive_id not in (490004, 500005):
                    from ..content import dragon_cards
                    dragon_cards.modify_power(u, modifiers)
                if "power_up" in u.effects:
                    modifiers["b"] = exact(modifiers.get("b", 0)) + Fraction(u.effects["power_up"].amount, 100)
                if u.passive_id or t.passive_id:
                    from ..content import dragon
                    dragon.modify_hit(u, t, s, modifiers)
                if s.hp_scaling:
                    # Provisional simulation only. The skill text gives a cap, not a linear curve.
                    modifiers["Y"] = exact(modifiers.get("Y", 0)) + Fraction(t.hp, t.max_hp)
                grade = s.target_attack_grade
                if s.grade_bonus:
                    grade = min(6, u.grades[atk] + s.grade_bonus)
                for key, value in (("attack_factor", dragon_gear.percent(u, atk)),
                                   ("defense_factor", dragon_gear.percent(t, defense))):
                    if value:
                        modifiers[key] = exact(modifiers.get(key, 1)) + Fraction(value, 100)
                if dragon_gear.flat(u, atk):
                    modifiers["before_grade"] = exact(modifiers.get("before_grade", 0)) + dragon_gear.flat(u, atk)
                trace = direct_damage(HitInput(
                    level=u.level, power=s.power, attack=getattr(u, atk),
                    defense=getattr(t, defense),
                    attack_grade=u.grades[atk], defense_grade=defense_grade,
                    as_attack_grade=grade, critical=critical, r=roll, **modifiers))
                hits.append(trace.W)
                self._event("formula", uid=u.uid, target=t.uid, segment=i, trace=trace.as_dict())
            else:
                hits.append(s.damage)
            if (u.passive_id or s.hp_scaling) and count > 1:
                yield schedule[i-1] if schedule else cap_hits(hits, None, t.hit_cap)[0]
                hits.clear()
                grades = t.grades.copy()
                continue
            new = adjusted(grades, s.hit_grade)
            if "lock" not in t.effects:
                if "protect" in t.effects:
                    new = {k: max(grades[k], v) for k, v in new.items()}
                grades = new
        yield from cap_hits(hits, t.skill_cap, t.hit_cap)

    def _cap_schedule(self, action, t, s, auto):
        # Proportional caps depend on the whole release, but later raw values can
        # depend on earlier HP loss. Accept only a self-consistent integer schedule.
        schedule = ()
        for _ in range(12):
            probe = self.clone()
            actor, target = probe.current(action.side), probe.current(1-action.side)
            start = len(probe.events)
            probe._attack(action, actor, target, s, auto, schedule=schedule)
            raw = [Fraction(e["trace"]["W"]) for e in probe.events[start:] if e["kind"] == "formula"]
            planned = cap_hits(raw, t.skill_cap, t.hit_cap)
            if [x.amount for x in planned] == [x.amount for x in schedule]:
                return planned
            schedule = planned
        raise UnresolvedRule("R05", "HP scaling and proportional cap", "segment", "W", t.uid)

    def _attack(self, action, u, t, s, auto, *, schedule=None):
        count = s.hits + int(s.extra_if_healthier and t.hp*u.max_hp > u.hp*t.max_hp)
        if (schedule is None and s.power and count > 1 and t.skill_cap is not None
                and (u.passive_id or s.hp_scaling)):
            schedule = self._cap_schedule(action, t, s, auto)
        segment = total = overflow = 0
        for segment, hit in enumerate(self._roll_hits(u, t, s, count, schedule), 1):
            if segment == 1 and not auto and s.hp_on_hit:
                u.hp = max(0, u.hp - s.hp_cost - u.hp*s.hp_cost_pct//100)
                self._book(u, "on_hit_cost")
            direct = bool(s.damage or s.power)
            if direct:
                if u.passive_id == xihe.PASSIVE:
                    xihe.before_direct(self, u, t, s)
                elif u.passive_id in (490004, 500005):
                    du_moves.before_direct(self, u, t, s, segment)
                dealt = self._damage(t, hit.amount, "direct")
                total += hit.amount
                overflow += dealt.overflow
            if s.fixed:
                fixed = self._fixed_damage(t, s.fixed, "fixed")
                if not direct:
                    dealt = fixed
                if s.convert_to_shield:
                    if fixed.lost != s.fixed:
                        raise UnresolvedRule("R05-14", "partial fixed HP loss", "conversion", "shield")
                    u.shield_max = max(u.shield_max, s.shield_cap)
                    u.shield += min(s.fixed, max(0, s.shield_cap-u.shield))
                    self._book(u, "convert")
            self._event("hit", uid=u.uid, target=t.uid, release=self._release, skill=s.id,
                        segment=segment, amount=hit.amount+(fixed.amount if s.fixed else 0),
                        hp=t.hp, cap=hit.as_dict(), direct=hit.amount if direct else None,
                        fixed=fixed.amount if s.fixed else 0)
            if segment == 1:
                self._emit(u, "first_hit")
                if u.passive_id == xihe.PASSIVE:
                    xihe.first_hit(self, u, t, s)
                elif u.passive_id in (330080, 330085):
                    from ..content import dragon
                    dragon.first_hit(self, u, t, s)
                elif u.passive_id in (490004, 500005):
                    du_loadout.on_attack_hit(self, u, t)
                if xihe.TRACK in t.effects:
                    xihe.reduce_track(self, 1-action.side, "attack")
            if u.passive_id in (490004, 500005):
                du_moves.after_hit(self, u, t, s, segment)
            self._emit(u, "hit")
            self._emit(t, "received")
            if hit.amount or (s.fixed and fixed.amount):
                self._emit(u, "damage")
            if s.lifesteal_pct:
                heal = lifesteal(dealt.lifesteal_base, Fraction(s.lifesteal_pct, 100), u.hp, u.max_hp)
                self._heal(u, heal.requested, "lifesteal")
            self._grades(t, s.hit_grade, "hit_grade")
            self._energy(u, s.hit_energy, "on_hit")
            self._heal(t, t.heal_on_hits.get(segment, 0), "on_receive")
            self._drain()
            if u.passive_id in (330080, 330085, xihe.PASSIVE) and hit.amount and dragon_gear.offensive_suit(u):
                from ..content import dragon
                dragon.execute(self, u, t)
        if segment < count:
            self._emit(u, "miss")
            self._drain()
        if not segment:
            return "miss"
        if t.bonuses.get("tote") == 60:
            self._heal(t, min(7500, (t.max_hp - t.hp)*15//100), "xdwct_60")
            self._drain()
        if u.passive_id in (490004, 500005):
            du_moves.after_attack(self, action, u, t, s, total, overflow)
        if total and u.passive_id == 330085:
            from ..content import dragon
            dragon.after_damage(self, action.side, u, t, total)
        if overflow and s.overflow_limit and not t.hp:
            self.pending_overflow[1-action.side] = (u.uid, min(overflow, s.overflow_limit))
        used = self.counters.get(t.uid, 0)
        if t.counter is not None and (t.counter_limit is None or used < t.counter_limit):
            self.counters[t.uid] = used + 1
            self._enqueue(1-action.side, Command("skill", t.counter), "counter", action.depth+1)
        return "hit"
