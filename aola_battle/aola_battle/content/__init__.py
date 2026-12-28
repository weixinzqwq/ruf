"""Small offline examples. Numeric setup is illustrative, not live PvP balance."""
from ..domain import Rules, Skill, Unit


def example_teams():
    def lineup(prefix):
        return [
            Unit(prefix+"1", "巡风", 560, 560, 138, [
                Skill(1, "破阵", 10, 6, power=56, hits=2, hit_grade={"defense": -1}),
                Skill(2, "疾袭", 18, 3, power=105, critical=20, energy=2),
                Skill(3, "聚能盾", 14, 3, shield=120, shield_cap=200, cooldown=3, no_repeat=True),
            ], attack=180, defense=155, end_energy=2, energy_max=6),
            Unit(prefix+"2", "磐石", 730, 730, 105, [
                Skill(4, "震荡", 10, 8, power=110),
                Skill(5, "反震", 12, 4, power=32),
                Skill(6, "恢复", 9, 2, heal=180, cooldown=3),
            ], attack=160, defense=190, counter=1, counter_limit=1),
        ]
    return [lineup("A"), lineup("B")]


def demo(seed=0, max_rounds=50):
    from ..core import Battle
    return Battle(example_teams(), Rules(max_rounds=max_rounds, rolls=(217, 236, 255)), seed)
