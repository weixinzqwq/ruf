from random import Random
from unittest import TestCase

from aola_battle import Rules, Skill, Unit
from rl.baselines import first_legal, random_legal
from rl.env import BattleEnv


class Smoke(TestCase):
    def run_episode(self, seed, first_side):
        env = BattleEnv(Rules(max_rounds=10))
        rng = Random(seed + 2222)
        teams = [[Unit(str(i), "synthetic", 80, 80, 100,
                       [Skill(1, "empty", 0, 0), Skill(2, "hit", 1, None, damage=40)])]
                 for i in range(2)]
        obs = env.reset(seed, teams)
        decisions = []
        while env.result() is None:
            actions = {}
            for side, view in enumerate(obs):
                if 0 in view.required:
                    action = first_legal(view) if side == first_side else random_legal(view, rng)
                    self.assertTrue(view.mask[action.index])
                    if side == first_side:
                        self.assertEqual(action.index, 1)
                    actions[side] = action
            decisions.append(actions)
            obs, rewards, done, trunc, _ = env.step(actions)
        self.assertTrue(done and not trunc)
        return decisions, rewards

    def test_swapped_seats_reproducible(self):
        for seed in (1, 11, 99):
            for side in (0, 1):
                self.assertEqual(self.run_episode(seed, side), self.run_episode(seed, side))
