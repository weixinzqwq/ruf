"""Hand-calculated decisions: no real mode values or online dependencies."""
from unittest import TestCase

from aola_battle import Battle, Command, Effect, Rules, Skill, Unit, ResolutionError
from aola_battle.replay import record, replay


A = Command("skill")
B = Command("skill", 1)
SKIP = Command("skip")
SWAP = Command("switch", 1)
ITEM = Command("item")


def unit(uid, *skills, **opts):
    row = dict(hp=100, max_hp=100, speed=50)
    row.update(opts)
    return Unit(uid, uid, skills=list(skills), **row)


def play(b, a=SKIP, z=SKIP):
    b.step({s: (a, z)[s] for s in b.request.sides}, b.request.id)


def events(b, kind):
    return [e for e in b.events if e["kind"] == kind]


def match(x, y=None, allies=(), foes=(), **rules):
    return Battle([[x, *allies], [y or unit("y"), *foes]], Rules(**rules), seed=9)


class Turns(TestCase):
    def test_s01_atomic_validation(self):
        b = match(unit("x", Skill(3,"m",10,2)))
        before = record(b)
        for cmd, key in [({0:A},1), ({0:A,1:A},1), ({0:A,1:SKIP},2), ({2:A},1)]:
            with self.assertRaises(ValueError):
                b.step(cmd, key)
            self.assertEqual(record(b), before)
        play(b,A)
        with self.assertRaises(ValueError):
            b.step({0:A,1:SKIP},1)

    def test_c01_c02_control_at_execution(self):
        stop = Effect("stop", 1, "control", 100)
        for initially in [True, False]:
            s = Skill(1, "attack", 2, 4, damage=10, energy=1, hp_cost=5)
            b = match(unit("a", s, effects={"stop":stop} if initially else {}),
                      unit("b", Skill(2, "control", 3, 1, debuff=stop)))
            self.assertIn(A, b.legal(0))
            play(b, A, SKIP if initially else A)
            u = b.current(0)
            self.assertEqual((u.hp, u.energy, u.skills[0].pp), (100,2,4))
            self.assertFalse(events(b,"hit"))
            play(b,A)
            self.assertEqual(b.current(1).hp,90)

    def test_c03_c05_c06_interruption(self):
        x = unit("x", Skill(1,"x",10,6,accuracy=0,no_repeat=True,energy=2,hp_cost=100,damage=6),
                 hp=1000,max_hp=1000,energy=10)
        y = unit("y",Skill(2,"stop",30,1,debuff=Effect("sleep",1,"control",100)))
        b = match(x,y)
        play(b,A)
        c = b.clone()
        play(b,A)
        play(b,A)
        play(c,A,A)
        play(c,A)
        for game, expected in [(b,(3,8,900)),(c,(4,6,800))]:
            u = game.current(0)
            self.assertEqual((u.skills[0].pp,u.energy,u.hp),expected)
            replay(record(game))

    def test_c04_hp_once(self):
        for accuracy, expected in [(0,100),(100,87)]:
            b = match(unit("x",Skill(2,"hit",5,2,accuracy=accuracy,hits=3,damage=1,
                                     hp_on_hit=True,hp_cost=13)))
            play(b,A)
            self.assertEqual(b.current(0).hp,expected)

    def test_c07_c08(self):
        x = unit("x", Skill(1,"a",3,4,damage=1,no_repeat=True,energy=1))
        b = match(x,allies=[unit("other")])
        play(b,A)
        c = b.clone()
        play(b,SWAP)
        play(b,Command("switch",0))
        play(b,A)
        self.assertEqual(b.current(0).energy,1)
        play(c,ITEM)
        play(c,A)
        self.assertEqual(c.current(0).energy,0)
        self.assertNotIn(A,c.legal(0))
        self.assertIn(A,b.legal(0))

    def test_c09_resource_atomic(self):
        for detail in [{"drain_energy":1},{"drain_pp":2}]:
            x = unit("x",Skill(1,"a",1,2,energy=2,hp_cost=10,damage=50))
            b = match(x,unit("y",Skill(2,"z",2,1,**detail)))
            play(b,A,A)
            u = b.current(0)
            self.assertEqual((u.hp,u.energy,u.skills[0].pp),(100,1,2) if "drain_energy" in detail else (100,2,0))
            self.assertEqual(events(b,"outcome")[-1]["status"],"resource")
            self.assertFalse(events(b,"hit"))

    def test_c10_hp_boundary_and_c11_cd(self):
        for hp in [99,100]:
            b = match(unit("x", Skill(1,"cost",3,1,hp_cost=100),
                           Skill(2,"sacrifice",2,1,hp_cost=100,sacrifice=True), hp=hp))
            self.assertNotIn(A,b.legal(0))
            self.assertIn(B,b.legal(0))
            play(b,B)
            self.assertEqual(b.result,(-1,1))
        for statuses, expected in [(("miss",),2),((),0)]:
            b = match(unit("x", Skill(1,"miss",4,2,damage=1,accuracy=0,cooldown=3,cd_on=statuses)))
            play(b,A)
            self.assertEqual(b.current(0).skills[0].cd,expected)

    def test_c12_b05_b06_b07_b08(self):
        x = unit("x", Skill(1,"a",3,6,cd=3),Skill(2,"b",3,6,cd=3,bench_cd=True),
                 effects={"old":Effect("old",2,retain=True),"ctrl":Effect("ctrl",2,"control")},
                 shield=40,shield_max=100,entry_grades={"attack":1},grades={"attack":3,"defense":-2})
        b = match(x,allies=[unit("alt")])
        play(b,SWAP)
        u = b.teams[0][0]
        self.assertEqual((u.shield,u.shield_max),(0,0))
        self.assertEqual(list(u.effects),["old"])
        self.assertEqual(u.grades["attack"],4)
        self.assertEqual([s.cd for s in u.skills],[3,2])
        play(b)
        self.assertEqual(u.effects["old"].turns,2)
        self.assertEqual([s.cd for s in u.skills],[3,1])
        play(b,Command("switch",0))
        self.assertEqual((u.grades["attack"],u.grades["defense"]),(1,0))
        self.assertEqual([s.cd for s in u.skills],[2,0])
        replay(record(b))

    def test_c13_c14(self):
        for bench in [[],[unit("alt")]]:
            b = match(unit("x",Skill(1,"empty",0,0)),allies=bench,allow_skip=False)
            self.assertEqual(set(b.legal(0)), {SKIP,ITEM} | ({SWAP} if bench else set()))

    def test_c15_c16(self):
        from aola_battle.content.catalog import cosmic_rhythm
        u = unit("x",Skill(1,"a",8,2,energy=2),Skill(2,"b",8,1,energy=3))
        cosmic_rhythm(u)
        b = match(u,allies=[unit("y2",energy=4)])
        self.assertIn(A,b.legal(0))
        self.assertNotIn(B,b.legal(0))
        play(b,A)
        self.assertEqual([v.energy for v in b.teams[0]],[2,4])
        self.assertEqual([e["changes"]["energy"] for e in events(b,"ledger")
                          if "energy" in e["changes"]],[[0,2],[2,0],[0,2]])
        self.assertEqual(b.current(0).grades["speed"],2)

    def test_o01_o02_tie_reproducible(self):
        for pri,speed,first in [(11,1,"x"),(10,1,"y"),(10,100,"x")]:
            b = match(unit("x",Skill(1,"a",pri,2),speed=speed),unit("y",Skill(2,"z",10,1)))
            play(b,A,A)
            self.assertEqual(events(b,"action")[0]["uid"],first)
            self.assertEqual(b.draws,1)
        b = match(unit("x",Skill(1,"a",10,2)),unit("y",Skill(2,"z",10,1)))
        play(b,A,A)
        self.assertEqual(b.draws,2)
        replay(record(b))

    def test_o04_o05_o06_dynamic_entry(self):
        for priority, order in [(249,["x","alt","y"]),(251,["x","y","alt"])]:
            b = match(unit("x",speed=60),unit("y"),allies=[
                unit("alt",Skill(3,"bonus",1,3,damage=7),extra_entry=True,speed=1)],
                foes=[unit("new",speed=100)],switch_priority=priority)
            play(b,SWAP,SWAP)
            self.assertEqual((b.round,b.request.kind,b.request.sides),(1,"extra",(0,)))
            play(b,A)
            self.assertEqual([e["uid"] for e in events(b,"action")],order)
            self.assertEqual(b.current(0).skills[0].pp,2)
            self.assertEqual(events(b,"hit")[0]["target"],"y" if priority==249 else "new")
            replay(record(b))

    def test_s06_reaction_loop_fault(self):
        x = unit("x",Skill(1,"react",2,None,damage=1),counter=0)
        y = unit("y",Skill(1,"react",2,None,damage=1),counter=0)
        b = match(x,y,chain_limit=3)
        with self.assertRaises(ResolutionError) as ex:
            play(b,A)
        self.assertTrue(ex.exception.trace)
        self.assertIsNone(b.result)
