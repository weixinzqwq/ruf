from fractions import Fraction
from unittest import TestCase

from aola_battle import Battle, Command, Rules, Unit
from aola_battle.__main__ import run
from aola_battle.content import dragon, dragon_stats
from aola_battle.content.xihe import TRACK, practice, xihe
from aola_battle.domain import Effect, Skill
from aola_battle.replay import record, replay
from rl.env import Action, BattleEnv


def target(uid="t", defense=3000):
    return Unit(uid, uid, 300000, 300000, 1, [Skill(10, "tap", 1, None, damage=1)],
                defense=defense, sp_defense=defense, light=True, element=48)


def events(b, kind):
    return [e for e in b.events if e["kind"] == kind]


def step(b, *commands):
    b.step(dict(zip(b.request.sides, commands, strict=True)), b.request.id)


SKIP = Command("skip")
HIT = Command("skill")
SWAP = Command("switch", 1)


class XiheTests(TestCase):
    def test_pair_fate_block_sacrifice_and_replay(self):
        b = practice()
        self.assertEqual([s.id for s in b.current(0).skills],
                         [390111, 390114, 320142, 390113, 440133, 390115])
        self.assertNotIn(Command("skill", 1), b.legal(0))
        self.assertNotIn(Command("skill", 3), b.legal(0))
        step(b, HIT, Command("skill", 4))
        self.assertEqual(b.request.source, "fate")
        self.assertEqual(b.current(0).skills[0].pp, 5)
        self.assertEqual(events(b, "immunity")[0]["chance"], 50)
        self.assertFalse(events(b, "formula"))
        step(b, HIT)
        self.assertEqual(b.current(0).skills[0].pp, 4)
        self.assertEqual([e["skill"] for e in events(b, "hit")], [390111]+4*[330077])
        self.assertEqual(b.current(1).effects[TRACK].amount, 10)
        step(b, HIT, Command("skill", 5))
        self.assertEqual((b.current(1).form, b.request.source), (5673, "sacrifice"))
        self.assertEqual(b.current(1).effects[TRACK].amount, 10)
        self.assertEqual(b.current(1).ability_pct["sp_defense"], 15)
        step(b, HIT)
        self.assertEqual(len(events(b, "star_echo")), 1)
        self.assertEqual(len(events(b, "immunity")), 1)
        self.assertEqual((b.request.kind, b.current(0).hp), ("normal", 17908))
        self.assertEqual(b.current(1).effects[TRACK].amount, 8)
        step(b, Command("skill", 3), HIT)
        self.assertEqual(b.request.kind, "replace")
        self.assertEqual(events(b, "faint")[-1]["uid"], "xihe")
        self.assertEqual(b.current(1).effects[TRACK].amount, 7)
        step(b, SWAP)
        self.assertEqual(b.current(1).effects[TRACK].amount, 6)
        replay(record(b))

    def test_ignore_only_positive_defense_and_account_flat(self):
        for grade in (-3, 4):
            u = xihe(account={"guild_attack": 317, "trainer_attack": 2000})
            t = target()
            t.grades["sp_defense"] = grade
            b = Battle([[u], [t]], Rules())
            step(b, HIT, SKIP)
            values = events(b, "formula")[0]["trace"]["inputs"]
            self.assertEqual(values["defense_grade"], min(0, grade))
            self.assertEqual(values["penetration"], 50)
            self.assertEqual(Fraction(values["before_grade"]), 3817)
            self.assertEqual(events(b, "heal")[0]["requested"], 13857)

    def test_combo_cost_and_recalculate_missing_hp(self):
        b = Battle([[xihe()], [target()]], Rules())
        step(b, Command("skill", 2), SKIP)
        step(b, Command("skill", 2))
        self.assertEqual([e["source"] for e in events(b, "use")], ["normal", "combo", "extra", "combo"])
        self.assertEqual(b.current(0).skills[2].pp, 4)
        self.assertEqual(len(events(b, "heal")), 1)
        self.assertEqual(b.current(1).effects[TRACK].amount, 7)
        y = [Fraction(e["trace"]["inputs"]["Y"]) for e in events(b, "formula")]
        self.assertTrue(all(a < z for a, z in zip(y, y[1:])))
        self.assertEqual(sum(e["source"] == "additional" for e in events(b, "damage")), 4)

    def test_guard_repeat_and_moon(self):
        u = xihe(optional=(390110, 390112))
        u.hp -= 30000
        b = Battle([[u], [target()]], Rules())
        step(b, Command("skill", 2), SKIP)
        self.assertEqual([e["requested"] for e in events(b, "heal")], [4500, 5862])
        step(b, Command("skill", 2))
        self.assertEqual(events(b, "outcome")[-1]["status"], "repeat")
        self.assertEqual(b.current(0).skills[2].pp, 2)
        step(b, Command("skill", 4), SKIP)
        self.assertEqual(b.current(0).effects["power_up"].amount, 50)
        self.assertEqual(events(b, "damage")[-1]["amount"], 8794)
        self.assertFalse(events(b, "hit"))
        with self.assertRaises(ValueError):
            xihe(optional=(390112, 390112))

    def test_burst_and_execution_threshold(self):
        u, t = xihe(), target(defense=50000)
        u.energy, t.hp = 3, 59000
        b = Battle([[u], [t]], Rules())
        step(b, Command("skill", 3), SKIP)
        self.assertEqual(b.current(0).energy, 0)
        self.assertEqual(events(b, "formula")[0]["trace"]["used_attack_grade"], 4)
        self.assertEqual(events(b, "execute")[0]["skill"], 390113)
        self.assertEqual(b.result, (1, -1))

    def test_matchups_and_dawn(self):
        self.assertEqual(dragon_stats.effectiveness(38, 48), 1)
        self.assertEqual(dragon_stats.effectiveness(43, 32), 1)
        self.assertEqual(dragon_stats.effectiveness(32, 38), 1)
        self.assertEqual(dragon_stats.effectiveness(25, 38), Fraction(14, 5))
        self.assertEqual(dragon_stats.effectiveness(39, 38), Fraction(19, 5))
        b = Battle([[xihe()], [target()]], Rules())
        step(b, Command("skill", 4), SKIP)
        f = events(b, "formula")[0]["trace"]
        self.assertEqual(f["used_attack_grade"], 3)
        self.assertEqual(Fraction(f["inputs"]["Y"]), Fraction(233, 200))

    def test_track_zero_prevention_revive_and_received_heal(self):
        for effect in ("prevention", "revive", "heal"):
            t = target()
            if effect == "heal":
                t.heal_on_hits[1] = 2345
            else:
                setattr(t, effect, 1)
            b = Battle([[xihe()], [t]], Rules())
            v = b.current(1)
            v.effects[TRACK].amount = 1
            b._book(v, "last_layer")
            step(b, HIT, SKIP)
            self.assertNotIn(TRACK, v.effects)
            self.assertEqual(v.hp, {"prevention": 1, "revive": t.max_hp, "heal": 2345}[effect])
            self.assertEqual(v.prevention + v.revive, 0)
            b.audit()

    def test_track_end_heal_and_miss(self):
        u, t = xihe(), target()
        u.skills[0].accuracy = 0
        t.effects["regen"] = Effect("regen", 2, tick_hp=420)
        b = Battle([[u], [t]], Rules())
        v = b.current(1)
        v.effects[TRACK].amount = 1
        b._book(v, "last_layer")
        step(b, HIT, SKIP)
        self.assertEqual(v.effects[TRACK].amount, 1)
        step(b, HIT)
        self.assertEqual(v.hp, 420)
        b.audit()

    def test_fate_after_control_and_item(self):
        for command in (Command("item"), HIT):
            u = xihe()
            if command == HIT:
                u.effects["sleep"] = Effect("sleep", 2, kind="control", chance=100)
            b = Battle([[u], [target()]], Rules())
            step(b, command, SKIP)
            self.assertEqual((b.request.kind, b.request.source), ("extra", "fate"))
            step(b, HIT)
            self.assertEqual(b.current(0).skills[0].pp, 6 if command == HIT else 5)
            self.assertEqual(events(b, "action")[1]["priority"], 250)
            replay(record(b))

    def test_r11_item_fate_and_exile_keep_their_priorities(self):
        for choose_during_fate in (False, True):
            # Only the ordering of item relative to exile is known from R11.
            b = Battle([[xihe(), target("a1")], [target(), target("b1", 12000)]],
                       Rules(item_priority=110))
            exile = Command("skill", 5)
            if not choose_during_fate:
                step(b, exile, SKIP)
                self.assertFalse(events(b, "action"))
                step(b, Command("item"))
            else:
                step(b, Command("item"), SKIP)
            self.assertEqual(b.request.source, "fate")
            if choose_during_fate:
                step(b, exile)
            self.assertEqual(b.request.kind, "extra")
            self.assertNotIn(exile, b.legal(0))
            step(b, HIT)
            self.assertEqual([e["priority"] for e in events(b, "action")], [110, 250, 109])
            self.assertEqual([e["skill"] for e in events(b, "use")], [390111, 390115])
            self.assertEqual(b.request.kind, "replace")
            self.assertEqual(b.teams[0][0].skills[0].pp, 5)
            self.assertEqual(b.teams[0][0].skills[5].uses_left, 0)
            replay(record(b))

    def test_track_bypasses_shield_and_fixed_resistance(self):
        t = target()
        t.shield = t.shield_max = 100000
        t.effects["cbf_1176"] = Effect("cbf_1176", 999, amount=90)
        t.prevention = 1
        b = Battle([[xihe()], [t]], Rules())
        v = b.current(1)
        v.effects[TRACK].amount = 1
        b._book(v, "last_layer")
        step(b, HIT, SKIP)
        trace = events(b, "damage")[-1]
        self.assertEqual((trace["source"], trace["amount"], trace["absorbed"]), ("track", t.hp, 0))
        self.assertEqual((v.hp, v.prevention), (1, 0))
        self.assertEqual(v.shield, trace["shield_before"])

    def test_exile_entry_value_not_damage_stat(self):
        from aola_battle.content.xihe import entry_defenses
        b = practice()
        u = b.current(1)
        self.assertEqual(entry_defenses(u), 7847 + 6198)
        self.assertEqual(entry_defenses(u.transformation), 7847*3//2 + 6198*3//2)
        for teams in ([[xihe()], [target(), target("b1")]],
                      [[xihe(), target("a1")], [target()]]):
            self.assertNotIn(Command("skill", 5), Battle(teams, Rules()).legal(0))

    def test_exile_cancel_and_return_on_third_end(self):
        a = xihe()
        a.hp -= 5000
        b = Battle([[a, target("a1")], [target("t", 8000), target("b1")]], Rules())
        step(b, Command("skill", 5), HIT)
        self.assertEqual(b.request.sides, (0,))
        self.assertNotIn(Command("skill", 5), b.legal(0))
        step(b, HIT)
        self.assertEqual(b.request.sides, (0, 1))
        self.assertFalse(events(b, "faint"))
        self.assertEqual(len(events(b, "cancel")), 2)
        step(b, SWAP, SWAP)
        self.assertEqual(b.teams[0][0].exile_turns, 2)
        self.assertNotIn(Command("switch"), b.legal(0))
        step(b, SKIP, SKIP)
        step(b, SKIP, SKIP)
        self.assertEqual(b.teams[0][0].hp, a.hp)
        self.assertEqual(b.teams[0][0].energy, 2)
        self.assertIn(Command("switch"), b.legal(0))
        replay(record(b))

    def test_exiled_ally_does_not_prevent_elimination(self):
        t = target()
        t.hp = 1
        b = Battle([[xihe(), target("a1", 20000)], [t, target("b1", 20000)]], Rules())
        step(b, Command("skill", 5), SKIP)
        step(b, HIT)
        self.assertEqual(b.result, (1, -1))
        self.assertEqual([e["uid"] for e in events(b, "faint")], ["t"])
        replay(record(b))

    def test_exile_bench_ineligible_for_sacrifice(self):
        ally = target("a1", 20000)
        enemy = target("b1", 20000)
        b = Battle([[xihe(), ally], [dragon.star_dragon(), enemy]], Rules())
        step(b, Command("skill", 5), Command("skill", 5))
        step(b, SKIP)
        step(b, HIT)
        self.assertEqual(b.current(1).form, 5672)
        self.assertEqual(len(events(b, "sacrifice_failed")), 1)
        self.assertEqual(b.teams[1][1].exile_turns, 2)
        replay(record(b))

    def test_slot_mark_carries_and_recalls_once(self):
        b = Battle([[xihe(), target("a1")], [target(), target("t2")]], Rules())
        step(b, HIT, SWAP)
        self.assertEqual(b.current(1).effects[TRACK].amount, 11)
        self.assertNotIn(TRACK, b.teams[1][0].effects)
        step(b, HIT)
        step(b, SWAP, SKIP)
        self.assertEqual(b.current(1).effects[TRACK].amount, 8)
        dead = b.teams[0][0]
        dead.hp = 0
        b._book(dead, "fixture")
        b.fallen[0].append(dead.uid)
        for _ in range(8):
            step(b, SKIP, SKIP)
        self.assertEqual(dead.hp, dead.max_hp//2)
        self.assertEqual(len(events(b, "recall")), 1)
        self.assertEqual(b.request.kind, "replace")
        step(b, Command("switch"))
        self.assertNotIn(TRACK, b.current(1).effects)
        b.audit()

    def test_viewer_masks_and_track(self):
        env = BattleEnv()
        first, other = env.reset(1, [[xihe(), target("a1")], [target(), target("b1", 15000)]])
        self.assertEqual(other.teams[0][0].track, 12)
        self.assertFalse(first.mask[1])
        obs, *_ = env.step({0: Action(1, 5), 1: Action(1, env.encode(SKIP))})
        self.assertTrue(obs[0].mask[0])
        self.assertFalse(obs[0].mask[5])
        self.assertFalse(any(obs[1].mask))
        obs, *_ = env.step({0: Action(2, 0)})
        self.assertEqual(obs[0].teams[1][1].exile, 3)
        self.assertEqual(obs[1].teams[1][0].hp, 0)
        self.assertFalse(obs[0].mask[env.encode(Command("switch"))])

    def test_full_demo_optional_variants(self):
        for optional in (330077, 410055, 320094):
            b = run(practice(optional=optional))
            self.assertFalse(b.truncated)
            self.assertEqual(record(replay(record(b))), record(b))
