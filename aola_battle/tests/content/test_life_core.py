"""End-only coverage for 500000. No full Du roster or transformation."""
from unittest import TestCase

from aola_battle import Battle, Command, Effect, Rules, Skill, Unit
from aola_battle.content import dragon, xihe
from aola_battle.replay import record, replay


def target(name, hp, maximum, resist=0, **kw):
    effects = {"cbf_1176": Effect("cbf_1176", 999, amount=resist)} if resist else {}
    return Unit(name, name, hp, maximum, 10, [], effects=effects, **kw)


def du():
    u = target("du", 57793, 76668, 40, form=5225, sp_attack=15837)
    u.skills = [Skill(500000, "生命之核", 0, None, passive=True)]
    return u


def skip(b):
    b.step({i: Command("skip") for i in b.request.sides}, b.request.id)


class LifeCoreTests(TestCase):
    def test_bench_faint_waits_for_both_sides(self):
        b = Battle([[du()], [target("lead", 62565, 65857), target("low", 100, 50000)]], Rules())
        skip(b)
        kinds = [e["kind"] for e in b.events if e["kind"] in ("end_passive", "faint")]
        self.assertEqual(kinds, ["end_passive", "end_passive", "faint"])
        self.assertEqual(b.fallen[1], ["low"])
        replay(record(b))

    def test_real_passive_energy_is_bounded_and_entry_is_not_repeated(self):
        for lead in (dragon.star_dragon(), dragon.star_dragon().transformation, xihe.xihe()):
            b = Battle([[lead], [target("dummy", 300000, 300000)]], Rules())
            values = []
            while b.completed < 3:
                if b.request.kind == "normal":
                    skip(b)
                else:
                    b.step({0: Command("skill")}, b.request.id)
                if b.request and b.request.kind == "normal":
                    values.append(b.current(0).energy)
            self.assertEqual(values, [4, 6, 6])
            replay(record(b))

    def test_burn_once_active_and_bench_and_random_transfer(self):
        for resist, maximum, loss in [(0, 65857, 6584), (30, 80776, 5654)]:
            b = Battle([[du(), target("ally", 62627, 69585)],
                        [target("lead", 62565, maximum, resist), target("other", 72910, 81010)]], Rules())
            skip(b)
            self.assertEqual([u.hp for team in b.teams for u in team],
                             [53193, 55669, 62565-loss, 64810])
            x, y = b.current(0).grades, b.current(1).grades
            self.assertIn(sum(x.values()), (5, 6))
            self.assertEqual(x, {k: -v for k, v in y.items()})
            replay(record(b))

    def test_own_bench_floor_and_exile(self):
        b = Battle([[du(), target("ally", 42000, 100000), target("low", 20000, 100000)],
                    [target("lead", 62565, 65857), target("out", 0, 50000, exile_turns=1,
                     gear_state={"exile_hp": 43000})]], Rules())
        skip(b)
        self.assertEqual([u.hp for u in b.teams[0][1:]], [40000, 20000])
        self.assertEqual(b.teams[1][1].hp, 43000)
        replay(record(b))

    def test_reserve_uses_nominal_burn_and_both_caps(self):
        for limit, expected in [(39592, 3959 + (7666 + 5654) // 4), (4100, 4100)]:
            lead = du()
            lead.gear_state["mtsk"] = [1, 3959, limit]
            b = Battle([[lead], [target("other", 50000, 56540, 30)]], Rules())
            skip(b)
            self.assertEqual(b.current(0).gear_state["mtsk"], [1, expected, limit])
            replay(record(b))
        lead = du()
        lead.sp_attack = 1000
        lead.gear_state["mtsk"] = [1, 0, 39592]
        b = Battle([[lead], [target(str(i), 50000, 50000) for i in range(4)]], Rules())
        skip(b)
        self.assertEqual(b.current(0).hp, 56793)
        self.assertEqual(b.current(0).gear_state["mtsk"][1], 1000)
