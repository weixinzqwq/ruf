"""Masked smoke policies. They take a single snapshot, never the coordinator."""
from random import Random

from .env import Action
from .observation import Observation


def first_legal(obs: Observation) -> Action:
    """Prefer skills in display order, then switches, item and skip."""
    return Action(obs.decision, obs.mask.index(True))


def random_legal(obs: Observation, rng: Random) -> Action:
    legal = [i for i, enabled in enumerate(obs.mask) if enabled]
    if not legal:
        raise ValueError("not this side's decision")
    return Action(obs.decision, rng.choice(legal))
