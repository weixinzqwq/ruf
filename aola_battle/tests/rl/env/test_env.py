from copy import deepcopy
from dataclasses import FrozenInstanceError
from random import Random
from unittest import TestCase

from aola_battle import Effect, Rules, Skill, Unit
from rl.baselines import random_legal
from rl.env import Action, BattleEnv


def lineup(size=2):
    return [[Unit(f"private-{side}-{i}", f"u{i}", 100, 100, 20,
                  [Skill(1, "attack", 10, None, damage=60), Skill(2, "rare", 5, 1)],
                  equipment=(f"e{i}",), cards=(f"c{i}",))
             for i in range(size)] for side in range(2)]


def play(env, *indices):
    return env.step({s: Action(env.observe(s).decision, i)
                     for s, i in enumerate(indices) if i is not None})


class Environment(TestCase):
    def test_v01_v02_v04_order_resources_and_padding(self):
        for side in (0, 1):
            env = BattleEnv(max_skills=3)
            teams = lineup(6)
            enemy = teams[1 - side]
            first = env.reset(0, teams)[side]
            enemy[1], enemy[4] = enemy[4], enemy[1]
            enemy[0].skills[1].pp = 0
            enemy[0].hp = 50
            enemy[0].effects["x"] = Effect("x", 3)
            enemy[0].grades["speed"] = 4
            enemy[0].energy = 3
            enemy[0].shield = enemy[0].shield_max = 25
            second = env.reset(0, teams)[side]
            self.assertEqual([u.name for u in second.teams[1]], ["u0", "u4", "u2", "u3", "u1", "u5"])
            self.assertEqual(second.teams[1][1], first.teams[1][4])
            u = second.teams[1][0]
            self.assertEqual((u.energy, u.shield, u.effects), (3, 25, (("x", 3),)))
            self.assertEqual(dict(u.grades)["speed"], 4)
            self.assertEqual((u.equipment, u.cards), (("e0",), ("c0",)))
            self.assertEqual(first.teams[1][0].skills[1].pp, 1)
            self.assertEqual((u.skills[0].pp, u.skills[1].pp, u.skills[2]), (None, 0, None))
            enemy[0].hp, enemy[0].max_hp = 100, 200
            updated = env.reset(0, teams)[side].teams[1][0]
            self.assertEqual((u.hp, u.max_hp, updated.hp, updated.max_hp), (50, 100, 100, 200))
            with self.assertRaises(FrozenInstanceError):
                u.hp = 0
            self.assertNotIn("private-", repr(second))
            with self.assertRaises(ValueError):
                BattleEnv(max_skills=1).reset(0, teams)

    def test_v03_v10_hidden_cd_and_bench(self):
        for side in (0, 1):
            enemy = 1 - side
            env = BattleEnv()
            original = env.reset(0, lineup(6))[side]
            branch = env.clone()
            active, bench = branch._battle.teams[enemy][:2]
            active.skills[0].cd = 2
            bench.skills[1].pp = bench.energy = 0
            bench.grades["speed"] = 5
            self.assertNotEqual(env.action_mask(enemy), branch.action_mask(enemy))
            self.assertEqual(env.observe(side), branch.observe(side))
            branch.receive_bench(side, enemy, 1, {"energy": 0})
            self.assertEqual(branch.observe(side).teams[1][1].energy, 0)
            self.assertEqual(branch.observe(side).teams[1][1].skills[1].pp, 1)
            self.assertEqual(branch.observe(enemy).teams[0][1].energy, 2)
            self.assertEqual(original, env.observe(side))
            with self.assertRaises(ValueError):
                branch.receive_bench(side, enemy, 1, {"cd:1": 3})
            self.assertEqual(original, branch.reset(0, lineup(6))[side])

    def test_v06_pending_choice_private_at_extra_decision(self):
        for side in (0, 1):
            teams = lineup(6)
            teams[side][0].skills[1].priority = 100
            teams[side][0].skills[1].extra = True
            states = []
            for enemy_choice in (0, 1, 3, 8):
                env = BattleEnv()
                start = env.reset(0, teams)
                indices = [enemy_choice, enemy_choice]
                indices[side] = 1
                obs, rewards, term, trunc, info = play(env, *indices)
                self.assertEqual(obs[side].kind, "extra")
                self.assertEqual(obs[side].required, (0,))
                self.assertFalse(any(obs[1-side].mask))
                states.append((start[side], obs[side], rewards, term, trunc, info))
            self.assertEqual(states, [states[0]] * len(states))

    def test_switch_keeps_last_departure_and_cd_policy(self):
        teams = lineup(6)
        env = BattleEnv()
        for i, skill in enumerate(teams[0][0].skills):
            skill.cd = 2
            skill.bench_cd = bool(i)
        teams[0][0].skills.append(Skill(3, "ready", 10, 3))
        teams[0][0].extra_entry = True
        env.reset(0, teams)
        play(env, 4, 1)
        obs, *_ = play(env, 3, 0)
        self.assertEqual(obs[0].kind, "extra")
        self.assertEqual([s.cd for s in obs[0].teams[0][0].skills], [2, 1, 0])
        self.assertEqual([s.cd for s in obs[1].teams[1][0].skills], [None] * 3)

    def test_100_seeds_all_masks_round_trip(self):
        decisions = 0
        for seed in range(100):
            rng = Random(1000 + seed)
            env = BattleEnv(Rules(max_rounds=8))
            views = env.reset(seed, lineup(6))
            while env.result() is None:
                actions = {}
                decisions += 1
                for side, view in enumerate(views):
                    expected = (env._battle.legal(side) if side in env._battle.request.sides else [])
                    actual = [env.decode(i) for i, enabled in enumerate(view.mask) if enabled]
                    self.assertCountEqual(actual, expected)
                    for command in actual:
                        self.assertEqual(env.decode(env.encode(command)), command)
                    if expected:
                        actions[side] = random_legal(view, rng)
                views, rewards, done, trunc, _ = env.step(actions)
                self.assertFalse(done and trunc)
                self.assertEqual(rewards, env.result() if done else (0, 0))
            self.assertFalse(any(views[0].mask + views[1].mask))
        self.assertGreaterEqual(decisions, 100)

    def test_v03_hidden_after_step_rewards_info_and_history(self):
        for side in (0, 1):
            outputs = []
            for cd in (0, 4):
                teams = lineup(6)
                teams[1-side][0].skills[0].cd = cd
                env = BattleEnv()
                env.reset(44, teams)
                views, rewards, term, trunc, info = play(env, 1, 1)
                outputs.append((views[side], rewards[side], term, trunc, info))
            self.assertEqual(outputs[0], outputs[1])

    def test_illegal_joint_and_stale_never_mutate_or_draw(self):
        env = BattleEnv()
        env.reset(17, lineup())
        control = env.clone()
        ok = Action(1, 0)
        for bad in ({0: ok}, {0: ok, 1: Action(0, 0)}, {0: ok, 1: Action(1, -1)},
                    {0: ok, 1: Action(1, 100)}, {0: ok, 1: Action(1, 2)},
                    {0: ok, 1: Action(1, False)}, {0: ok, 2: ok}):
            with self.assertRaises(ValueError):
                env.step(bad)
            self.assertEqual(env.observe(0), control.observe(0))
            self.assertEqual(env._battle.events, control._battle.events)
            self.assertEqual(env._battle.random.getstate(), control._battle.random.getstate())
        self.assertEqual(play(env, 0, 0), play(control, 0, 0))
        with self.assertRaises(ValueError):
            env.step({0: ok, 1: ok})

    def test_zero_pp_energy_control_and_truncation(self):
        teams = lineup()
        u = teams[0][0]
        u.skills[0].energy = 3
        u.skills[1].pp = 0
        teams[1][0].effects["sleep"] = Effect("sleep", 3, kind="control", chance=100)
        env = BattleEnv(Rules(max_rounds=1))
        obs = env.reset(0, teams)
        self.assertEqual([env.decode(i).kind for i, yes in enumerate(obs[0].mask) if yes],
                         ["switch", "item", "skip"])
        self.assertTrue(obs[1].mask[0])
        _, rewards, done, trunc, _ = play(env, 9, 0)
        self.assertEqual((rewards, done, trunc), ((0, 0), False, True))

    def test_d05_d09_terminal_rewards(self):
        for winner in (None, 0, 1):
            teams = lineup(1)
            attack = teams[0][0].skills[0]
            attack.damage = attack.recoil = 100
            if winner is not None:
                teams[winner][0].revive = 1
            env = BattleEnv()
            env.reset(3, teams)
            obs, rewards, term, trunc, _ = play(env, 0, 1)
            self.assertEqual(rewards, tuple(1 if s == winner else -1 for s in (0, 1)))
            self.assertEqual((term, trunc, obs[0].required), (True, False, ()))
            with self.assertRaises(ValueError):
                play(env, 0, 0)

    def test_d06_both_replace_before_both_enter(self):
        teams = lineup(3)
        attack = teams[0][0].skills[0]
        attack.damage = attack.recoil = 100
        env = BattleEnv()
        env.reset(0, teams)
        before, *_ = play(env, 0, 1)
        self.assertEqual((before[1].kind, before[1].required), ("replace", (0, 1)))
        for choice in (3, 4):
            with self.assertRaises(ValueError):
                play(env, choice, None)
            self.assertEqual(before[1], env.observe(1))
        after, *_ = play(env, 3, 4)
        self.assertEqual(after[0].active, (1, 2))

    def test_revival_counter_and_replacement(self):
        for revive in (0, 1):
            teams = lineup()
            teams[0][0].skills[0].hits = 2
            teams[1][0].revive = revive
            teams[1][0].counter = 0
            env = BattleEnv()
            env.reset(42, teams)
            obs, *_ = play(env, 0, 1)
            self.assertEqual(obs[1].kind, "normal" if revive else "replace")
            self.assertEqual(obs[1].required, (0, 1) if revive else (0,))
            self.assertEqual(len([e for e in obs[0].history if e.kind == "hit" and e.actor == (0, 0)]), 2)
            if revive:
                self.assertEqual(obs[1].teams[1][0].hp, 40)

    def test_m09_only_whole_skill_may_request_replacement(self):
        for hits in (1, 2):
            teams = lineup()
            target = teams[1][0]
            target.hp = 10
            target.heal_on_hits = {2: 5}
            attack = teams[0][0].skills[0]
            attack.hits, attack.damage = hits, 20 // hits
            env = BattleEnv()
            env.reset(1, teams)
            obs, *_ = play(env, 0, 1)
            self.assertEqual(obs[1].kind, "replace" if hits == 1 else "normal")
            self.assertEqual(obs[1].teams[0][0].hp, 0 if hits == 1 else 5)

    def test_h06_h27_extra_release_costs_rechecked_at_priority_250(self):
        for scenario, expected in (("miss", (5, 1, 900)), ("drain", (6, 1, 1000)),
                                   ("control", (6, 3, 1000)), ("slower", (5, 0, 900))):
            teams = lineup()
            unit = teams[0][0]
            unit.hp = unit.max_hp = 1000
            unit.energy = 3
            unit.skills = [Skill(10, "grant", 300, 1, extra=True),
                           Skill(11, "follow", 1, 6, energy=2, hp_cost=100, damage=1, accuracy=0)]
            enemy = teams[1][0]
            enemy.skills = [Skill(12, "interrupt", 249 if scenario == "slower" else 251, 1,
                                  drain_energy=2 if scenario in ("drain", "slower") else 0,
                                  debuff=Effect("sleep", 2, "control", 100) if scenario == "control" else None)]
            env = BattleEnv()
            env.reset(8, teams)
            obs, *_ = play(env, 0, 0)
            self.assertEqual((obs[0].trigger, obs[0].mask[1]), ("skill", True))
            self.assertEqual(obs[0].teams[0][0].skills[1].pp, 6)
            result, *_ = play(env, 1, None)
            u = result[0].teams[0][0]
            self.assertEqual((u.skills[1].pp, u.energy, u.hp), expected)

    def test_h03_h05_h22_h25_h26_sacrifice(self):
        for ally_alive in (True, False):
            teams = lineup(6)
            unit = teams[0][0]
            unit.energy = 3
            unit.form = 5672
            unit.skills = [Skill(330078, "old", 1, 1, 4),
                           Skill(330076, "same", 1, 1, 2, cd=2),
                           Skill(330082, "change", 300, 1, uses_left=1, transform=True)]
            unit.transformation = Unit("preview", "new", 100, 100, 20, [
                Skill(330083, "new", 10, 6), Skill(30, "other", 1, 2),
                Skill(330076, "same", 1, 2)], form=5673)
            if not ally_alive:
                for bench in teams[0][1:]:
                    bench.hp = 0
            env = BattleEnv()
            self.assertTrue(env.reset(5, teams)[0].mask[2])
            obs, *_ = play(env, 2, 1)
            view = obs[0]
            u = view.teams[0][0]
            if not ally_alive:
                self.assertEqual((view.kind, u.form, view.mask[2]), ("normal", 5672, False))
                continue
            self.assertEqual((view.kind, view.required, u.form, u.energy), ("extra", (0,), 5673, 3))
            self.assertEqual(view.mask[:3], (True, True, False))
            self.assertEqual((u.skills[0].pp, u.skills[2].pp, u.skills[2].cd), (6, 1, 2))
            self.assertEqual(view.teams[0][1].hp, 0)
            self.assertEqual(obs[1].teams[1][0].skills[2].cd, None)
            for index, pp in ((0, 5), (1, 6)):
                branch = env.clone()
                after, *_ = play(branch, index, None)
                self.assertEqual(after[0].teams[0][0].skills[0].pp, pp)
                self.assertEqual(view, env.observe(0))

    def test_form_snapshots_keep_width(self):
        before = lineup()
        after = deepcopy(before)
        changed = after[0][0]
        changed.form = 123
        changed.skills = [Skill(22 + i, "test", 1, 5) for i in range(4)]
        before[0][0].transformation = changed
        env = BattleEnv()
        old = env.reset(1, before)[0]
        new = env.reset(1, after)[0]
        self.assertEqual(len(old.mask), len(new.mask))
        self.assertFalse(old.mask[3])
        self.assertTrue(new.mask[3])
        self.assertEqual(new.teams[0][0].skills[3].id, 25)
