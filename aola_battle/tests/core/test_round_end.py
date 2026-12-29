"""Round-end boundaries, chained effects and death checks in singles."""
from unittest import TestCase

from aola_battle import Battle, Command, Effect, Rules, Skill, Unit
from aola_battle.replay import record, replay


SKIP = Command("skip")
SWAP = Command("switch", 1)


def member(uid, *effects, speed=100, **options):
    return Unit(uid, uid, 50, 100, speed, [Skill(1, "idle", 1, None)],
                effects={e.id: e for e in effects}, **options)


def play(b, left=SKIP, right=SKIP):
    b.step({0: left, 1: right}, b.request.id)


class RoundEndTests(TestCase):
    def test_end_loss_waits_for_ticks_and_is_not_an_attack(self):
        a = member("a", Effect("burn", 1, tick_hp=-30),
                   Effect("regen", 1, tick_hp=10, order=1),
                   Effect("loss", 1, trigger="end_loss", trigger_heal=5),
                   Effect("hit", 1, trigger="received", trigger_heal=45))
        b = Battle([[a], [member("b")]], Rules())
        play(b)
        self.assertEqual([e["source"] for e in b.events if e["kind"] in ("damage", "heal")],
                         ["burn", "regen", "loss"])
        self.assertEqual(b.current(0).hp, 35)
        replay(record(b))

    def test_track_zero_then_healing_orb_before_faint(self):
        a = member("a", Effect("cbf_1557", 999, amount=1), Effect("cbf_1429", 1, amount=25))
        b = Battle([[a], [member("b")]], Rules())
        play(b)
        self.assertEqual(b.current(0).hp, 25)
        self.assertFalse(b.current(0).effects)
        self.assertFalse(any(e["kind"] == "faint" for e in b.events))
        replay(record(b))

    def test_no_skipping_decisions_pending_actions_or_repeated_end(self):
        b = Battle([[member("a", end_energy=2)], [member("b")]], Rules())
        with self.assertRaises(ValueError):
            b.run_round_end()
        self.assertEqual(b.request.id, 1)
        # A post-action checkpoint, before either side has ticked.
        b.request = None
        pending = b.clone()
        pending._enqueue(0, SKIP, "normal")
        with self.assertRaises(ValueError):
            pending.run_round_end()
        b.run_round_end()
        with self.assertRaises(ValueError):
            b.run_round_end()
        self.assertEqual((b.current(0).energy, b.round, b.completed), (4, 1, 1))
        self.assertEqual(b.run_until_pause().kind, "normal")
        self.assertEqual((b.current(0).energy, b.round), (4, 2))

    def test_entry_order_not_switch_or_speed_order(self):
        orders = set()
        for seed in (0, 1):
            b = Battle([[member("a", speed=200), member("c", speed=50)],
                        [member("b"), member("d", speed=300)]], Rules(), seed)
            orders.add(b.entry_order)
            play(b)
            play(b, SWAP, SWAP)
            expected = [names[side] for names in ("ab", "cd") for side in b.entry_order]
            self.assertEqual([e["uid"] for e in b.events if e["kind"] == "end_passive"], expected)
            self.assertEqual(b.draws, 1)
            replay(record(b))
        self.assertEqual(orders, {(0, 1), (1, 0)})

    def test_deferred_effect_waits_for_its_first_tick(self):
        e = Effect("later", 1, trigger="end", trigger_energy=1, tick_hp=10, first_tick=2)
        b = Battle([[member("a", e)], [member("b")]], Rules())
        play(b)
        a = b.current(0)
        self.assertEqual((a.energy, a.hp, a.effects["later"].turns), (2, 50, 1))
        play(b)
        self.assertEqual((a.energy, a.hp, a.effects), (3, 60, {}))
        replay(record(b))

    def test_reaction_waits_for_all_ticks_and_only_spends_one_charge(self):
        a = member("a", Effect("regen", 1, tick_hp=10),
                   Effect("once", 1, trigger="heal", trigger_heal=20, charges=1, tick_hp=5, order=1),
                   Effect("poison", 1, tick_hp=-75, order=2), revive=1)
        b = Battle([[a], [member("b")]], Rules())
        play(b)
        changes = [e["source"] for e in b.events if e["kind"] in ("damage", "heal")]
        self.assertEqual(changes, ["regen", "once", "poison", "once"])
        self.assertEqual((b.current(0).hp, b.current(0).revive), (20, 1))
        self.assertFalse(b._reactions)
        replay(record(b))

    def test_fixed_priority_across_damage_and_end_trigger(self):
        effects = [Effect("z", 1, order=-1, tick_hp=-50),
                   Effect("a", 1, trigger="end", trigger_heal=30),
                   Effect("b", 1, tick_hp=-10)]
        for order in (effects, reversed(effects)):
            b = Battle([[member("a", *order)], [member("b")]], Rules())
            play(b)
            self.assertEqual([e["source"] for e in b.events if e["kind"] in ("damage", "heal")],
                             ["z", "a", "b"])
            self.assertEqual(b.current(0).hp, 20)
            replay(record(b))

    def test_cancelled_heal_reaction_does_not_exhaust_chain_budget(self):
        a = member("a", Effect("regen", 1, tick_hp=5),
                   Effect("a", 1, trigger="heal", trigger_heal=5, charges=1),
                   Effect("b", 1, trigger="heal", trigger_heal=5, charges=1))
        b = Battle([[a], [member("b")]], Rules(chain_limit=1))
        play(b)
        self.assertEqual(b.current(0).hp, 65)
        replay(record(b))

    def test_break_and_berry_after_lethal_damage_before_faint(self):
        a = member("a", Effect("a", 1, tick_hp=-20), Effect("b", 1, tick_hp=-60),
                   Effect("recover", 1, trigger="break", trigger_heal=10),
                   shield=10, shield_max=10, bonuses={"tote": 31})
        b = Battle([[a], [member("b")]], Rules())
        play(b)
        self.assertEqual([e["source"] for e in b.events if e["kind"] in ("damage", "heal")],
                         ["a", "b", "recover", "xdwct_31"])
        self.assertEqual(b.current(0).hp, 35)
        replay(record(b))

    def test_later_side_can_heal_from_zero_after_enemy_passive(self):
        for seed in (0, 1):
            b = Battle([[member(name, Effect("recover", 1, tick_hp=10))] for name in "ab"],
                       Rules(), seed)
            first, last = b.entry_order
            b.thunder_pending[first] = 1
            play(b)
            self.assertEqual((b.current(first).hp, b.current(last).hp), (60, 10))
            self.assertFalse(any(e["kind"] == "faint" for e in b.events))
            b.audit()

    def test_both_replacements_and_extra_decision_do_not_repeat_end(self):
        dot = Effect("dot", 1, tick_hp=-50)
        b = Battle([[member("a", dot), member("c", extra_entry=True, end_energy=2)],
                    [member("b", dot), member("d", end_energy=2)]], Rules())
        play(b)
        self.assertEqual((b.request.kind, b.request.sides), ("replace", (0, 1)))
        with self.assertRaises(ValueError):
            b.run_round_end()
        play(b, SWAP, SWAP)
        self.assertEqual(b.request.kind, "extra")
        b.step({0: Command("skill")}, b.request.id)
        self.assertEqual((b.completed, b.round), (1, 2))
        self.assertEqual([b.current(i).energy for i in (0, 1)], [2, 2])
        self.assertEqual(sum(e["kind"] == "round_end" for e in b.events), 1)
        replay(record(b))

    def test_simultaneous_end_damage_and_revive_before_elimination(self):
        dot = Effect("dot", 1, tick_hp=-50)
        for seed in (0, 1):
            for revive, expected in [(0, (-1, -1)), (1, (1, -1))]:
                b = Battle([[member("a", dot, revive=revive)], [member("b", dot)]], Rules(), seed)
                play(b)
                self.assertEqual((b.completed, b.result), (1, expected))
                self.assertIsNone(b.request)
                replay(record(b))
