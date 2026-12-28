"""Isolate observed suit 1343 from the dragon's other passives and soul cards."""
from unittest import TestCase

from aola_battle import Battle, Command, Rules, Skill, Unit
from aola_battle.content.catalog import holy_sacrifice
from aola_battle.content import dragon_gear as gear
from aola_battle.replay import record, replay


WAIT = Command("skip")
USE = Command("skill")
SWAP = Command("switch", 1)
BACK = Command("switch", 0)


def dragon(form=5672, power=15047):
    return gear.equip(Unit("d", "龙", 50000, 50000, 200, [], form=form, sp_attack=power))


def enemy(uid, **options):
    return Unit(uid, uid, 2000, 2000, 100, [Skill(1, "攻击", 10, 8, **options)])


def step(battle, right, left=WAIT):
    battle.step({side: (left, right)[side] for side in battle.request.sides}, battle.request.id)
    return battle.current(0)


class DragonGearTests(TestCase):
    def test_equipment_binds_observed_lv3_pieces_without_adding_panel_twice(self):
        a = dragon()
        self.assertEqual(a.equipment, ("26163", "26171", "26159", "26167"))
        self.assertNotIn(gear.DOMAIN, a.effects)
        self.assertEqual(gear.equip(a).sp_attack, 15047)
        for form in (5672, 5673):
            b = Battle([[dragon(form)], [enemy("x")]], Rules())
            self.assertEqual({k: e.turns for k, e in b.current(0).effects.items()},
                             {gear.DOMAIN: 999, gear.SWORD: 999, gear.DREAM: 999})
        with self.assertRaises(ValueError):
            gear.equip(enemy("a"))

    def test_domain_blocks_first_attack_of_each_opponent_without_spending_generic_block(self):
        a = dragon(5673)
        a.block = 1
        b = Battle([[a], [enemy("x", damage=10, hits=3), enemy("y", damage=5)]], Rules())
        self.assertEqual(step(b, USE).block, 1)
        self.assertEqual(b.current(1).skills[0].pp, 7)
        self.assertFalse(any(e["kind"] == "accuracy" for e in b.events))
        self.assertEqual(step(b, USE).block, 0)
        self.assertEqual(step(b, USE).hp, 49970)
        step(b, SWAP)
        self.assertNotIn(gear.SHIELD, b.current(0).effects)
        self.assertEqual(step(b, USE).hp, 49970)
        self.assertEqual(step(b, USE).hp, 49965)
        self.assertEqual([e["attacker"] for e in b.events if e["kind"] == "star_domain"], ["x", "y"])
        replay(record(b))

    def test_combo_after_first_attack_and_nonattack_does_not_consume(self):
        x = enemy("x", combo=1, damage=10, hits=2)
        x.skills.append(Skill(2, "属性", 15, 1, heal=1))
        b = Battle([[dragon(5673)], [x]], Rules())
        step(b, Command("skill", 1))
        self.assertEqual(step(b, USE).hp, 49980)
        self.assertEqual([e["source"] for e in b.events if e["kind"] == "use"],
                         ["normal", "normal", "combo"])
        replay(record(b))

    def test_domain_tracks_the_instance_across_switches_and_clone(self):
        b = Battle([[dragon(5673)], [enemy("x", damage=3), enemy("y", damage=3)]], Rules())
        copy = b.clone()
        self.assertEqual(step(b, USE).hp, 50000)
        self.assertFalse(copy.current(0).gear_state)
        step(b, SWAP)
        step(b, BACK)
        self.assertEqual(step(b, USE).hp, 49997)
        self.assertEqual(step(copy, USE).hp, 50000)
        replay(record(b))

    def test_reentry_regrants_effects_but_preserves_first_attack_memory(self):
        b = Battle([[dragon(), enemy("bench")], [enemy("x", damage=3)]], Rules())
        step(b, USE)
        step(b, WAIT, SWAP)
        self.assertFalse(b.teams[0][0].effects)
        u = step(b, USE, BACK)
        self.assertEqual(u.hp, 49997)
        self.assertEqual(u.effects[gear.DOMAIN].turns, 998)
        replay(record(b))

    def test_suit_shield_expires_after_second_round_even_if_not_fully_spent(self):
        x, y = enemy("x"), enemy("y", damage=60, combo=1)
        b = Battle([[dragon(power=50000)], [x, y]], Rules())
        step(b, SWAP)
        u = step(b, USE)
        self.assertEqual([e["absorbed"] for e in b.events if e["kind"] == "damage"], [60])
        self.assertEqual((u.shield, u.shield_max, u.hp), (0, 0, 50000))
        replay(record(b))

    def test_guard_two_turns_and_cooldown(self):
        b = Battle([[dragon(power=50000)], [enemy("x"), enemy("y")]], Rules())
        self.assertNotIn(gear.SHIELD, b.current(0).effects)
        u = step(b, SWAP)
        self.assertEqual((u.grades["defense"], u.grades["sp_defense"]), (1, 1))
        self.assertEqual((u.shield, u.shield_max, u.effects[gear.SHIELD].turns), (15000, 15000, 1))
        step(b, BACK)
        self.assertNotIn(gear.SHIELD, u.effects)
        self.assertEqual((u.shield, u.shield_max), (0, 0))
        self.assertEqual(u.grades["defense"], 1)
        step(b, SWAP)
        self.assertEqual((u.grades["defense"], u.grades["sp_defense"]), (2, 2))
        replay(record(b))

    def test_replacement_grants_guard_but_initial_and_revive_do_not(self):
        a = dragon(power=10000)
        a.shield = a.shield_max = 9999
        a.skills.append(Skill(3, "攻击", 12, 3, damage=3000))
        x = enemy("x")
        x.revive = 1
        b = Battle([[a], [x, enemy("y")]], Rules())
        step(b, WAIT, USE)
        self.assertNotIn(gear.SHIELD, b.current(0).effects)
        step(b, WAIT, USE)
        self.assertEqual(b.request.kind, "replace")
        u = step(b, SWAP)
        self.assertEqual(u.shield, 7260)
        self.assertEqual(u.shield_max, 7260)
        replay(record(b))

    def test_domain_and_remaining_turns_survive_transformation(self):
        a = dragon()
        a.skills.append(holy_sacrifice(99, 1))
        a.transformation = dragon(5673)
        a.transformation.skills.append(Skill(2, "属性", 15, 1, heal=1))
        b = Battle([[a, enemy("bench")], [enemy("x", damage=20)]], Rules())
        self.assertEqual(step(b, USE).hp, 50000)
        new = step(b, USE, USE)
        self.assertEqual(new.form, 5673)
        self.assertEqual(new.effects[gear.DOMAIN].turns, 998)
        self.assertEqual(b.request.kind, "extra")
        self.assertEqual(step(b, WAIT, USE).hp, 51980)
        self.assertEqual(len([e for e in b.events if e["kind"] == "star_domain"]), 1)
        replay(record(b))

    def test_dream_and_sword_in_formula_and_speed(self):
        a = dragon(power=10000)
        a.skills.append(Skill(1, "攻击", 10, 8, power=10, special=True))
        x = enemy("x")
        x.sp_defense = 9000
        b = Battle([[a], [x]], Rules())
        step(b, WAIT, USE)
        action = next(e for e in b.events if e["kind"] == "action" and e["uid"] == "d")
        trace = next(e["trace"] for e in b.events if e["kind"] == "formula")
        self.assertEqual(action["speed"], 300)
        self.assertEqual(trace["inputs"]["attack"], 10000)
        self.assertEqual(int(trace["D"]), 16500)
        self.assertEqual(trace["inputs"]["penetration"], 50)
        self.assertEqual(int(trace["S"]), 4500)
        replay(record(b))

    def test_clearing_999_effects_disables_domain_dream_and_sword(self):
        x = enemy("x", damage=40)
        x.skills.append(Skill(2, "清除", 1, 1, dispel="buff"))
        b = Battle([[dragon()], [x]], Rules())
        u = step(b, Command("skill", 1))
        self.assertFalse(u.effects)
        self.assertEqual(gear.stat(u, "speed"), 200)
        mods = {}
        gear.modify_hit(u, mods)
        self.assertEqual(mods, {})
        self.assertEqual(step(b, USE).hp, 49960)
        replay(record(b))

    def test_unrelated_equipment_is_inert(self):
        a = dragon()
        a.equipment = ("26163",)
        b = Battle([[a], [enemy("x"), enemy("y", damage=3)]], Rules())
        self.assertFalse(step(b, SWAP).effects)
        self.assertEqual(step(b, USE).hp, 49997)
        replay(record(b))
