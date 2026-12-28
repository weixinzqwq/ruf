"""Synthetic singles tests for blocking, caps, shield, prevention and lifesteal."""

import unittest
from fractions import Fraction

from aola_battle import Battle, Command, Rules, Skill, Unit


def events(battle, kind, **fields):
    return [e for e in battle.events if e["kind"] == kind
            and all(e.get(k) == v for k, v in fields.items())]


def attack(battle):
    battle.step({0: Command("skill"), 1: Command("skip")}, battle.request.id)
    battle.audit()


class ComboCheckpoint(Battle):
    """Capture the queue before automatic scheduling without changing an action."""

    checkpoint = None

    def _next_action(self):
        if self.checkpoint is None and any(a.source == "combo" for a in self._actions):
            self.checkpoint = self.clone()
        return super()._next_action()


def duel(*, attacker=None, target=None, seed=1, rolls=(255,), **spec):
    a = dict(hp=1000, max_hp=1000, energy=4)
    a.update(attacker or {})
    b = dict(hp=1000, max_hp=1000)
    b.update(target or {})
    params = dict(critical=0, accuracy=100)
    params.update(spec)
    skill = Skill(1, "strike", 10, 4, **params)
    counter = Skill(2, "counter", 5, 2, damage=10, critical=0, accuracy=100)
    actor = Unit("a", "actor", speed=200, skills=[skill], **a)
    defender = Unit("b", "defender", speed=100, skills=[counter], **b)
    simulator = ComboCheckpoint if skill.combo else Battle
    battle = simulator([[actor], [defender]], Rules(rolls=rolls), seed=seed)
    attack(battle)
    return battle


class ProtectionTests(unittest.TestCase):
    def test_g01_direct_and_fixed(self):
        for spec in (dict(damage=500), dict(fixed=500)):
            battle = duel(target=dict(shield=300), **spec)
            b = battle.current(1)
            self.assertEqual((b.shield, b.hp), (0, 800))
            damage, = events(battle, "damage", uid="b")
            self.assertEqual((damage["absorbed"], damage["lost"]), (300, 200))

    def test_g02_g04_cap_before_shield_and_save(self):
        for cap in ("hit_cap", "skill_cap"):
            for hp, saves, after in [(1000, 0, 900), (100, 1, 1)]:
                battle = duel(damage=1000, target={cap: 400, "shield": 300, "hp": hp,
                                                   "prevention": saves})
                b = battle.current(1)
                self.assertEqual((b.shield, b.hp, b.prevention), (0, after, 0))
                damage, = events(battle, "damage", uid="b")
                self.assertEqual((damage["amount"], damage["absorbed"], damage["proposed"]),
                                 (400, 300, 100))
                self.assertEqual((damage["lost"], damage["prevented"]), (hp - after, saves))
                self.assertFalse(events(battle, "faint"))

    def test_g03_g05_full_shield_still_counters(self):
        for block in (0, 1):
            battle = duel(damage=500, target=dict(hp=100, shield=1000, block=block,
                                                  prevention=1, counter=0))
            b = battle.current(1)
            self.assertEqual((b.hp, b.shield, b.prevention), (100, 500 + block * 500, 1))
            self.assertEqual(battle.current(0).hp, 990 + block * 10)
            self.assertEqual(len(events(battle, "damage", uid="b")), 1 - block)
            self.assertEqual(len(events(battle, "action", source="counter")), 1 - block)
            self.assertEqual(len(events(battle, "enqueue", source="counter")), 1 - block)

    def test_g06_separate_caps(self):
        for cap, amount in (("hit_cap", 400), ("skill_cap", 133)):
            battle = duel(damage=1000, hits=3, target={cap: 400, "hp": 3000, "max_hp": 3000})
            self.assertEqual(battle.current(1).hp, 3000 - amount * 3)
            self.assertEqual([e["amount"] for e in events(battle, "damage")], [amount] * 3)
            self.assertEqual(len(events(battle, "hit")), 3)
            if cap == "skill_cap":
                self.assertEqual([Fraction(e["cap"]["allocated"]) for e in events(battle, "hit")],
                                 [Fraction(400, 3)] * 3)

    def test_g07_g10_g11_lifesteal(self):
        for damage, hp, shield, cap, lost, overflow, heal in [
            (500, 1000, 300, None, 200, 0, 250),
            (1000, 1000, 300, 400, 100, 0, 200),
            (500, 100, 0, None, 100, 400, 250),
        ]:
            battle = duel(damage=damage, lifesteal_pct=50, attacker=dict(hp=400),
                          target=dict(hp=hp, shield=shield, skill_cap=cap))
            self.assertEqual(battle.current(0).hp, 400 + heal)
            self.assertEqual(battle.teams[1][0].hp, hp - lost)
            dmg, = events(battle, "damage", uid="b")
            self.assertEqual((dmg["lifesteal_base"], dmg["overflow"]), (2 * heal, overflow))
            recovery, = events(battle, "heal", uid="a")
            self.assertEqual((recovery["requested"], recovery["actual"]), (heal, heal))

    def test_g08_g12_proportional_allocation(self):
        # Synthetic roll slots 0,1,2 after the entry draw, W = 850 * r / 255.
        for rolls, skill_cap, hit_cap, expected in [
            ((180, 90, 30), 500, None, [300, 150, 50]),
            ((180, 90, 30), 1200, None, [600, 300, 100]),
            ((240, 30, 30), 500, 300, [300, 50, 50]),
        ]:
            battle = duel(power=100, hits=3, seed=7, rolls=rolls, attacker=dict(attack=842),
                          target=dict(defense=84, skill_cap=skill_cap, hit_cap=hit_cap,
                                      hp=2000, max_hp=2000))
            self.assertEqual([e["lost"] for e in events(battle, "damage")], expected)
            self.assertEqual(battle.current(1).hp, 2000 - sum(expected))
            self.assertEqual([Fraction(e["cap"]["raw"]) for e in events(battle, "hit")],
                             [600, 300, 100] if hit_cap is None else [800, 100, 100])

    def test_g09_new_release_new_cap(self):
        battle = duel(damage=1000, hits=3, combo=1, target=dict(skill_cap=500, hit_cap=300))
        hits = events(battle, "hit")
        self.assertEqual([h["release"] for h in hits], [1] * 3 + [2] * 3)
        self.assertEqual([h["amount"] for h in hits], [166] * 6)
        self.assertEqual([Fraction(h["cap"]["allocated"]) for h in hits], [Fraction(500, 3)] * 6)
        self.assertEqual(battle.current(1).hp, 4)
        snapshot = battle.checkpoint
        self.assertEqual(snapshot.current(1).hp, 502)
        snapshot.run_until_pause()
        snapshot.audit()
        self.assertEqual(snapshot.events, battle.events)

    def test_g13_stop_at_first_miss(self):
        battle = duel(damage=1000, hits=3, accuracy=50, seed=12,
                      hit_grade={"defense": -1}, target=dict(skill_cap=400))
        self.assertEqual([e["landed"] for e in events(battle, "accuracy")], [True, False])
        self.assertEqual(len(events(battle, "random", purpose="accuracy")), 2)
        landed, = events(battle, "hit")
        self.assertEqual((Fraction(landed["cap"]["total"]), landed["amount"]), (1000, 400))
        self.assertEqual(battle.current(1).grades["defense"], -1)

    def test_g14_defense_changes_before_allocation(self):
        draws = []
        for cap, expected in [(None, [92, 113, 134]), (113, [30, 37, 44])]:
            battle = duel(power=100, hits=3, hit_grade={"defense": -1},
                          attacker=dict(attack=12000), target=dict(defense=12000, skill_cap=cap))
            self.assertEqual([e["lost"] for e in events(battle, "damage")], expected)
            self.assertEqual(battle.current(1).grades["defense"], -3)
            self.assertEqual(len(events(battle, "grade", uid="b")), 3)
            traces = [e["trace"] for e in events(battle, "formula")]
            self.assertEqual([Fraction(t["S"]) for t in traces], [12000, 9600, 8000])
            self.assertEqual([Fraction(t["W"]) for t in traces], [92, 113, 134])
            self.assertEqual(len(events(battle, "accuracy")), 3)
            draws.append([(t["inputs"]["critical"], t["inputs"]["r"]) for t in traces])
        self.assertEqual(draws[0], draws[1])

    def test_g16_independent_damage_reduction(self):
        for v, amount in [(1, 2500), (.7, 1750)]:
            battle = duel(power=100, attacker=dict(attack=992),
                          target=dict(defense=84, hp=3000, max_hp=3000),
                          multipliers=dict(X=1.5, Y=1, V=v))
            formula, = events(battle, "formula")
            self.assertEqual(Fraction(formula["trace"]["Qeff"]), Fraction(5, 2))
            self.assertEqual(battle.current(1).hp, 3000 - amount)

    def test_g17_fixed_damage_excluded(self):
        battle = duel(damage=1000, fixed=100, target=dict(hp=2000, max_hp=2000, skill_cap=400))
        self.assertEqual([e["amount"] for e in events(battle, "damage")], [400, 100])
        self.assertEqual(battle.current(1).hp, 1500)


class BlockTests(unittest.TestCase):
    def test_j01_costs(self):
        battle = duel(damage=500, target=dict(block=1), energy=2, hp_cost=100, hp_on_hit=True)
        a, b = battle.current(0), battle.current(1)
        self.assertEqual((a.skills[0].pp, a.energy, a.hp, b.hp, b.block), (3, 2, 1000, 1000, 0))
        self.assertEqual(len(events(battle, "use")), 1)
        self.assertEqual(len(events(battle, "blocked")), 1)
        self.assertEqual([e["status"] for e in events(battle, "outcome")], ["blocked"])
        self.assertFalse(events(battle, "accuracy"))

    def test_j02_whole_release(self):
        for block in (0, 1):
            battle = duel(damage=100, hits=3, hit_grade={"defense": -1},
                          target=dict(block=block, counter=0))
            b = battle.current(1)
            n = 3 * (1 - block)
            self.assertEqual((b.block, b.hp, b.grades["defense"]), (0, 1000 - n * 100, -n))
            self.assertEqual(len(events(battle, "damage", uid="b")), n)
            self.assertEqual(len(events(battle, "grade", uid="b")), n)
            self.assertEqual(len(events(battle, "enqueue", source="counter")), 1 - block)

    def test_j03_combo_after_block(self):
        battle = duel(damage=100, hits=3, energy=2, combo=1, target=dict(block=1))
        snapshot = battle.checkpoint
        self.assertEqual((snapshot.current(1).hp, snapshot.current(1).block), (1000, 0))
        self.assertEqual([e["release"] for e in events(battle, "use")], [1, 2])
        self.assertEqual([e["release"] for e in events(battle, "hit")], [2, 2, 2])
        combo, = events(battle, "action", source="combo")
        self.assertEqual(combo["priority"], 250)
        a = battle.current(0)
        self.assertEqual((a.skills[0].pp, a.energy, battle.current(1).hp), (3, 2, 700))
        snapshot.run_until_pause()
        snapshot.audit()
        self.assertEqual(snapshot.events, battle.events)

    def test_j04_block_before_accuracy_draw(self):
        battle = duel(damage=100, accuracy=50, seed=1, target=dict(block=1))
        self.assertFalse(events(battle, "accuracy"))
        self.assertFalse(events(battle, "random", purpose="accuracy"))
        replay = battle.clone()
        attack(battle)
        attack(replay)
        self.assertEqual(battle.events, replay.events)
        self.assertEqual([e["status"] for e in events(battle, "outcome")], ["blocked", "miss"])
        self.assertEqual(len(events(battle, "random", purpose="accuracy")), 1)
        self.assertEqual([e["landed"] for e in events(battle, "accuracy")], [False])

    def test_j05_on_use_and_repeat(self):
        battle = duel(damage=100, energy=2, no_repeat=True, hit_grade={"defense": -1},
                      attacker=dict(on_use_energy=1), target=dict(block=1))
        a = battle.current(0)
        self.assertEqual((a.skills[0].pp, a.energy), (3, 3))
        attack(battle)
        self.assertEqual((a.skills[0].pp, a.energy), (2, 3))
        self.assertEqual(battle.current(1).grades["defense"], 0)
        self.assertEqual([e["status"] for e in events(battle, "outcome")], ["blocked", "repeat"])
        energy = [(e["reason"], e["changes"]["energy"]) for e in events(battle, "ledger", uid="a")
                  if "energy" in e["changes"]]
        self.assertEqual(energy, [("use_cost", [4, 2]), ("on_use", [2, 3])])
