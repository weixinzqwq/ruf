from fractions import Fraction
from unittest import TestCase

from aola_battle import Battle, Command, Effect, Rules, Skill, Unit
from aola_battle.content import bonuses, dragon, dragon_gear, dragon_stats
from aola_battle.replay import record, replay
from rl.env import BattleEnv, Action


WAIT = Command("skip")


def enemy(uid="target", hp=500000, **kwargs):
    return Unit(uid, uid, hp, hp, 100, [Skill(99, "攻击", 1, None, damage=10)],
                sp_defense=12000, light=True, **kwargs)


def scene(*, slot=330077, targets=None, seed=7, hero=None):
    return Battle([[hero or dragon.star_dragon(optional=slot), enemy("ally", 10000), enemy("reserve")],
                   targets or [enemy()]], Rules(), seed)


def events(b, kind, **args):
    return [e for e in b.events if e["kind"] == kind and all(e.get(k) == v for k, v in args.items())]


def use(b, code, other=WAIT):
    u = b.current(0)
    command = Command("skill", next(i for i, s in enumerate(u.skills) if s.id == code))
    b.step({s: (command, other)[s] for s in b.request.sides}, b.request.id)
    return b.current(0)


class DragonTests(TestCase):
    def test_h03_h08_pending_sacrifice_rechecks_reserves_after_enemy_echo(self):
        for last in (False, True):
            # Faster star burst removes the first reserve before the mortal can sacrifice.
            hero = dragon.star_dragon()
            hero.gear_state["domain_blocked"] = ["rival"]
            hero.hp = hero.max_hp = 500000
            rival = dragon.star_dragon("rival").transformation
            rival.entry_energy = 6
            team = [hero, enemy("first", 1)]
            if not last:
                team.append(enemy("next", 30000))
            b = Battle([team, [rival]], Rules())
            v = use(b, 330082, Command("skill", 1))
            self.assertEqual(b.teams[0][1].hp, 0)
            self.assertEqual(v.form, 5672 if last else 5673)
            if last:
                self.assertEqual(v.skills[-1].uses_left, 0)
                self.assertEqual(b.request.kind, "normal")
            else:
                self.assertEqual(events(b, "sacrifice")[0]["uid"], "next")
                self.assertEqual(b.request.kind, "extra")
            replay(record(b))

    def test_element_and_live_resistances(self):
        foe = enemy(element=33)
        foe.skills[0] = Skill(15, "test", 1, None, power=50, special=True, element=33, fixed=100)
        a = dragon.star_dragon()
        a.gear_state["domain_blocked"] = ["target"]
        b = scene(hero=a, targets=[foe])
        use(b, 330082, Command("skill"))
        use(b, 330083)
        outbound = events(b, "formula", uid="dragon")[0]["trace"]["inputs"]
        inbound = events(b, "formula", uid="target")[0]["trace"]["inputs"]
        self.assertEqual(Fraction(outbound["R"]), Fraction(38, 10))
        self.assertEqual(Fraction(inbound["R"]), Fraction(7, 10))
        self.assertEqual(Fraction(inbound["resistance_delta"]), Fraction(2, 5))
        self.assertEqual(events(b, "hit", uid="target")[0]["fixed"], 70)
        replay(record(b))

    def test_steal_saturated_grade_does_not_reroll(self):
        a = dragon.star_dragon()
        a.grades = dict.fromkeys(a.grades, 6)
        t = enemy()
        t.grades = dict.fromkeys(t.grades, -3)
        b = scene(hero=a, targets=[t])
        use(b, 330077)
        rolls = len(events(b, "random", purpose="stolen_grade"))
        self.assertIn(rolls, (5, 6))
        self.assertEqual(sum(b.current(0).grades.values()), 48)
        self.assertEqual(sum(b.current(1).grades.values()), -24-rolls)
        replay(record(b))

    def test_cangyun_combo_one_per_release_and_one_energy_cost(self):
        b = scene()
        u = use(b, 330077)
        self.assertEqual([e["source"] for e in events(b, "use")], ["normal", "combo"])
        self.assertEqual([e["segment"] for e in events(b, "hit")], [1, 2, 1, 2])
        self.assertEqual(len(events(b, "heal", source="first_hit_heal")), 1)
        self.assertEqual(len(events(b, "random", purpose="suit_steal")), 1)
        self.assertEqual(u.energy, 2)
        self.assertTrue(all(e["trace"]["used_attack_grade"] >= 3 for e in events(b, "formula")))
        self.assertEqual(sum(b.current(1).grades.values()), -len(events(b, "random", purpose="stolen_grade")))
        replay(record(b))
        b = scene(targets=[enemy(block=1)])
        use(b, 330077)
        self.assertFalse(events(b, "hit"))
        self.assertFalse(events(b, "use", source="combo"))

    def test_star_echo_skips_bench_protections_and_precedes_replacement(self):
        bench = enemy("first", 300, prevention=1, revive=1, shield=300,
                      effects={"cbf_1176": Effect("cbf_1176", 999, amount=30)})
        b = scene(targets=[enemy(hp=10), bench, enemy("next")])
        use(b, 330082)
        use(b, 330083)
        self.assertEqual((b.request.kind, b.legal(1)), ("replace", [Command("switch", 2)]))
        u = b.teams[1][1]
        self.assertEqual((u.hp, u.shield, u.revive, u.prevention), (0, 300, 1, 1))
        self.assertEqual(events(b, "star_echo")[0]["target"], "first")
        replay(record(b))

    def test_burst_carries_only_after_entry_and_can_force_another_replacement(self):
        a = dragon.star_dragon()
        a.entry_energy = 7
        reserve = enemy("reserve1", 30000, entry_energy=2,
                        effects={"cbf_1176": Effect("cbf_1176", 999, amount=30)})
        b = scene(hero=a, targets=[enemy(hp=30), reserve, enemy("second")])
        use(b, 330082)
        use(b, 330084)
        self.assertEqual(len(events(b, "hit")), 8)
        self.assertEqual(events(b, "star_echo")[0]["amount"], 22500)
        self.assertEqual(b.teams[1][1].hp, 7500)
        self.assertFalse(events(b, "overflow"))
        self.assertEqual(b.request.kind, "replace")
        replay(record(b))
        b.step({1: Command("switch", 1)}, b.request.id)
        incoming, = events(b, "entry_passive", uid="reserve1")
        overflow, = events(b, "overflow")
        self.assertLess(incoming["seq"], overflow["seq"])
        self.assertEqual(overflow["amount"], 30000)
        self.assertEqual(events(b, "damage", source="overflow")[0]["amount"], 21000)
        self.assertEqual(b.teams[1][1].energy, 4)
        self.assertEqual(b.request.kind, "replace")
        b.step({1: Command("switch", 2)}, b.request.id)
        self.assertEqual(len(events(b, "overflow")), 1)
        self.assertEqual(b.current(1).hp, 500000)
        replay(record(b))

    def test_burst_revive_cancels_overflow(self):
        a = dragon.star_dragon()
        a.entry_energy = 6
        b = scene(hero=a, targets=[enemy(hp=1, revive=1), enemy("bench")])
        use(b, 330082)
        use(b, 330084)
        self.assertEqual(b.current(1).hp, 1)
        self.assertFalse(b.pending_overflow)
        self.assertEqual(len(events(b, "revive")), 1)
        replay(record(b))

    def test_precision_reduces_immunity_and_failed_rolls_consume_it(self):
        outcomes = {50: set(), 25: set()}
        for seed in range(12):
            for chance in outcomes:
                t = dragon.star_dragon("rival") if chance == 50 else enemy(
                    effects={"spirit_shield": Effect("spirit_shield", 3)})
                b = scene(slot=410055, targets=[t], seed=seed)
                use(b, 410055)
                immunity, = events(b, "immunity")
                self.assertEqual(immunity["chance"], chance)
                outcomes[chance].add(immunity["blocked"])
                use(b, 410055)
                self.assertEqual(len(events(b, "immunity")), 1)
                replay(record(b))
        self.assertEqual(outcomes, {50: {True, False}, 25: {True, False}})

    def test_star_loses_flat_attack_but_keeps_key_dream_and_final_damage(self):
        a = bonuses.equip(dragon.star_dragon(), keys=(13,), account=bonuses.EXAMPLE_ACCOUNT)
        b = scene(hero=a)
        self.assertEqual(dragon_gear.flat(b.current(0), "sp_attack"), 3817)
        v = use(b, 330082)
        self.assertEqual(dragon_gear.flat(v, "attack"), 0)
        self.assertEqual(dragon_gear.stat(v, "sp_attack"), 15045*206//100)
        use(b, 330083)
        trace = events(b, "formula")[0]["trace"]
        self.assertEqual(Fraction(trace["inputs"]["attack_factor"]), Fraction(206, 100))
        self.assertEqual(Fraction(trace["inputs"]["before_grade"]), 0)
        self.assertEqual(Fraction(trace["inputs"]["Z"]), Fraction(106, 100))
        self.assertEqual(Fraction(trace["D"]), 15045*Fraction(206, 100)*Fraction(5, 4))
        replay(record(b))

    def test_duel_transformation_and_custom_panel(self):
        for stats, base in ((None, 15045), (dict(dragon_stats.panel(5672), sp_attack=12000), 12000)):
            a = bonuses.equip(dragon.star_dragon(stats=stats), "E")
            b = scene(hero=a)
            self.assertEqual(dragon_gear.stat(b.current(0), "sp_attack"), a.sp_attack*150//100 + 3817)
            v = use(b, 330082)
            self.assertEqual(dragon_gear.stat(v, "sp_attack"), base*2)
            self.assertEqual(dragon_gear.flat(b.teams[0][2], "sp_attack"), 2317)
            self.assertIn(dragon_gear.SWORD, v.effects)
            use(b, 330083)
            trace = events(b, "formula")[0]["trace"]
            self.assertEqual(Fraction(trace["D"]), base*2*Fraction(5, 4))
            replay(record(b))

    def test_dynamic_cap_does_not_duplicate_effects_or_rng(self):
        b = scene(targets=[enemy(skill_cap=1000)])
        use(b, 330082)
        use(b, 330083)
        hits = events(b, "hit")
        self.assertLessEqual(sum(e["direct"] for e in hits), 1000)
        self.assertGreaterEqual(sum(e["direct"] for e in hits), 997)
        self.assertEqual(len(events(b, "random", purpose="suit_steal")), 1)
        for hit, formula in zip(hits, events(b, "formula"), strict=True):
            self.assertEqual(hit["cap"]["raw"], formula["trace"]["W"])
        replay(record(b))

    def test_execution_excludes_light_and_boss(self):
        for light, boss in ((True, False), (False, True), (False, False)):
            t = enemy(hp=16000)
            t.light, t.boss, t.sp_defense = light, boss, 100000
            b = scene(slot=410055, targets=[t])
            use(b, 410055)
            self.assertEqual(bool(events(b, "execute")), not (light or boss))
            replay(record(b))

    def test_e_panel_and_two_forms(self):
        b = scene()
        u = b.current(0)
        self.assertEqual((u.hp, u.sp_attack, u.energy, u.grades["sp_attack"]), (73517, 15047, 2, 1))
        self.assertEqual([s.id for s in u.skills], [330078, 330080, 330076, 330079, 330077, 330082])
        self.assertNotIn(Command("skill", 1), b.legal(0))
        self.assertNotIn(Command("skill", 3), b.legal(0))
        v = use(b, 330082)
        self.assertEqual((v.form, v.element, v.hp, v.energy), (5673, 50, 83517, 2))
        self.assertEqual([s.id for s in v.skills], [330083, 330084, 330085, 330076, 330077])
        self.assertEqual((b.request.kind, b.request.sides), ("extra", (0,)))
        self.assertNotIn(Command("skill", 2), b.legal(0))
        self.assertEqual(dragon_gear.stat(v, "sp_attack"), 30090)
        use(b, 330083)
        self.assertFalse(any(c.kind == "switch" for c in b.legal(0)))
        self.assertEqual(v.skills[0].pp, 5)
        replay(record(b))

    def test_dragon_dispel_order_and_repeat(self):
        a = dragon.star_dragon()
        for key, turns in (("old", 6), ("new", 7), ("long", 10), ("last", 9)):
            a.effects[key] = Effect(key, turns, "debuff")
        b = scene(hero=a)
        u = use(b, 330078)
        self.assertTrue({"old", "long", "power_up", "speed_up"} <= u.effects.keys())
        self.assertFalse({"new", "last"} & u.effects.keys())
        self.assertEqual((u.effects["power_up"].turns, u.effects["speed_up"].turns), (1, 2))
        use(b, 330078)
        self.assertNotIn("power_up", u.effects)
        self.assertEqual(u.skills[0].pp, 2)
        self.assertEqual(events(b, "outcome")[-1]["status"], "repeat")
        replay(record(b))

    def test_guard_is_cost_not_damage_and_no_repeat(self):
        u = dragon.star_dragon()
        u.hp = 50000
        u.shield = u.shield_max = 900
        b = scene(hero=u)
        a = use(b, 330076)
        self.assertEqual((a.shield, a.effects["protect"].turns), (900, 1))
        paid = events(b, "ledger", reason="use_cost")[0]
        self.assertEqual(paid["changes"]["hp"], [50000, 48500])
        self.assertGreater(a.hp, 48500)
        hp = a.hp
        use(b, 330076)
        self.assertEqual((a.hp, a.skills[2].pp), (hp, 0))
        replay(record(b))

    def test_oath_energy_and_immunity_before_accuracy(self):
        seen = set()
        for seed in range(15):
            b = scene(seed=seed)
            b.step({0: WAIT, 1: Command("skill")}, 1)
            b.step({0: WAIT, 1: WAIT}, 2)
            u = use(b, 330079, Command("skill"))
            self.assertEqual(u.energy, 2)
            self.assertNotIn("spirit_shield", u.effects)
            self.assertEqual(events(b, "grade", source="self")[0]["actual"]["evasion"], 0)
            self.assertTrue(all(g <= -1 for g in b.current(1).grades.values()))
            self.assertEqual(len(events(b, "random", purpose="spirit_shield")), 1)
            seen.add(len(events(b, "accuracy", uid="target")))
            replay(record(b))
        self.assertEqual(seen, {0, 1})

    def test_410055_vs_320094(self):
        for code, count in ((410055, 1), (320094, 2)):
            hero = dragon.star_dragon(optional=code)
            hero.hp = 30000
            b = scene(hero=hero)
            a = use(b, code)
            self.assertEqual(len(events(b, "hit")), count)
            self.assertEqual(len(events(b, "damage", source="additional")), 1)
            self.assertEqual(len(events(b, "heal", source="first_hit_heal")), 1)
            if code == 320094:
                self.assertIn("strong_hit", a.effects)
                self.assertIn("strong_hit", b.current(1).effects)
                use(b, 330076)
                self.assertNotIn("strong_hit", a.effects)
            else:
                self.assertEqual(events(b, "formula")[0]["trace"]["used_attack_grade"], 3)
            replay(record(b))
        b = scene(slot=320094)
        use(b, 320094)
        self.assertEqual(len(events(b, "hit")), 1)

    def test_star_per_segment_hp_and_single_target_echo(self):
        b = scene()
        use(b, 330082)
        use(b, 330083)
        hits = events(b, "hit")
        self.assertEqual(len(hits), 4)
        self.assertEqual(len(events(b, "heal", source="drain")), 1)
        self.assertEqual(len(events(b, "heal", source="first_hit_heal")), 1)
        self.assertEqual(len(events(b, "damage", source="additional")), 1)
        trace = events(b, "formula")
        self.assertTrue(all(e["trace"]["inputs"]["critical"] for e in trace))
        self.assertEqual([e["trace"]["inputs"]["penetration"] for e in trace], [50]*4)
        self.assertTrue(all(e["trace"]["P"] == "500" for e in trace))
        for e in trace:
            before = [x for x in events(b, "damage", uid="target") if x["seq"] < e["seq"]]
            hp = before[-1]["hp_after"] if before else 500000
            self.assertEqual(Fraction(e["trace"]["inputs"]["Y"]), Fraction(hp, 500000)+Fraction(1, 2))
        echo, = events(b, "star_echo")
        self.assertFalse(echo["bench"])
        self.assertEqual(echo["amount"], min(22500, sum(e["direct"] for e in hits)*44//100))
        replay(record(b))

    def test_idle_debuff_immunity_expires(self):
        b = scene()
        a = use(b, 330082)
        use(b, 330083)
        self.assertNotIn("eternal", a.effects)
        b.step({0: WAIT, 1: WAIT}, b.request.id)
        self.assertIn("eternal", a.effects)
        b._effect(a, Effect("sleep", 2, "control", 100), "target")
        self.assertNotIn("sleep", a.effects)
        use(b, 330076)
        self.assertNotIn("eternal", a.effects)

    def test_soul_cards_not_applied_twice(self):
        a = dragon.star_dragon(cards="BC", stats=dragon_stats.panel(5672), optional=410055)
        b = scene(hero=a)
        before = b.current(0).grades.copy()
        v = use(b, 330082)
        self.assertEqual(v.grades, before)
        self.assertEqual(v.cards, a.cards)
        use(b, 410055)
        self.assertEqual(Fraction(events(b, "formula")[0]["trace"]["P"]), Fraction(1167*160, 100))
        replay(record(b))

    def test_rl_visible_bench_and_form(self):
        b = scene(targets=[enemy(), enemy("bench", 50000)])
        env = BattleEnv()
        view = env.reset(7, [[dragon.star_dragon(), enemy("spare")], b.teams[1]])[0]
        self.assertFalse(view.mask[1])
        extra = env.step({0: Action(1, 5), 1: Action(1, env.encode(WAIT))})[0][0]
        self.assertEqual((extra.kind, extra.teams[0][0].form), ("extra", 5673))
        self.assertFalse(extra.mask[2])
        obs = env.step({0: Action(2, 0)})[0]
        self.assertLess(obs[0].teams[1][1].hp, 50000)
        self.assertEqual(obs[0].teams[1][1].hp, obs[1].teams[0][1].hp)
        self.assertIsNone(obs[1].teams[1][0].skills[0].cd)
